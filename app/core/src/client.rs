//! Cliente WebSocket de saída do Cortex Desktop.
//!
//! - Só conexão de SAÍDA (o app nunca abre porta).
//! - `wss://` com certificado validado pelas raízes do sistema (rustls). Não
//!   existe opção para ignorar certificado; `ws://` só vale em build de
//!   depuração e só para 127.0.0.1 (ver `config::validate_server_url`).
//! - Reconexão com backoff exponencial e jitter, heartbeat (3 intervalos sem
//!   `ping` derruba a conexão), pareamento por código e login por token.
//! - Cada `request` roda no `Dispatcher` (permissões, pausa, limites, log),
//!   com prazo, cancelamento e no máximo 4 ao mesmo tempo.
//!
//! O segredo (código ou token) só aparece no quadro `hello`; nunca em URL,
//! cabeçalho ou log.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, watch, Notify, OwnedSemaphorePermit, Semaphore};
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::rustls::{self, RootCertStore};
use tokio_rustls::TlsConnector;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, WebSocketConfig};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{client_async_with_config, WebSocketStream};
use url::{Host, Url};

use crate::backoff::{clock_jitter, Backoff};
use crate::config::{validate_server_url, ConfigError};
use crate::handlers::{Dispatcher, ToolReport};
use crate::log::Level;
use crate::pairing::{normalize_code, PairingError};
use crate::pause::PauseState;
pub use crate::protocol::DeviceInfo;
use crate::protocol::{
    self, close_code, Auth, ErrorCode, Inbound, IncomingRequest, Limits, ParseError, Tool,
    ToolError, Welcome, MAX_CONCURRENT_REQUESTS, MAX_FRAME_BYTES, MIN_TIMEOUT_MS, SUBPROTOCOL,
};
use crate::session::{classify_close_code, classify_server_error, Disposition};
use crate::vault::{SecretString, StoredToken, TokenVault};

/// Sessão que durou menos que isto não zera o backoff (evita martelar o servidor).
const STABLE_SESSION: Duration = Duration::from_secs(30);
/// Quadros inválidos seguidos que derrubam a conexão.
const MAX_BAD_FRAMES: u32 = 10;

#[derive(Debug, Error)]
pub enum ClientError {
    #[error("URL do servidor recusada: {0}")]
    Config(#[from] ConfigError),
    #[error("falha de TLS: {0}")]
    Tls(String),
}

/// Por que o app está pedindo um código de pareamento.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairingReason {
    FirstRun,
    CodeRejected,
    TokenRejected,
}

/// Estado da conexão, mostrado na bandeja e na janela.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Idle,
    Connecting,
    Connected,
    /// Esperando para tentar de novo (segundos).
    WaitingRetry {
        secs: u64,
    },
    NeedsPairing(PairingReason),
    /// O servidor fala outra versão do protocolo: atualizar o app.
    UpdateRequired,
    /// Outra conexão do mesmo dispositivo assumiu.
    Replaced,
    /// O servidor pareou mas o token não coube no cofre do sistema.
    VaultFailed,
    Stopped,
}

pub type StatusSink = Arc<dyn Fn(Status) + Send + Sync>;

#[derive(Debug, Clone)]
pub struct ClientSettings {
    pub server_url: String,
    pub device: DeviceInfo,
    pub connect_timeout: Duration,
    /// Quanto esperar o `welcome` depois de enviar o `hello`.
    pub hello_timeout: Duration,
}

impl ClientSettings {
    pub fn new(server_url: impl Into<String>, device: DeviceInfo) -> Self {
        Self {
            server_url: server_url.into(),
            device,
            connect_timeout: Duration::from_secs(15),
            hello_timeout: Duration::from_secs(15),
        }
    }
}

// ---------- TLS ----------

/// Configuração TLS com as raízes do sistema. Falha se não houver nenhuma raiz.
pub fn native_tls_config() -> Result<Arc<rustls::ClientConfig>, ClientError> {
    let loaded = rustls_native_certs::load_native_certs();
    let mut roots = RootCertStore::empty();
    for cert in loaded.certs {
        // Raiz que o rustls não aceita é simplesmente pulada.
        let _ = roots.add(cert);
    }
    if roots.is_empty() {
        return Err(ClientError::Tls(
            "nenhum certificado raiz do sistema encontrado".into(),
        ));
    }
    tls_config_from_roots(roots)
}

/// Monta o `ClientConfig` com o provedor `ring` explícito (sem depender de
/// provedor global) e verificação de certificado e de nome SEMPRE ligada.
pub fn tls_config_from_roots(
    roots: RootCertStore,
) -> Result<Arc<rustls::ClientConfig>, ClientError> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| ClientError::Tls(e.to_string()))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(config))
}

// ---------- utilitários puros ----------

/// Se a resposta passar do limite do quadro, troca por `too_large`.
pub fn fit_frame(id: &str, tool: Option<Tool>, frame: String, max_bytes: usize) -> String {
    if frame.len() <= max_bytes {
        return frame;
    }
    protocol::response_err(
        id,
        tool,
        &ToolError::new(
            ErrorCode::TooLarge,
            "a resposta passou do limite de tamanho do quadro",
        ),
    )
}

/// Espera a bandeira ficar `true`. Se o emissor sumir sem sinalizar, espera para sempre.
async fn wait_flag(mut rx: watch::Receiver<bool>) {
    if rx.wait_for(|v| *v).await.is_err() {
        std::future::pending::<()>().await;
    }
}

/// Espera a PRÓXIMA mudança de pausa para "pausado" (o valor atual não conta).
async fn wait_paused(mut rx: watch::Receiver<bool>) {
    loop {
        if rx.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
        let paused = *rx.borrow_and_update();
        if paused {
            return;
        }
    }
}

// ---------- cliente ----------

struct SessionOutcome {
    disposition: Disposition,
    reached_welcome: bool,
    lasted: Duration,
    /// O usuário pediu reconexão (novo código): não esperar backoff.
    restart: bool,
    shutdown: bool,
    vault_failed: bool,
}

impl SessionOutcome {
    fn early(disposition: Disposition) -> Self {
        Self {
            disposition,
            reached_welcome: false,
            lasted: Duration::ZERO,
            restart: false,
            shutdown: false,
            vault_failed: false,
        }
    }
}

type InFlight = Arc<Mutex<HashMap<String, watch::Sender<bool>>>>;

#[derive(Clone)]
struct RequestCtx {
    dispatcher: Arc<Dispatcher>,
    limits: Limits,
    out: mpsc::Sender<Message>,
    inflight: InFlight,
    pause_tx: watch::Sender<bool>,
    end_rx: watch::Receiver<bool>,
}

pub struct Client {
    settings: ClientSettings,
    vault: Arc<dyn TokenVault>,
    dispatcher: Arc<Dispatcher>,
    pause: PauseState,
    sink: StatusSink,
    tls: Mutex<Option<Arc<rustls::ClientConfig>>>,
    pairing: Mutex<Option<SecretString>>,
    pairing_notify: Notify,
    shutdown_tx: watch::Sender<bool>,
    pause_tx: watch::Sender<bool>,
    restart_tx: watch::Sender<u64>,
}

impl Client {
    pub fn new(
        settings: ClientSettings,
        vault: Arc<dyn TokenVault>,
        dispatcher: Arc<Dispatcher>,
        pause: PauseState,
        sink: StatusSink,
    ) -> Result<Arc<Self>, ClientError> {
        validate_server_url(&settings.server_url)?;
        let initial_pause = pause.is_paused();
        Ok(Arc::new(Self {
            settings,
            vault,
            dispatcher,
            pause,
            sink,
            tls: Mutex::new(None),
            pairing: Mutex::new(None),
            pairing_notify: Notify::new(),
            shutdown_tx: watch::channel(false).0,
            pause_tx: watch::channel(initial_pause).0,
            restart_tx: watch::channel(0u64).0,
        }))
    }

    /// Guarda o código digitado pelo usuário e força nova tentativa agora.
    pub fn submit_pairing_code(&self, input: &str) -> Result<(), PairingError> {
        let code = normalize_code(input)?;
        *self.pairing.lock().unwrap_or_else(|p| p.into_inner()) = Some(SecretString::new(code));
        self.pairing_notify.notify_one();
        self.restart_tx.send_modify(|n| *n += 1);
        Ok(())
    }

    /// Avisa que a pausa mudou (bandeja ou UI): informa o servidor e cancela o que está em andamento.
    pub fn notify_pause_changed(&self) {
        self.pause_tx.send_replace(self.pause.is_paused());
    }

    /// Encerra o laço de conexão.
    pub fn shutdown(&self) {
        self.shutdown_tx.send_replace(true);
    }

    fn emit(&self, status: Status) {
        (self.sink)(status);
    }

    fn note(&self, level: Level, message: &str) {
        self.dispatcher.note(level, message);
    }

    fn tls_config(&self) -> Result<Arc<rustls::ClientConfig>, ClientError> {
        let mut slot = self.tls.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(config) = slot.as_ref() {
            return Ok(config.clone());
        }
        let config = native_tls_config()?;
        *slot = Some(config.clone());
        Ok(config)
    }

    fn is_shutdown(&self) -> bool {
        *self.shutdown_tx.borrow()
    }

    /// Dorme `delay`; acorda antes se pedirem encerramento ou nova tentativa. `true` = encerrar.
    async fn sleep_or_wake(&self, delay: Duration, restart_rx: &mut watch::Receiver<u64>) -> bool {
        tokio::select! {
            _ = tokio::time::sleep(delay) => false,
            _ = restart_rx.changed() => false,
            _ = wait_flag(self.shutdown_tx.subscribe()) => true,
        }
    }

    /// Diz se o token do cofre pertence ao host configurado agora.
    ///
    /// Falso quando o host gravado está vazio (versão antiga do cofre) ou é
    /// outro: nesse caso o app pede código novo em vez de mandar o segredo.
    fn stored_token_matches(&self, stored: &StoredToken) -> bool {
        let Ok(url) = Url::parse(self.settings.server_url.trim()) else {
            return false;
        };
        let Some(host) = crate::config::server_host(&url) else {
            return false;
        };
        !stored.host().is_empty() && stored.host() == host
    }

    /// Escolhe como autenticar. Código novo tem prioridade sobre o token.
    /// Sem nenhum dos dois, fica esperando o usuário. `None` = encerrar.
    async fn pick_auth(&self, reason: PairingReason) -> Option<Auth> {
        loop {
            if self.is_shutdown() {
                return None;
            }
            if let Some(code) = self
                .pairing
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .take()
            {
                return Some(Auth::PairingCode(code));
            }
            match self.vault.load() {
                Ok(Some(stored)) if self.stored_token_matches(&stored) => {
                    return Some(Auth::Token(stored.token().clone()));
                }
                Ok(Some(stored)) => {
                    // A-1: token de outro host (ou sem host) nunca é enviado.
                    let gravado = if stored.host().is_empty() {
                        "sem host"
                    } else {
                        stored.host()
                    };
                    self.note(
                        Level::Warn,
                        &format!(
                            "token guardado é de outro servidor ({gravado}); peço pareamento novo"
                        ),
                    );
                    self.emit(Status::NeedsPairing(reason));
                    tokio::select! {
                        _ = self.pairing_notify.notified() => {}
                        _ = wait_flag(self.shutdown_tx.subscribe()) => return None,
                    }
                }
                Ok(None) => {
                    self.emit(Status::NeedsPairing(reason));
                    tokio::select! {
                        _ = self.pairing_notify.notified() => {}
                        _ = wait_flag(self.shutdown_tx.subscribe()) => return None,
                    }
                }
                Err(error) => {
                    self.note(
                        Level::Error,
                        &format!("cofre do token indisponível: {error}"),
                    );
                    self.emit(Status::VaultFailed);
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_secs(10)) => {}
                        _ = wait_flag(self.shutdown_tx.subscribe()) => return None,
                    }
                }
            }
        }
    }

    /// Laço principal: conecta, atende, reconecta. Só termina em `shutdown`,
    /// versão incompatível ou substituição por outra conexão.
    pub async fn run(self: Arc<Self>) {
        let mut backoff = Backoff::standard();
        let mut reason = PairingReason::FirstRun;
        loop {
            if self.is_shutdown() {
                break;
            }
            let mut restart_rx = self.restart_tx.subscribe();
            let Some(auth) = self.pick_auth(reason).await else {
                break;
            };
            let using_pairing = matches!(auth, Auth::PairingCode(_));
            let pairing_copy = match &auth {
                Auth::PairingCode(code) => Some(code.clone()),
                Auth::Token(_) => None,
            };
            self.emit(Status::Connecting);
            let outcome = self.connect_and_serve(&auth, restart_rx.clone()).await;
            if outcome.shutdown || self.is_shutdown() {
                break;
            }
            if outcome.reached_welcome && outcome.lasted >= STABLE_SESSION {
                backoff.reset();
            }
            if outcome.vault_failed {
                self.emit(Status::VaultFailed);
            }
            match outcome.disposition {
                Disposition::Retry | Disposition::RetryAfter(_) => {
                    // Código ainda não consumido pelo servidor: guarda para a próxima tentativa.
                    if using_pairing && !outcome.reached_welcome {
                        let mut slot = self.pairing.lock().unwrap_or_else(|p| p.into_inner());
                        if slot.is_none() {
                            *slot = pairing_copy;
                        }
                    }
                    if outcome.restart {
                        continue;
                    }
                    let delay = match outcome.disposition {
                        Disposition::RetryAfter(d) => d,
                        _ => backoff.next_delay(clock_jitter()),
                    };
                    self.emit(Status::WaitingRetry {
                        secs: delay.as_secs().max(1),
                    });
                    if self.sleep_or_wake(delay, &mut restart_rx).await {
                        break;
                    }
                }
                Disposition::ClearTokenAndPair => {
                    if let Err(error) = self.vault.delete() {
                        self.note(Level::Error, &format!("falha ao apagar o token: {error}"));
                    }
                    self.note(Level::Warn, "token recusado ou revogado: pareie de novo");
                    reason = PairingReason::TokenRejected;
                }
                Disposition::NeedsNewPairingCode => {
                    reason = PairingReason::CodeRejected;
                    if outcome.vault_failed {
                        reason = PairingReason::FirstRun;
                    }
                }
                Disposition::UpdateRequired => {
                    self.note(
                        Level::Error,
                        "versão do protocolo incompatível: atualize o app",
                    );
                    self.emit(Status::UpdateRequired);
                    return;
                }
                Disposition::Stop => {
                    self.note(
                        Level::Warn,
                        "outra conexão deste dispositivo assumiu; parando",
                    );
                    self.emit(Status::Replaced);
                    return;
                }
            }
        }
        self.emit(Status::Stopped);
    }

    async fn connect_and_serve(
        &self,
        auth: &Auth,
        restart_rx: watch::Receiver<u64>,
    ) -> SessionOutcome {
        let url = match Url::parse(&self.settings.server_url) {
            Ok(url) => url,
            Err(_) => return SessionOutcome::early(Disposition::Retry),
        };
        let secure = url.scheme() == "wss";
        let host = match url.host() {
            Some(Host::Domain(d)) => d.to_owned(),
            Some(Host::Ipv4(ip)) => ip.to_string(),
            Some(Host::Ipv6(ip)) => ip.to_string(),
            None => return SessionOutcome::early(Disposition::Retry),
        };
        let port = url
            .port_or_known_default()
            .unwrap_or(if secure { 443 } else { 80 });
        // Só o host vai para o log: o caminho da URL pode ser sensível.
        self.note(Level::Info, &format!("conectando a {host}:{port}"));

        let tcp = match tokio::time::timeout(
            self.settings.connect_timeout,
            TcpStream::connect((host.as_str(), port)),
        )
        .await
        {
            Ok(Ok(tcp)) => tcp,
            Ok(Err(error)) => {
                self.note(
                    Level::Warn,
                    &format!("falha de rede ao conectar: {}", error.kind()),
                );
                return SessionOutcome::early(Disposition::Retry);
            }
            Err(_) => {
                self.note(Level::Warn, "tempo esgotado ao conectar");
                return SessionOutcome::early(Disposition::Retry);
            }
        };
        let _ = tcp.set_nodelay(true);

        let mut request = match url.as_str().into_client_request() {
            Ok(request) => request,
            Err(_) => return SessionOutcome::early(Disposition::Retry),
        };
        request.headers_mut().insert(
            "Sec-WebSocket-Protocol",
            HeaderValue::from_static(SUBPROTOCOL),
        );
        let ws_config = WebSocketConfig {
            max_message_size: Some(MAX_FRAME_BYTES),
            max_frame_size: Some(MAX_FRAME_BYTES),
            ..WebSocketConfig::default()
        };

        if secure {
            let config = match self.tls_config() {
                Ok(config) => config,
                Err(error) => {
                    self.note(Level::Error, &error.to_string());
                    return SessionOutcome::early(Disposition::Retry);
                }
            };
            let Ok(server_name) = ServerName::try_from(host.clone()) else {
                self.note(Level::Error, "nome do servidor inválido para TLS");
                return SessionOutcome::early(Disposition::Retry);
            };
            let tls = match tokio::time::timeout(
                self.settings.connect_timeout,
                TlsConnector::from(config).connect(server_name, tcp),
            )
            .await
            {
                Ok(Ok(tls)) => tls,
                Ok(Err(error)) => {
                    // Certificado inválido cai aqui; a conexão é recusada, nunca "relaxada".
                    self.note(Level::Error, &format!("TLS recusado: {}", error.kind()));
                    return SessionOutcome::early(Disposition::Retry);
                }
                Err(_) => {
                    self.note(Level::Warn, "tempo esgotado no TLS");
                    return SessionOutcome::early(Disposition::Retry);
                }
            };
            match tokio::time::timeout(
                self.settings.connect_timeout,
                client_async_with_config(request, tls, Some(ws_config)),
            )
            .await
            {
                Ok(Ok((ws, _response))) => self.serve(ws, auth, restart_rx).await,
                Ok(Err(error)) => {
                    self.note(
                        Level::Warn,
                        &format!("handshake recusado: {}", short_ws_error(&error)),
                    );
                    SessionOutcome::early(Disposition::Retry)
                }
                Err(_) => SessionOutcome::early(Disposition::Retry),
            }
        } else {
            match tokio::time::timeout(
                self.settings.connect_timeout,
                client_async_with_config(request, tcp, Some(ws_config)),
            )
            .await
            {
                Ok(Ok((ws, _response))) => self.serve(ws, auth, restart_rx).await,
                Ok(Err(error)) => {
                    self.note(
                        Level::Warn,
                        &format!("handshake recusado: {}", short_ws_error(&error)),
                    );
                    SessionOutcome::early(Disposition::Retry)
                }
                Err(_) => SessionOutcome::early(Disposition::Retry),
            }
        }
    }

    async fn serve<S>(
        &self,
        ws: WebSocketStream<S>,
        auth: &Auth,
        mut restart_rx: watch::Receiver<u64>,
    ) -> SessionOutcome
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let started = Instant::now();
        let using_pairing = matches!(auth, Auth::PairingCode(_));
        let (mut sink, mut stream) = ws.split();
        let (out_tx, mut out_rx) = mpsc::channel::<Message>(64);
        let mut writer = tokio::spawn(async move {
            while let Some(message) = out_rx.recv().await {
                let closing = matches!(message, Message::Close(_));
                if sink.send(message).await.is_err() || closing {
                    break;
                }
            }
            let _ = sink.close().await;
        });

        // hello: único lugar onde o segredo trafega.
        let hello = protocol::hello_frame(
            &protocol::new_id(),
            auth,
            &self.settings.device,
            self.pause.is_paused(),
        );
        if out_tx.send(Message::Text(hello)).await.is_err() {
            return SessionOutcome::early(Disposition::Retry);
        }

        let welcome = match tokio::time::timeout(
            self.settings.hello_timeout,
            wait_welcome(&mut stream, using_pairing),
        )
        .await
        {
            Ok(Ok(welcome)) => welcome,
            Ok(Err(disposition)) => {
                finish_writer(&out_tx, writer).await;
                return SessionOutcome::early(disposition);
            }
            Err(_) => {
                self.note(Level::Warn, "o servidor não respondeu o hello a tempo");
                finish_writer(&out_tx, writer).await;
                return SessionOutcome::early(Disposition::Retry);
            }
        };

        // Primeiro pareamento: o token vem uma única vez; sem cofre, o pareamento seria perdido.
        if using_pairing {
            // O token passa a valer só para o host onde foi pareado (A-1).
            let pair_host = Url::parse(self.settings.server_url.trim())
                .ok()
                .and_then(|url| crate::config::server_host(&url))
                .unwrap_or_default();
            match &welcome.token {
                Some(token) => {
                    let stored = StoredToken::new(pair_host, token.clone());
                    if let Err(error) = self.vault.save(&stored) {
                        self.note(
                            Level::Error,
                            &format!("não foi possível guardar o token: {error}"),
                        );
                        finish_writer(&out_tx, writer).await;
                        let mut outcome = SessionOutcome::early(Disposition::NeedsNewPairingCode);
                        outcome.vault_failed = true;
                        return outcome;
                    }
                    self.note(
                        Level::Info,
                        "pareamento concluído; token guardado no cofre do sistema",
                    );
                }
                None => {
                    self.note(Level::Error, "o servidor não enviou token no pareamento");
                    finish_writer(&out_tx, writer).await;
                    return SessionOutcome::early(Disposition::NeedsNewPairingCode);
                }
            }
        }

        self.dispatcher.set_limits(welcome.limits);
        self.emit(Status::Connected);
        self.note(Level::Info, "conectado ao servidor");

        let heartbeat = Duration::from_secs(welcome.heartbeat_interval_s);
        let semaphore = Arc::new(Semaphore::new(MAX_CONCURRENT_REQUESTS));
        let inflight: InFlight = Arc::new(Mutex::new(HashMap::new()));
        let (end_tx, end_rx) = watch::channel(false);
        let ctx = RequestCtx {
            dispatcher: self.dispatcher.clone(),
            limits: welcome.limits,
            out: out_tx.clone(),
            inflight: inflight.clone(),
            pause_tx: self.pause_tx.clone(),
            end_rx,
        };
        let mut pause_rx = self.pause_tx.subscribe();
        let mut last_ping = tokio::time::Instant::now();
        let mut bad_frames = 0u32;
        let mut restart = false;
        let mut shutdown = false;

        let disposition = loop {
            let deadline = last_ping + heartbeat * 3;
            tokio::select! {
                biased;
                _ = wait_flag(self.shutdown_tx.subscribe()) => {
                    shutdown = true;
                    break Disposition::Retry;
                }
                _ = restart_rx.changed() => {
                    restart = true;
                    break Disposition::Retry;
                }
                _ = &mut writer => {
                    self.note(Level::Warn, "falha ao escrever no servidor");
                    break Disposition::Retry;
                }
                changed = pause_rx.changed() => {
                    if changed.is_err() { break Disposition::Retry; }
                    let paused = *pause_rx.borrow_and_update();
                    self.note(Level::Info, if paused { "app pausado" } else { "app retomado" });
                    let _ = out_tx.send(Message::Text(protocol::event_pause_changed(paused))).await;
                }
                _ = tokio::time::sleep_until(deadline) => {
                    self.note(Level::Warn, "3 intervalos sem ping: reconectando");
                    break Disposition::Retry;
                }
                frame = stream.next() => {
                    let message = match frame {
                        None => break Disposition::Retry,
                        Some(Err(error)) => {
                            self.note(Level::Warn, &format!("conexão interrompida: {}", short_ws_error(&error)));
                            break Disposition::Retry;
                        }
                        Some(Ok(message)) => message,
                    };
                    let text = match message {
                        Message::Text(text) => text,
                        Message::Close(frame) => {
                            let code = frame.map(|f| u16::from(f.code)).unwrap_or(close_code::NORMAL);
                            break classify_close_code(code, using_pairing);
                        }
                        Message::Binary(_) => {
                            // O protocolo só usa texto: binário é violação.
                            self.note(Level::Warn, "quadro binário recebido; fechando");
                            let _ = out_tx.send(Message::Close(Some(CloseFrame {
                                code: CloseCode::Unsupported,
                                reason: "texto apenas".into(),
                            }))).await;
                            break Disposition::Retry;
                        }
                        // Ping e Pong do próprio WebSocket são tratados pela biblioteca.
                        _ => continue,
                    };
                    match protocol::parse_inbound(&text) {
                        Err(ParseError::UnsupportedVersion) => break Disposition::UpdateRequired,
                        Err(error) => {
                            bad_frames += 1;
                            self.note(Level::Warn, &format!("quadro recusado: {error}"));
                            if bad_frames >= MAX_BAD_FRAMES { break Disposition::Retry; }
                        }
                        Ok(inbound) => {
                            bad_frames = 0;
                            match inbound {
                                Inbound::Ping { id } => {
                                    last_ping = tokio::time::Instant::now();
                                    let _ = out_tx.send(Message::Text(protocol::pong_frame(&id, self.pause.is_paused()))).await;
                                }
                                Inbound::Request(request) => {
                                    self.start_request(&ctx, &semaphore, request).await;
                                }
                                Inbound::Cancel { target_id } => {
                                    let map = inflight.lock().unwrap_or_else(|p| p.into_inner());
                                    if let Some(cancel) = map.get(&target_id) {
                                        cancel.send_replace(true);
                                    }
                                }
                                Inbound::Revoked => {
                                    self.note(Level::Warn, "este dispositivo foi revogado no dashboard");
                                    break Disposition::ClearTokenAndPair;
                                }
                                Inbound::Error(error) => {
                                    self.note(Level::Warn, &format!("erro do servidor: {}", error.code));
                                    break classify_server_error(&error.code, using_pairing, error.retry_after_s);
                                }
                                Inbound::Welcome(_) | Inbound::Ignored => {}
                            }
                        }
                    }
                }
            }
        };

        // Fim da sessão: aborta o que está em andamento e fecha com educação.
        end_tx.send_replace(true);
        if disposition == Disposition::Retry && (shutdown || restart) {
            let _ = out_tx
                .send(Message::Close(Some(CloseFrame {
                    code: CloseCode::Normal,
                    reason: "".into(),
                })))
                .await;
        }
        finish_writer(&out_tx, writer).await;
        SessionOutcome {
            disposition,
            reached_welcome: true,
            lasted: started.elapsed(),
            restart,
            shutdown,
            vault_failed: false,
        }
    }

    /// Registra o request e o executa em tarefa própria, respeitando o limite de 4.
    async fn start_request(
        &self,
        ctx: &RequestCtx,
        semaphore: &Arc<Semaphore>,
        request: IncomingRequest,
    ) {
        let tool = Tool::parse(&request.tool_name);
        let permit = match semaphore.clone().try_acquire_owned() {
            Ok(permit) => permit,
            Err(_) => {
                // O servidor nunca deveria passar de 4; se passar, recusa em vez de enfileirar sem limite.
                self.dispatcher.log_abort(&request, ErrorCode::Internal);
                let error = ToolError::new(
                    ErrorCode::Internal,
                    "limite de requests simultâneos atingido",
                );
                let _ = ctx
                    .out
                    .send(Message::Text(protocol::response_err(
                        &request.id,
                        tool,
                        &error,
                    )))
                    .await;
                return;
            }
        };
        let (cancel_tx, cancel_rx) = watch::channel(false);
        {
            let mut map = ctx.inflight.lock().unwrap_or_else(|p| p.into_inner());
            if map.contains_key(&request.id) {
                // id repetido enquanto o anterior roda: ignora o segundo.
                self.note(Level::Warn, "request com id repetido ignorado");
                return;
            }
            map.insert(request.id.clone(), cancel_tx);
        }
        tokio::spawn(handle_request(ctx.clone(), request, permit, cancel_rx));
    }
}

enum Verdict {
    Done(ToolReport),
    Aborted(ErrorCode),
    /// A conexão acabou: ninguém para receber a resposta.
    Ended,
    Failed,
}

async fn handle_request(
    ctx: RequestCtx,
    req: IncomingRequest,
    _permit: OwnedSemaphorePermit,
    cancel_rx: watch::Receiver<bool>,
) {
    let tool = Tool::parse(&req.tool_name);
    // O terminal tem prazo próprio (comandos longos); as demais usam o do request.
    let timeout = ctx.dispatcher.outer_timeout(&req).unwrap_or_else(|| {
        Duration::from_millis(
            req.timeout_ms
                .min(ctx.limits.max_timeout_ms)
                .max(MIN_TIMEOUT_MS),
        )
    });
    let pause_rx = ctx.pause_tx.subscribe();
    let dispatcher = ctx.dispatcher.clone();
    let work_req = req.clone();
    let work = tokio::task::spawn_blocking(move || dispatcher.handle(&work_req));

    let verdict = tokio::select! {
        done = work => match done {
            Ok(report) => Verdict::Done(report),
            Err(_) => Verdict::Failed,
        },
        _ = tokio::time::sleep(timeout) => Verdict::Aborted(ErrorCode::Timeout),
        _ = wait_flag(cancel_rx) => Verdict::Aborted(ErrorCode::Cancelled),
        _ = wait_paused(pause_rx) => Verdict::Aborted(ErrorCode::Cancelled),
        _ = wait_flag(ctx.end_rx.clone()) => Verdict::Ended,
    };
    ctx.inflight
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(&req.id);
    // Prazo, cancelamento, pausa ou conexão caída: o trabalho em segundo plano
    // não pode continuar (o terminal mata o processo filho).
    if !matches!(verdict, Verdict::Done(_)) {
        ctx.dispatcher.cancel_request(&req.id);
    }

    let (frame, target, error_code) = match verdict {
        Verdict::Done(report) => match report.outcome {
            Ok(result) => {
                let frame = fit_frame(
                    &req.id,
                    tool,
                    match report.tool {
                        Some(t) => protocol::response_ok(&req.id, t, result),
                        None => protocol::response_err(
                            &req.id,
                            None,
                            &ToolError::new(ErrorCode::Internal, "resposta sem ferramenta"),
                        ),
                    },
                    ctx.limits.max_frame_bytes,
                );
                (frame, report.target, None)
            }
            Err(error) => (
                protocol::response_err(&req.id, tool, &error),
                report.target,
                Some(error.code),
            ),
        },
        Verdict::Aborted(code) => {
            ctx.dispatcher.log_abort(&req, code);
            let message = if code == ErrorCode::Timeout {
                "o prazo do request estourou"
            } else {
                "request cancelado"
            };
            (
                protocol::response_err(&req.id, tool, &ToolError::new(code, message)),
                None,
                Some(code),
            )
        }
        Verdict::Failed => {
            ctx.dispatcher.log_abort(&req, ErrorCode::Internal);
            (
                protocol::response_err(
                    &req.id,
                    tool,
                    &ToolError::new(ErrorCode::Internal, "falha interna"),
                ),
                None,
                Some(ErrorCode::Internal),
            )
        }
        Verdict::Ended => {
            ctx.dispatcher.log_abort(&req, ErrorCode::Cancelled);
            return;
        }
    };
    if ctx.out.send(Message::Text(frame)).await.is_err() {
        return;
    }
    // Linha de log para o dashboard: só metadados, nunca conteúdo.
    if let Some(event) = protocol::event_action_log(
        &req.id,
        tool,
        req.requester.as_deref(),
        target.as_deref(),
        error_code,
    ) {
        let _ = ctx.out.send(Message::Text(event)).await;
    }
}

/// Espera o `welcome`. Devolve a decisão se o servidor recusar ou fechar antes.
async fn wait_welcome<St>(stream: &mut St, using_pairing: bool) -> Result<Welcome, Disposition>
where
    St: futures_util::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    loop {
        match stream.next().await {
            None | Some(Err(_)) => return Err(Disposition::Retry),
            Some(Ok(Message::Text(text))) => match protocol::parse_inbound(&text) {
                Ok(Inbound::Welcome(welcome)) => return Ok(welcome),
                Ok(Inbound::Error(error)) => {
                    return Err(classify_server_error(
                        &error.code,
                        using_pairing,
                        error.retry_after_s,
                    ))
                }
                Ok(Inbound::Revoked) => return Err(Disposition::ClearTokenAndPair),
                Err(ParseError::UnsupportedVersion) => return Err(Disposition::UpdateRequired),
                // Qualquer outra coisa antes do welcome é ignorada; o prazo do hello protege.
                _ => {}
            },
            Some(Ok(Message::Close(frame))) => {
                let code = frame
                    .map(|f| u16::from(f.code))
                    .unwrap_or(close_code::NORMAL);
                return Err(classify_close_code(code, using_pairing));
            }
            Some(Ok(Message::Binary(_))) => return Err(Disposition::Retry),
            Some(Ok(_)) => {}
        }
    }
}

/// Fecha o canal do escritor e espera um pouco ele esvaziar a fila.
async fn finish_writer(out_tx: &mpsc::Sender<Message>, mut writer: tokio::task::JoinHandle<()>) {
    // O quadro Close encerra o escritor depois de esvaziar a fila; prazo curto de segurança.
    let _ = out_tx
        .send(Message::Close(Some(CloseFrame {
            code: CloseCode::Normal,
            reason: "".into(),
        })))
        .await;
    if tokio::time::timeout(Duration::from_secs(2), &mut writer)
        .await
        .is_err()
    {
        writer.abort();
    }
}

/// Resumo curto de erro do WebSocket, sem detalhes de rede nem cabeçalhos.
fn short_ws_error(error: &tokio_tungstenite::tungstenite::Error) -> String {
    use tokio_tungstenite::tungstenite::Error;
    match error {
        Error::Http(response) => format!("HTTP {}", response.status().as_u16()),
        Error::ConnectionClosed | Error::AlreadyClosed => "conexão fechada".into(),
        Error::Capacity(_) => "quadro acima do limite".into(),
        Error::Protocol(_) => "violação de protocolo".into(),
        Error::Io(e) => format!("erro de E/S ({})", e.kind()),
        _ => "erro".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn small_frames_pass_through() {
        let frame =
            protocol::response_ok("req-aaaa0001", Tool::AppList, serde_json::json!({"a": 1}));
        assert_eq!(
            fit_frame("req-aaaa0001", Some(Tool::AppList), frame.clone(), 10_000),
            frame
        );
    }

    #[test]
    fn oversized_response_becomes_too_large() {
        let big = "x".repeat(5_000);
        let frame = protocol::response_ok(
            "req-aaaa0001",
            Tool::FileRead,
            serde_json::json!({ "content": big }),
        );
        let fitted = fit_frame("req-aaaa0001", Some(Tool::FileRead), frame, 1_000);
        let value: Value = serde_json::from_str(&fitted).unwrap();
        assert_eq!(value["id"], "req-aaaa0001");
        assert_eq!(value["payload"]["ok"], false);
        assert_eq!(value["payload"]["error"]["code"], "too_large");
        assert!(fitted.len() <= 1_000);
    }

    #[test]
    fn tls_config_builds_without_global_provider() {
        // Provedor ring explícito: não pode depender de `install_default`.
        let config = tls_config_from_roots(RootCertStore::empty()).unwrap();
        assert!(config.alpn_protocols.is_empty());
    }

    #[test]
    fn insecure_urls_are_refused_by_the_client() {
        use crate::apps::{AllowedApps, UnsupportedApps};
        use crate::handlers::{DenyAll, DispatcherOptions};
        use crate::log::LocalLog;
        use crate::permissions::FolderPermissions;
        use crate::vault::MemoryVault;
        use std::sync::RwLock;

        let dir = tempfile::TempDir::new().unwrap();
        let log = Arc::new(LocalLog::new(dir.path().join("a.log"), 100_000, 1));
        let pause = PauseState::default();
        let dispatcher = Arc::new(Dispatcher::new(
            Arc::new(RwLock::new(FolderPermissions::new())),
            Arc::new(RwLock::new(AllowedApps::new())),
            Arc::new(UnsupportedApps),
            Arc::new(DenyAll),
            pause.clone(),
            log,
            DispatcherOptions::default(),
        ));
        let device = DeviceInfo {
            name: "Teste".into(),
            os: "macos".into(),
            app_version: "0.1.0".into(),
            locale: "pt-BR".into(),
        };
        let sink: StatusSink = Arc::new(|_| {});
        let vault: Arc<dyn TokenVault> = Arc::new(MemoryVault::new());
        for url in [
            "ws://exemplo.com/desktop",
            "http://exemplo.com",
            "wss://",
            "ws://127.0.0.1.exemplo.com",
        ] {
            let result = Client::new(
                ClientSettings::new(url, device.clone()),
                vault.clone(),
                dispatcher.clone(),
                pause.clone(),
                sink.clone(),
            );
            assert!(result.is_err(), "{url}");
        }
        let ok = Client::new(
            ClientSettings::new("wss://cortex.exemplo.com/desktop", device),
            vault,
            dispatcher,
            pause,
            sink,
        );
        assert!(ok.is_ok());
    }

    #[tokio::test]
    async fn wait_paused_ignores_current_value_and_fires_on_next_pause() {
        let (tx, rx) = watch::channel(true);
        let waiter = tokio::spawn(wait_paused(rx));
        tokio::task::yield_now().await;
        assert!(!waiter.is_finished(), "o valor atual não conta");
        tx.send_replace(false);
        tokio::task::yield_now().await;
        assert!(!waiter.is_finished());
        tx.send_replace(true);
        tokio::time::timeout(Duration::from_secs(1), waiter)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn wait_flag_fires_even_if_already_set() {
        let (tx, rx) = watch::channel(false);
        tx.send_replace(true);
        tokio::time::timeout(Duration::from_secs(1), wait_flag(rx))
            .await
            .unwrap();
    }
}
