//! Ponte local com a extensão do navegador (Chrome e Edge).
//!
//! O app abre um servidor WebSocket SOMENTE em `127.0.0.1` (porta configurável,
//! padrão 47891) no caminho `/ext`. A extensão (Manifest V3) conecta nele e o
//! app traduz os requests do servidor Cortex (`browser_*`) em operações da
//! extensão (`tab_*`). O formato das mensagens está em `protocol/BROWSER_BRIDGE.md`.
//!
//! Segurança, em camadas (todas obrigatórias):
//! 1. escuta só em loopback e confere o cabeçalho `Host` (barra DNS rebinding);
//! 2. o `Origin` precisa ser `chrome-extension://<id de 32 letras a-p>`: uma
//!    página web (http/https) nunca passa, mesmo que tente conectar em localhost;
//! 3. o primeiro quadro é o `hello` com o "código da extensão", comparado em
//!    tempo constante. Errou: espera 1 s, avisa e fecha; muitas falhas seguidas
//!    travam novas conexões por 30 s;
//! 4. uma única extensão conectada por vez (a nova substitui a antiga).
//!
//! O código da extensão é um segredo local de 256 bits, gravado em arquivo com
//! permissão restrita (fora do `config.json`) e mostrado na janela do app para
//! o usuário colar UMA vez no popup da extensão. Nunca vai para o log.
//!
//! `BrowserBridge::call` é bloqueante (roda dentro do `spawn_blocking` do
//! despachante); o servidor tem runtime próprio numa thread dedicada.

use std::collections::HashMap;
use std::fs;
use std::io::{self, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc as std_mpsc;
use std::sync::{Arc, Mutex, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::accept_hdr_async_with_config;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, WebSocketConfig};
use tokio_tungstenite::tungstenite::Message;

use crate::log::{Level, LocalLog};
use crate::protocol::valid_token;
use crate::vault::SecretString;

/// Versão do protocolo da ponte.
pub const BRIDGE_VERSION: u64 = 1;
/// Caminho do WebSocket.
pub const BRIDGE_PATH: &str = "/ext";
/// Prazo para a extensão mandar o `hello` depois de conectar.
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
/// Sem nenhum quadro por este tempo, a conexão é derrubada (a extensão manda ping a cada 20 s).
const IDLE_TIMEOUT: Duration = Duration::from_secs(75);
/// Tamanho máximo de quadro (capturas de tela em base64 cabem folgadas).
pub const MAX_BRIDGE_FRAME: usize = 4 * 1024 * 1024;
/// Requests simultâneos esperando a extensão.
const MAX_PENDING: usize = 8;
/// Falhas de autenticação seguidas que travam novas conexões.
const MAX_AUTH_FAILURES: u32 = 10;
/// Quanto dura o travamento.
const LOCKOUT: Duration = Duration::from_secs(30);
/// Espera depois de um código errado (freia tentativa em massa).
const FAILURE_DELAY: Duration = Duration::from_secs(1);

/// Erro de uma operação da ponte. `code` é o código padronizado (ver `browser_tools`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeError {
    pub code: String,
    pub message: String,
}

impl BridgeError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            message: message.into(),
        }
    }

    pub fn not_connected() -> Self {
        Self::new(
            "not_connected",
            "extensão não conectada, clique no ícone da extensão",
        )
    }
}

/// Retrato do estado da ponte para a janela.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BridgeStatus {
    pub connected: bool,
    /// Abas hoje no grupo CORTEX, informado pela extensão.
    pub tabs: Option<u32>,
    pub ext_version: Option<String>,
}

enum Outgoing {
    Text(String),
    Close,
}

struct Conn {
    id: u64,
    tx: mpsc::UnboundedSender<Outgoing>,
}

struct Pending {
    conn_id: u64,
    tx: std_mpsc::Sender<Result<Value, BridgeError>>,
}

#[derive(Default)]
struct AuthGuard {
    failures: u32,
    locked_until: Option<Instant>,
}

type ChangeHook = Arc<dyn Fn() + Send + Sync>;

pub struct BrowserBridge {
    token: RwLock<SecretString>,
    conn: Mutex<Option<Conn>>,
    pending: Mutex<HashMap<String, Pending>>,
    info: Mutex<BridgeStatus>,
    next_conn: AtomicU64,
    guard: Mutex<AuthGuard>,
    log: Option<Arc<LocalLog>>,
    on_change: RwLock<Option<ChangeHook>>,
}

/// Servidor em execução. Soltar (ou chamar `stop`) fecha a porta.
pub struct BridgeServer {
    addr: SocketAddr,
    shutdown: watch::Sender<bool>,
    thread: Option<JoinHandle<()>>,
    bridge: Arc<BrowserBridge>,
}

impl BridgeServer {
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    /// Fecha a porta e derruba a extensão conectada.
    pub fn stop(mut self) {
        self.shutdown_now();
    }

    fn shutdown_now(&mut self) {
        let _ = self.shutdown.send(true);
        self.bridge.disconnect();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for BridgeServer {
    fn drop(&mut self) {
        self.shutdown_now();
    }
}

// ---------- código da extensão ----------

/// Gera um código novo: 32 bytes aleatórios do sistema em base64url (43 caracteres).
pub fn generate_code() -> io::Result<SecretString> {
    let mut bytes = [0u8; 32];
    rustls::crypto::ring::default_provider()
        .secure_random
        .fill(&mut bytes)
        .map_err(|_| io::Error::other("sem fonte de aleatoriedade do sistema"))?;
    Ok(SecretString::new(URL_SAFE_NO_PAD.encode(bytes)))
}

/// Grava o código com permissão restrita ao usuário (0600 em Unix).
pub fn save_code(path: &Path, code: &SecretString) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp);
    {
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp)?;
        file.write_all(code.expose().as_bytes())?;
        file.sync_all()?;
    }
    fs::rename(&tmp, path)
}

/// Lê o código gravado; se não existe ou está corrompido, gera e grava um novo.
pub fn load_or_create_code(path: &Path) -> io::Result<SecretString> {
    if let Ok(text) = fs::read_to_string(path) {
        let text = text.trim();
        if valid_token(text) {
            return Ok(SecretString::new(text));
        }
    }
    let code = generate_code()?;
    save_code(path, &code)?;
    Ok(code)
}

/// Comparação sem atalho por posição do primeiro byte diferente.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().max(b.len()) {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        diff |= (x ^ y) as usize;
    }
    diff == 0
}

// ---------- conferência do upgrade ----------

/// Confere caminho, `Origin` e `Host` do pedido de upgrade. `Err` leva o motivo
/// curto que vai no corpo do 403 (sem detalhes úteis a quem sonda a porta).
pub fn check_upgrade(
    path: &str,
    origin: Option<&str>,
    host: Option<&str>,
    port: u16,
) -> Result<(), &'static str> {
    if path != BRIDGE_PATH {
        return Err("caminho inválido");
    }
    match origin {
        Some(o) if valid_extension_origin(o) => {}
        _ => return Err("origem não permitida"),
    }
    let host = host.unwrap_or("").to_ascii_lowercase();
    let expected_ip = format!("127.0.0.1:{port}");
    let expected_name = format!("localhost:{port}");
    if host != expected_ip && host != expected_name {
        return Err("host não permitido");
    }
    Ok(())
}

/// `chrome-extension://` mais o id de 32 letras de `a` a `p` (Chrome e Edge).
pub fn valid_extension_origin(origin: &str) -> bool {
    match origin.strip_prefix("chrome-extension://") {
        Some(id) => id.len() == 32 && id.bytes().all(|b| (b'a'..=b'p').contains(&b)),
        None => false,
    }
}

impl BrowserBridge {
    pub fn new(code: SecretString, log: Option<Arc<LocalLog>>) -> Arc<Self> {
        Arc::new(Self {
            token: RwLock::new(code),
            conn: Mutex::new(None),
            pending: Mutex::new(HashMap::new()),
            info: Mutex::new(BridgeStatus::default()),
            next_conn: AtomicU64::new(1),
            guard: Mutex::new(AuthGuard::default()),
            log,
            on_change: RwLock::new(None),
        })
    }

    /// Chamado quando a extensão conecta, desconecta ou muda o número de abas.
    pub fn set_change_hook(&self, hook: Option<ChangeHook>) {
        *self.on_change.write().unwrap_or_else(|p| p.into_inner()) = hook;
    }

    fn changed(&self) {
        let hook = self
            .on_change
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        if let Some(hook) = hook {
            hook();
        }
    }

    fn note(&self, level: Level, message: &str) {
        if let Some(log) = &self.log {
            let _ = log.append(level, message);
        }
    }

    /// Código atual (para mostrar na janela do app).
    pub fn code(&self) -> SecretString {
        self.token.read().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// Troca o código e derruba a extensão conectada com o código antigo.
    pub fn rotate_code(&self, new_code: SecretString) {
        *self.token.write().unwrap_or_else(|p| p.into_inner()) = new_code;
        self.disconnect();
        self.note(Level::Info, "[extensao] código da extensão regenerado");
    }

    pub fn status(&self) -> BridgeStatus {
        let mut status = self.info.lock().unwrap_or_else(|p| p.into_inner()).clone();
        status.connected = self.is_connected();
        if !status.connected {
            status.tabs = None;
        }
        status
    }

    pub fn is_connected(&self) -> bool {
        self.conn
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .is_some()
    }

    /// Fecha a conexão atual (se houver) e falha o que estava esperando.
    pub fn disconnect(&self) {
        let old = self.conn.lock().unwrap_or_else(|p| p.into_inner()).take();
        if let Some(old) = old {
            let _ = old.tx.send(Outgoing::Close);
            self.fail_pending(old.id);
            self.changed();
        }
    }

    fn fail_pending(&self, conn_id: u64) {
        let mut pending = self.pending.lock().unwrap_or_else(|p| p.into_inner());
        let ids: Vec<String> = pending
            .iter()
            .filter(|(_, p)| p.conn_id == conn_id)
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            if let Some(p) = pending.remove(&id) {
                let _ = p.tx.send(Err(BridgeError::not_connected()));
            }
        }
    }

    /// Manda uma operação para a extensão e espera a resposta (bloqueante).
    pub fn call(&self, op: &str, params: Value, timeout: Duration) -> Result<Value, BridgeError> {
        let (conn_id, tx) = {
            let conn = self.conn.lock().unwrap_or_else(|p| p.into_inner());
            match conn.as_ref() {
                Some(c) => (c.id, c.tx.clone()),
                None => return Err(BridgeError::not_connected()),
            }
        };
        let id = crate::protocol::new_id();
        let (rtx, rrx) = std_mpsc::channel();
        {
            let mut pending = self.pending.lock().unwrap_or_else(|p| p.into_inner());
            if pending.len() >= MAX_PENDING {
                return Err(BridgeError::new(
                    "internal",
                    "muitas ações esperando o navegador",
                ));
            }
            pending.insert(id.clone(), Pending { conn_id, tx: rtx });
        }
        let frame = json!({ "type": "req", "id": id, "op": op, "params": params }).to_string();
        if frame.len() > MAX_BRIDGE_FRAME || tx.send(Outgoing::Text(frame)).is_err() {
            self.pending
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(&id);
            return Err(BridgeError::not_connected());
        }
        match rrx.recv_timeout(timeout) {
            Ok(result) => result,
            Err(std_mpsc::RecvTimeoutError::Timeout) => {
                self.pending
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .remove(&id);
                let _ = tx.send(Outgoing::Text(
                    json!({ "type": "cancel", "id": id }).to_string(),
                ));
                Err(BridgeError::new(
                    "timeout",
                    "o navegador não respondeu a tempo",
                ))
            }
            Err(std_mpsc::RecvTimeoutError::Disconnected) => Err(BridgeError::not_connected()),
        }
    }

    // ---------- servidor ----------

    /// Abre a porta em 127.0.0.1 e atende a extensão numa thread própria.
    /// A porta `0` escolhe uma livre (testes). Falha de bind volta aqui, na hora.
    pub fn start(self: &Arc<Self>, port: u16) -> io::Result<BridgeServer> {
        let listener = std::net::TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port))?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
        let bridge = self.clone();
        let thread = std::thread::Builder::new()
            .name("cortex-desktop-extensao".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(_) => return,
                };
                rt.block_on(async move {
                    let Ok(listener) = TcpListener::from_std(listener) else {
                        return;
                    };
                    loop {
                        tokio::select! {
                            accepted = listener.accept() => {
                                if let Ok((stream, _)) = accepted {
                                    let bridge = bridge.clone();
                                    tokio::spawn(async move { bridge.serve_conn(stream, addr.port()).await });
                                }
                            }
                            _ = shutdown_rx.changed() => break,
                        }
                    }
                });
            })?;
        self.note(
            Level::Info,
            &format!("[extensao] ponte escutando em 127.0.0.1:{}", addr.port()),
        );
        Ok(BridgeServer {
            addr,
            shutdown: shutdown_tx,
            thread: Some(thread),
            bridge: self.clone(),
        })
    }

    fn locked_out(&self) -> bool {
        let mut guard = self.guard.lock().unwrap_or_else(|p| p.into_inner());
        match guard.locked_until {
            Some(until) if Instant::now() < until => true,
            Some(_) => {
                guard.locked_until = None;
                guard.failures = 0;
                false
            }
            None => false,
        }
    }

    fn register_failure(&self) {
        let mut guard = self.guard.lock().unwrap_or_else(|p| p.into_inner());
        guard.failures += 1;
        if guard.failures >= MAX_AUTH_FAILURES {
            guard.locked_until = Some(Instant::now() + LOCKOUT);
        }
    }

    fn register_success(&self) {
        let mut guard = self.guard.lock().unwrap_or_else(|p| p.into_inner());
        guard.failures = 0;
        guard.locked_until = None;
    }

    /// Confere o `hello`. Devolve a versão da extensão se o código bate.
    fn check_hello(&self, text: &str) -> Result<Option<String>, &'static str> {
        let value: Value = serde_json::from_str(text).map_err(|_| "bad_hello")?;
        if value.get("type").and_then(Value::as_str) != Some("hello") {
            return Err("bad_hello");
        }
        if value.get("version").and_then(Value::as_u64) != Some(BRIDGE_VERSION) {
            return Err("unsupported_version");
        }
        let given = value.get("token").and_then(Value::as_str).unwrap_or("");
        let expected = self.code();
        if !constant_time_eq(given.as_bytes(), expected.expose().as_bytes()) {
            return Err("bad_token");
        }
        Ok(value
            .get("ext_version")
            .and_then(Value::as_str)
            .map(|v| crate::sanitize::sanitize_label(v, 32)))
    }

    async fn serve_conn(self: Arc<Self>, stream: TcpStream, port: u16) {
        if self.locked_out() {
            return;
        }
        let callback = move |req: &Request, resp: Response| -> Result<Response, ErrorResponse> {
            let header = |name: &str| req.headers().get(name).and_then(|v| v.to_str().ok());
            match check_upgrade(req.uri().path(), header("origin"), header("host"), port) {
                Ok(()) => Ok(resp),
                Err(reason) => Err(http::Response::builder()
                    .status(http::StatusCode::FORBIDDEN)
                    .body(Some(reason.to_owned()))
                    .unwrap_or_else(|_| http::Response::new(None))),
            }
        };
        let config = WebSocketConfig {
            max_message_size: Some(MAX_BRIDGE_FRAME),
            max_frame_size: Some(MAX_BRIDGE_FRAME),
            ..WebSocketConfig::default()
        };
        let handshake = tokio::time::timeout(
            HELLO_TIMEOUT,
            accept_hdr_async_with_config(stream, callback, Some(config)),
        )
        .await;
        let Ok(Ok(ws)) = handshake else {
            return;
        };
        let (mut sink, mut stream) = ws.split();

        // Primeiro quadro: hello com o código, dentro do prazo.
        let first = tokio::time::timeout(HELLO_TIMEOUT, stream.next()).await;
        let ext_version = match first {
            Ok(Some(Ok(Message::Text(text)))) => match self.check_hello(&text) {
                Ok(version) => version,
                Err(code) => {
                    self.register_failure();
                    self.note(Level::Warn, &format!("[extensao] conexão recusada: {code}"));
                    tokio::time::sleep(FAILURE_DELAY).await;
                    let _ = sink
                        .send(Message::Text(
                            json!({ "type": "error", "code": code }).to_string(),
                        ))
                        .await;
                    let _ = sink
                        .send(Message::Close(Some(CloseFrame {
                            code: CloseCode::from(4401),
                            reason: "recusado".into(),
                        })))
                        .await;
                    return;
                }
            },
            _ => return,
        };
        self.register_success();

        // Instala esta conexão no lugar da anterior.
        let conn_id = self.next_conn.fetch_add(1, Ordering::Relaxed);
        let (tx, mut rx) = mpsc::unbounded_channel::<Outgoing>();
        let old = self
            .conn
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .replace(Conn {
                id: conn_id,
                tx: tx.clone(),
            });
        if let Some(old) = old {
            let _ = old.tx.send(Outgoing::Close);
            self.fail_pending(old.id);
        }
        {
            let mut info = self.info.lock().unwrap_or_else(|p| p.into_inner());
            info.ext_version = ext_version;
            info.tabs = None;
        }
        self.note(Level::Info, "[extensao] extensão conectada");
        self.changed();
        let _ = tx.send(Outgoing::Text(
            json!({ "type": "welcome", "version": BRIDGE_VERSION }).to_string(),
        ));

        loop {
            tokio::select! {
                out = rx.recv() => match out {
                    Some(Outgoing::Text(text)) => {
                        if sink.send(Message::Text(text)).await.is_err() {
                            break;
                        }
                    }
                    Some(Outgoing::Close) | None => {
                        let _ = sink
                            .send(Message::Close(Some(CloseFrame {
                                code: CloseCode::Normal,
                                reason: "encerrado".into(),
                            })))
                            .await;
                        break;
                    }
                },
                frame = tokio::time::timeout(IDLE_TIMEOUT, stream.next()) => match frame {
                    Ok(Some(Ok(Message::Text(text)))) => {
                        if let Some(reply) = self.handle_incoming(conn_id, &text) {
                            let _ = tx.send(Outgoing::Text(reply));
                        }
                    }
                    Ok(Some(Ok(Message::Close(_)))) | Ok(Some(Err(_))) | Ok(None) | Err(_) => break,
                    // Binário, ping e pong do WebSocket: ignorados (tungstenite já responde ao ping).
                    Ok(Some(Ok(_))) => {}
                },
            }
        }

        // Só limpa se esta ainda é a conexão ativa (outra pode ter substituído).
        let was_active = {
            let mut conn = self.conn.lock().unwrap_or_else(|p| p.into_inner());
            if conn.as_ref().map(|c| c.id) == Some(conn_id) {
                *conn = None;
                true
            } else {
                false
            }
        };
        self.fail_pending(conn_id);
        if was_active {
            self.note(Level::Info, "[extensao] extensão desconectada");
            self.changed();
        }
    }

    /// Trata um quadro da extensão depois da autenticação. Devolve resposta, se houver.
    fn handle_incoming(&self, conn_id: u64, text: &str) -> Option<String> {
        let value: Value = serde_json::from_str(text).ok()?;
        match value.get("type").and_then(Value::as_str)? {
            "ping" => Some(json!({ "type": "pong" }).to_string()),
            "res" => {
                let id = value.get("id")?.as_str()?.to_owned();
                let pending = {
                    let mut map = self.pending.lock().unwrap_or_else(|p| p.into_inner());
                    // Resposta só vale vinda da conexão que recebeu o request.
                    match map.get(&id) {
                        Some(p) if p.conn_id == conn_id => map.remove(&id),
                        _ => None,
                    }
                }?;
                let result = if value.get("ok").and_then(Value::as_bool) == Some(true) {
                    Ok(value.get("result").cloned().unwrap_or(Value::Null))
                } else {
                    let err = value.get("error");
                    let code = err
                        .and_then(|e| e.get("code"))
                        .and_then(Value::as_str)
                        .filter(|c| crate::sanitize::valid_short_name(c))
                        .unwrap_or("internal");
                    let message = err
                        .and_then(|e| e.get("message"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    Err(BridgeError::new(
                        code,
                        crate::sanitize::sanitize_label(message, 300),
                    ))
                };
                let _ = pending.tx.send(result);
                None
            }
            "event" => {
                if value.get("name").and_then(Value::as_str) == Some("group_changed") {
                    let tabs = value
                        .get("tabs")
                        .and_then(Value::as_u64)
                        .map(|n| n.min(10_000) as u32);
                    self.info.lock().unwrap_or_else(|p| p.into_inner()).tabs = tabs;
                    self.changed();
                }
                None
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio_tungstenite::client_async;
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    use tokio_tungstenite::WebSocketStream;

    const EXT_ORIGIN: &str = "chrome-extension://abcdefghijklmnopabcdefghijklmnop";

    fn bridge() -> (Arc<BrowserBridge>, BridgeServer, String) {
        let code = generate_code().unwrap();
        let secret = code.expose().to_owned();
        let bridge = BrowserBridge::new(code, None);
        let server = bridge.start(0).unwrap();
        (bridge, server, secret)
    }

    type Ws = WebSocketStream<TcpStream>;

    async fn connect(port: u16, origin: Option<&str>) -> Result<Ws, String> {
        let stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let mut req = format!("ws://127.0.0.1:{port}/ext")
            .into_client_request()
            .unwrap();
        if let Some(origin) = origin {
            req.headers_mut().insert("origin", origin.parse().unwrap());
        }
        client_async(req, stream)
            .await
            .map(|(ws, _)| ws)
            .map_err(|e| e.to_string())
    }

    async fn next_json(ws: &mut Ws) -> Value {
        loop {
            match tokio::time::timeout(Duration::from_secs(5), ws.next()).await {
                Ok(Some(Ok(Message::Text(t)))) => return serde_json::from_str(&t).unwrap(),
                Ok(Some(Ok(_))) => continue,
                other => panic!("sem quadro de texto: {other:?}"),
            }
        }
    }

    async fn login(port: u16, token: &str) -> Ws {
        let mut ws = connect(port, Some(EXT_ORIGIN)).await.unwrap();
        ws.send(Message::Text(
            json!({ "type": "hello", "version": 1, "token": token, "ext_version": "0.1.0" })
                .to_string(),
        ))
        .await
        .unwrap();
        let welcome = next_json(&mut ws).await;
        assert_eq!(welcome["type"], "welcome");
        ws
    }

    #[test]
    fn origin_rules() {
        assert!(valid_extension_origin(EXT_ORIGIN));
        for bad in [
            "http://localhost:47891",
            "https://evil.com",
            "chrome-extension://curto",
            "chrome-extension://ABCDEFGHIJKLMNOPABCDEFGHIJKLMNOP",
            "chrome-extension://abcdefghijklmnopabcdefghijklmnopq",
            "chrome-extension://abcdefghijklmnopabcdefghijklmnop/x",
            "moz-extension://abcdefghijklmnopabcdefghijklmnop",
            "null",
            "",
        ] {
            assert!(!valid_extension_origin(bad), "{bad}");
        }
    }

    #[test]
    fn upgrade_checks_path_origin_and_host() {
        let ok = |p, o, h| check_upgrade(p, o, h, 47891);
        assert!(ok("/ext", Some(EXT_ORIGIN), Some("127.0.0.1:47891")).is_ok());
        assert!(ok("/ext", Some(EXT_ORIGIN), Some("localhost:47891")).is_ok());
        assert!(ok("/outro", Some(EXT_ORIGIN), Some("127.0.0.1:47891")).is_err());
        assert!(ok("/ext", None, Some("127.0.0.1:47891")).is_err());
        assert!(ok("/ext", Some("https://evil.com"), Some("127.0.0.1:47891")).is_err());
        // DNS rebinding: o nome da página aponta para 127.0.0.1, mas o Host denuncia.
        assert!(ok("/ext", Some(EXT_ORIGIN), Some("evil.com:47891")).is_err());
        assert!(ok("/ext", Some(EXT_ORIGIN), None).is_err());
    }

    #[test]
    fn codes_are_random_valid_and_persisted_privately() {
        let a = generate_code().unwrap();
        let b = generate_code().unwrap();
        assert!(valid_token(a.expose()));
        assert_ne!(a.expose(), b.expose());

        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("sub").join("ext-code");
        let first = load_or_create_code(&path).unwrap();
        let again = load_or_create_code(&path).unwrap();
        assert_eq!(first.expose(), again.expose());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "o código não pode ser legível por outros");
        }
        // Arquivo corrompido: gera um novo em vez de aceitar lixo.
        fs::write(&path, "lixo").unwrap();
        let fresh = load_or_create_code(&path).unwrap();
        assert!(valid_token(fresh.expose()));
    }

    #[test]
    fn constant_time_eq_basics() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"abcd"));
        assert!(!constant_time_eq(b"", b"a"));
        assert!(constant_time_eq(b"", b""));
    }

    #[test]
    fn call_without_extension_is_not_connected() {
        let bridge = BrowserBridge::new(generate_code().unwrap(), None);
        let err = bridge
            .call("tabs_list", json!({}), Duration::from_millis(100))
            .unwrap_err();
        assert_eq!(err.code, "not_connected");
        assert!(!bridge.status().connected);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn web_origin_and_missing_origin_are_refused_at_handshake() {
        let (_bridge, server, _code) = bridge();
        let port = server.local_addr().port();
        assert!(connect(port, Some("http://localhost:47891")).await.is_err());
        assert!(connect(port, Some("https://evil.com")).await.is_err());
        assert!(connect(port, None).await.is_err());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn wrong_token_is_refused_and_never_connects() {
        let (bridge, server, _code) = bridge();
        let port = server.local_addr().port();
        let mut ws = connect(port, Some(EXT_ORIGIN)).await.unwrap();
        ws.send(Message::Text(
            json!({ "type": "hello", "version": 1, "token": "errado" }).to_string(),
        ))
        .await
        .unwrap();
        let reply = next_json(&mut ws).await;
        assert_eq!(reply["type"], "error");
        assert_eq!(reply["code"], "bad_token");
        assert!(!bridge.is_connected());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn first_frame_must_be_hello() {
        let (bridge, server, code) = bridge();
        let port = server.local_addr().port();
        let mut ws = connect(port, Some(EXT_ORIGIN)).await.unwrap();
        // Mandar uma resposta antes de autenticar não vale nada.
        ws.send(Message::Text(
            json!({ "type": "res", "id": "x", "ok": true, "token": code }).to_string(),
        ))
        .await
        .unwrap();
        let reply = next_json(&mut ws).await;
        assert_eq!(reply["code"], "bad_hello");
        assert!(!bridge.is_connected());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn routes_request_to_extension_and_back() {
        let (bridge, server, code) = bridge();
        let port = server.local_addr().port();
        let mut ws = login(port, &code).await;
        assert!(bridge.status().connected);
        assert_eq!(bridge.status().ext_version.as_deref(), Some("0.1.0"));

        let caller = bridge.clone();
        let call = tokio::task::spawn_blocking(move || {
            caller.call("tab_read", json!({ "tab_id": 7 }), Duration::from_secs(5))
        });
        let req = next_json(&mut ws).await;
        assert_eq!(req["type"], "req");
        assert_eq!(req["op"], "tab_read");
        assert_eq!(req["params"]["tab_id"], 7);
        ws.send(Message::Text(
            json!({ "type": "res", "id": req["id"], "ok": true, "result": { "title": "Oi" } })
                .to_string(),
        ))
        .await
        .unwrap();
        let result = call.await.unwrap().unwrap();
        assert_eq!(result["title"], "Oi");

        // Erro da extensão chega com o código dela.
        let caller = bridge.clone();
        let call = tokio::task::spawn_blocking(move || {
            caller.call("tab_click", json!({}), Duration::from_secs(5))
        });
        let req = next_json(&mut ws).await;
        ws.send(Message::Text(
            json!({ "type": "res", "id": req["id"], "ok": false,
                    "error": { "code": "stale_ref", "message": "mudou" } })
            .to_string(),
        ))
        .await
        .unwrap();
        let err = call.await.unwrap().unwrap_err();
        assert_eq!(err.code, "stale_ref");

        // Heartbeat e evento de abas.
        ws.send(Message::Text(json!({ "type": "ping" }).to_string()))
            .await
            .unwrap();
        assert_eq!(next_json(&mut ws).await["type"], "pong");
        ws.send(Message::Text(
            json!({ "type": "event", "name": "group_changed", "tabs": 3 }).to_string(),
        ))
        .await
        .unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(bridge.status().tabs, Some(3));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn timeout_sends_cancel_and_late_answer_is_dropped() {
        let (bridge, server, code) = bridge();
        let port = server.local_addr().port();
        let mut ws = login(port, &code).await;
        let caller = bridge.clone();
        let call = tokio::task::spawn_blocking(move || {
            caller.call("tab_read", json!({}), Duration::from_millis(300))
        });
        let req = next_json(&mut ws).await;
        let err = call.await.unwrap().unwrap_err();
        assert_eq!(err.code, "timeout");
        let cancel = next_json(&mut ws).await;
        assert_eq!(cancel["type"], "cancel");
        assert_eq!(cancel["id"], req["id"]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn disconnect_fails_waiting_calls() {
        let (bridge, server, code) = bridge();
        let port = server.local_addr().port();
        let mut ws = login(port, &code).await;
        let caller = bridge.clone();
        let call = tokio::task::spawn_blocking(move || {
            caller.call("tab_read", json!({}), Duration::from_secs(10))
        });
        let _ = next_json(&mut ws).await;
        drop(ws);
        let err = call.await.unwrap().unwrap_err();
        assert_eq!(err.code, "not_connected");
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!bridge.is_connected());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn rotating_the_code_drops_the_extension_and_invalidates_the_old_one() {
        let (bridge, server, old_code) = bridge();
        let port = server.local_addr().port();
        let mut ws = login(port, &old_code).await;
        let new_code = generate_code().unwrap();
        bridge.rotate_code(new_code.clone());
        // A conexão antiga recebe o fechamento.
        loop {
            match tokio::time::timeout(Duration::from_secs(5), ws.next()).await {
                Ok(Some(Ok(Message::Close(_)))) | Ok(None) | Ok(Some(Err(_))) => break,
                Ok(Some(Ok(_))) => continue,
                Err(_) => panic!("a conexão antiga não foi fechada"),
            }
        }
        assert!(!bridge.is_connected());
        // O código antigo não entra mais; o novo entra.
        let mut stale = connect(port, Some(EXT_ORIGIN)).await.unwrap();
        stale
            .send(Message::Text(
                json!({ "type": "hello", "version": 1, "token": old_code }).to_string(),
            ))
            .await
            .unwrap();
        assert_eq!(next_json(&mut stale).await["code"], "bad_token");
        let _ok = login(port, new_code.expose()).await;
        assert!(bridge.is_connected());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn new_connection_replaces_the_old_one() {
        let (bridge, server, code) = bridge();
        let port = server.local_addr().port();
        let mut first = login(port, &code).await;
        let _second = login(port, &code).await;
        loop {
            match tokio::time::timeout(Duration::from_secs(5), first.next()).await {
                Ok(Some(Ok(Message::Close(_)))) | Ok(None) | Ok(Some(Err(_))) => break,
                Ok(Some(Ok(_))) => continue,
                Err(_) => panic!("a conexão antiga não foi substituída"),
            }
        }
        assert!(bridge.is_connected());
    }

    #[test]
    fn repeated_failures_lock_the_door() {
        let bridge = BrowserBridge::new(generate_code().unwrap(), None);
        for _ in 0..MAX_AUTH_FAILURES {
            assert!(!bridge.locked_out());
            bridge.register_failure();
        }
        assert!(bridge.locked_out());
        bridge.register_success();
        assert!(!bridge.locked_out());
    }
}
