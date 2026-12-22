//! Protocolo Cortex Desktop v1 (lado do app): tipos, limites, leitura e montagem
//! de quadros JSON. Segue `protocol/PROTOCOL.md` e `protocol/schema.json`.
//!
//! Aqui não há E/S nem relógio de rede: só funções puras, testáveis em Linux.

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use serde_json::{json, Map, Value};
use thiserror::Error;

use crate::vault::SecretString;

pub const PROTOCOL_VERSION: u64 = 1;
/// Subprotocolo enviado em `Sec-WebSocket-Protocol`.
pub const SUBPROTOCOL: &str = "cortex-desktop.v1";

/// Limites duros do protocolo (o servidor pode anunciar valores menores).
pub const MAX_FRAME_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_FILE_BYTES: usize = 1024 * 1024;
pub const MAX_LIST_ENTRIES: usize = 500;
pub const DEFAULT_TIMEOUT_MS: u64 = 30_000;
pub const MIN_TIMEOUT_MS: u64 = 1_000;
pub const MAX_TIMEOUT_MS: u64 = 120_000;
pub const MAX_CONCURRENT_REQUESTS: usize = 4;
pub const MAX_PATH_LEN: usize = 4096;
pub const MAX_MESSAGE_TEXT: usize = 500;
pub const MAX_LABEL_LEN: usize = 80;

/// Códigos de fechamento WebSocket (seção 11 do PROTOCOL.md).
pub mod close_code {
    pub const NORMAL: u16 = 1000;
    pub const TOO_BIG: u16 = 1009;
    pub const REVOKED: u16 = 4001;
    pub const REPLACED: u16 = 4009;
    pub const BAD_HELLO: u16 = 4400;
    pub const AUTH_REFUSED: u16 = 4401;
    pub const HELLO_TIMEOUT: u16 = 4408;
    pub const UNSUPPORTED_VERSION: u16 = 4409;
    pub const RATE_LIMITED: u16 = 4429;
}

/// Ferramentas conhecidas por esta versão do app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    AppList,
    AppOpen,
    AppClose,
    FileRead,
    FileWrite,
    FileList,
    BrowserTabs,
    BrowserRead,
    BrowserClick,
    BrowserType,
    BrowserScroll,
    BrowserNavigate,
    BrowserOpen,
    BrowserScreenshot,
    BrowserClose,
    FileMove,
    FileMkdir,
    FileDelete,
    /// Comando de shell no computador do usuário (opção do app, desligada por padrão).
    Terminal,
    /// Lê uma página pública numa janela do app, no IP do usuário (navegador humano).
    WebFetch,
}

impl Tool {
    pub fn as_str(self) -> &'static str {
        match self {
            Tool::AppList => "app_list",
            Tool::AppOpen => "app_open",
            Tool::AppClose => "app_close",
            Tool::FileRead => "file_read",
            Tool::FileWrite => "file_write",
            Tool::FileList => "file_list",
            Tool::BrowserTabs => "browser_tabs",
            Tool::BrowserRead => "browser_read",
            Tool::BrowserClick => "browser_click",
            Tool::BrowserType => "browser_type",
            Tool::BrowserScroll => "browser_scroll",
            Tool::BrowserNavigate => "browser_navigate",
            Tool::BrowserOpen => "browser_open",
            Tool::BrowserScreenshot => "browser_screenshot",
            Tool::BrowserClose => "browser_close",
            Tool::FileMove => "file_move",
            Tool::FileMkdir => "file_mkdir",
            Tool::FileDelete => "file_delete",
            Tool::Terminal => "terminal",
            Tool::WebFetch => "web_fetch",
        }
    }

    /// Operação equivalente na ponte da extensão (`protocol/BROWSER_BRIDGE.md`).
    /// `None` para as ferramentas que não passam pelo navegador.
    pub fn browser_op(self) -> Option<&'static str> {
        Some(match self {
            Tool::BrowserTabs => "tabs_list",
            Tool::BrowserRead => "tab_read",
            Tool::BrowserClick => "tab_click",
            Tool::BrowserType => "tab_type",
            Tool::BrowserScroll => "tab_scroll",
            Tool::BrowserNavigate => "tab_navigate",
            Tool::BrowserOpen => "tab_open",
            Tool::BrowserScreenshot => "tab_screenshot",
            Tool::BrowserClose => "tab_close",
            _ => return None,
        })
    }

    pub fn is_browser(self) -> bool {
        self.browser_op().is_some()
    }

    pub fn parse(name: &str) -> Option<Tool> {
        Some(match name {
            "app_list" => Tool::AppList,
            "app_open" => Tool::AppOpen,
            "app_close" => Tool::AppClose,
            "file_read" => Tool::FileRead,
            "file_write" => Tool::FileWrite,
            "file_list" => Tool::FileList,
            "browser_tabs" => Tool::BrowserTabs,
            "browser_read" => Tool::BrowserRead,
            "browser_click" => Tool::BrowserClick,
            "browser_type" => Tool::BrowserType,
            "browser_scroll" => Tool::BrowserScroll,
            "browser_navigate" => Tool::BrowserNavigate,
            "browser_open" => Tool::BrowserOpen,
            "browser_screenshot" => Tool::BrowserScreenshot,
            "browser_close" => Tool::BrowserClose,
            "file_move" => Tool::FileMove,
            "file_mkdir" => Tool::FileMkdir,
            "file_delete" => Tool::FileDelete,
            "terminal" => Tool::Terminal,
            "web_fetch" => Tool::WebFetch,
            _ => return None,
        })
    }
}

/// Códigos de erro de ferramenta (`response` com `ok = false`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    PermissionDenied,
    Paused,
    NotFound,
    Timeout,
    InvalidParams,
    AlreadyExists,
    TooLarge,
    NotAFile,
    NotADirectory,
    UserDeclined,
    UnsupportedTool,
    Cancelled,
    /// A extensão do navegador não está conectada (ou a ponte está desligada).
    BrowserNotConnected,
    /// A referência de elemento não vale mais (a página mudou ou navegou).
    StaleRef,
    Internal,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::PermissionDenied => "permission_denied",
            ErrorCode::Paused => "paused",
            ErrorCode::NotFound => "not_found",
            ErrorCode::Timeout => "timeout",
            ErrorCode::InvalidParams => "invalid_params",
            ErrorCode::AlreadyExists => "already_exists",
            ErrorCode::TooLarge => "too_large",
            ErrorCode::NotAFile => "not_a_file",
            ErrorCode::NotADirectory => "not_a_directory",
            ErrorCode::UserDeclined => "user_declined",
            ErrorCode::UnsupportedTool => "unsupported_tool",
            ErrorCode::Cancelled => "cancelled",
            ErrorCode::BrowserNotConnected => "browser_not_connected",
            ErrorCode::StaleRef => "stale_ref",
            ErrorCode::Internal => "internal",
        }
    }
}

/// Erro de ferramenta: código padronizado e texto curto, sem segredo e sem caminho.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{}: {message}", .code.as_str())]
pub struct ToolError {
    pub code: ErrorCode,
    pub message: String,
}

impl ToolError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

/// Limites negociados na conexão.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub max_frame_bytes: usize,
    pub max_file_bytes: usize,
    pub max_list_entries: usize,
    pub max_timeout_ms: u64,
}

impl Limits {
    /// Tetos que este app aceita, não importa o que o servidor anuncie.
    pub fn local() -> Self {
        Self {
            max_frame_bytes: MAX_FRAME_BYTES,
            max_file_bytes: MAX_FILE_BYTES,
            max_list_entries: MAX_LIST_ENTRIES,
            max_timeout_ms: MAX_TIMEOUT_MS,
        }
    }

    /// Menor valor entre o que o servidor anunciou e o teto local.
    pub fn clamp_to(&self, server: &Limits) -> Limits {
        Limits {
            max_frame_bytes: self.max_frame_bytes.min(server.max_frame_bytes).max(1),
            max_file_bytes: self.max_file_bytes.min(server.max_file_bytes).max(1),
            max_list_entries: self.max_list_entries.min(server.max_list_entries).max(1),
            max_timeout_ms: self
                .max_timeout_ms
                .min(server.max_timeout_ms)
                .max(MIN_TIMEOUT_MS),
        }
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self::local()
    }
}

/// Como o app se autentica no `hello`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Auth {
    /// Primeira conexão: código `XXXX-XXXX` gerado no dashboard.
    PairingCode(SecretString),
    /// Reconexão: token do dispositivo, guardado no cofre do sistema.
    Token(SecretString),
}

/// Dados do dispositivo enviados no `hello`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    pub name: String,
    pub os: String,
    pub app_version: String,
    pub locale: String,
}

/// Sistema do build. O protocolo só conhece mac e Windows; em Linux (só
/// desenvolvimento e testes) devolve "macos".
pub fn current_os() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else {
        "macos"
    }
}

/// Mensagem do servidor com versão, id e tipo já validados.
#[derive(Debug, Clone, PartialEq)]
pub enum Inbound {
    Welcome(Welcome),
    Request(IncomingRequest),
    Cancel {
        target_id: String,
    },
    Ping {
        id: String,
    },
    Revoked,
    Error(ServerError),
    /// Tipo desconhecido: ignorado por compatibilidade com versões menores.
    Ignored,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Welcome {
    pub device_id: String,
    pub session_id: String,
    /// Só vem no primeiro pareamento, uma única vez.
    pub token: Option<SecretString>,
    pub heartbeat_interval_s: u64,
    pub limits: Limits,
}

#[derive(Debug, Clone, PartialEq)]
pub struct IncomingRequest {
    pub id: String,
    /// Nome cru da ferramenta; desconhecida vira `unsupported_tool` no despachante.
    pub tool_name: String,
    pub params: Value,
    pub timeout_ms: u64,
    pub requester: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerError {
    pub code: String,
    pub message: String,
    pub fatal: bool,
    pub retry_after_s: Option<u64>,
}

/// Por que um quadro recebido foi recusado.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ParseError {
    #[error("quadro maior que o limite")]
    TooLarge,
    #[error("JSON inválido")]
    BadJson,
    #[error("envelope inválido")]
    BadEnvelope,
    #[error("versão do protocolo não suportada")]
    UnsupportedVersion,
    #[error("id inválido")]
    BadId,
    #[error("payload inválido: {0}")]
    BadPayload(&'static str),
}

#[derive(Deserialize)]
struct Envelope {
    v: u64,
    id: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    payload: Value,
}

/// `id` válido: 8 a 64 caracteres de `A-Za-z0-9_-`.
pub fn valid_id(id: &str) -> bool {
    (8..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn str_field(payload: &Value, key: &str) -> Option<String> {
    payload.get(key)?.as_str().map(str::to_owned)
}

fn u64_field(payload: &Value, key: &str) -> Option<u64> {
    payload.get(key)?.as_u64()
}

fn truncate_chars(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// Lê um quadro de texto vindo do servidor.
pub fn parse_inbound(text: &str) -> Result<Inbound, ParseError> {
    if text.len() > MAX_FRAME_BYTES {
        return Err(ParseError::TooLarge);
    }
    let value: Value = serde_json::from_str(text).map_err(|_| ParseError::BadJson)?;
    let env: Envelope = serde_json::from_value(value).map_err(|_| ParseError::BadEnvelope)?;
    if env.v != PROTOCOL_VERSION {
        return Err(ParseError::UnsupportedVersion);
    }
    if !valid_id(&env.id) {
        return Err(ParseError::BadId);
    }
    let p = &env.payload;
    match env.kind.as_str() {
        "welcome" => parse_welcome(p).map(Inbound::Welcome),
        "request" => parse_request(&env.id, p).map(Inbound::Request),
        "cancel" => {
            let target_id =
                str_field(p, "target_id").ok_or(ParseError::BadPayload("cancel sem target_id"))?;
            if !valid_id(&target_id) {
                return Err(ParseError::BadId);
            }
            Ok(Inbound::Cancel { target_id })
        }
        "ping" => Ok(Inbound::Ping { id: env.id }),
        "revoked" => Ok(Inbound::Revoked),
        "error" => {
            let code = str_field(p, "code").ok_or(ParseError::BadPayload("error sem code"))?;
            if !crate::sanitize::valid_short_name(&code) {
                return Err(ParseError::BadPayload("código de erro fora do formato"));
            }
            Ok(Inbound::Error(ServerError {
                code,
                message: crate::sanitize::sanitize_label(
                    &str_field(p, "message").unwrap_or_default(),
                    MAX_MESSAGE_TEXT,
                ),
                fatal: p.get("fatal").and_then(Value::as_bool).unwrap_or(true),
                retry_after_s: u64_field(p, "retry_after_s"),
            }))
        }
        _ => Ok(Inbound::Ignored),
    }
}

fn parse_welcome(p: &Value) -> Result<Welcome, ParseError> {
    let device_id =
        str_field(p, "device_id").ok_or(ParseError::BadPayload("welcome sem device_id"))?;
    let session_id =
        str_field(p, "session_id").ok_or(ParseError::BadPayload("welcome sem session_id"))?;
    if !valid_id(&device_id) || !valid_id(&session_id) {
        return Err(ParseError::BadPayload("welcome com id inválido"));
    }
    let heartbeat = u64_field(p, "heartbeat_interval_s")
        .ok_or(ParseError::BadPayload("welcome sem heartbeat_interval_s"))?;
    if !(5..=120).contains(&heartbeat) {
        return Err(ParseError::BadPayload("heartbeat fora de 5 a 120 s"));
    }
    let lim = p
        .get("limits")
        .ok_or(ParseError::BadPayload("welcome sem limits"))?;
    let get =
        |key: &'static str| u64_field(lim, key).ok_or(ParseError::BadPayload("limits incompleto"));
    let server = Limits {
        max_frame_bytes: get("max_frame_bytes")? as usize,
        max_file_bytes: get("max_file_bytes")? as usize,
        max_list_entries: get("max_list_entries")? as usize,
        max_timeout_ms: get("max_timeout_ms")?,
    };
    let token = match str_field(p, "token") {
        None => None,
        Some(t) if valid_token(&t) => Some(SecretString::new(t)),
        Some(_) => return Err(ParseError::BadPayload("token com formato inválido")),
    };
    Ok(Welcome {
        device_id,
        session_id,
        token,
        heartbeat_interval_s: heartbeat,
        limits: Limits::local().clamp_to(&server),
    })
}

/// Token do dispositivo: 43 caracteres base64url sem padding.
pub fn valid_token(token: &str) -> bool {
    token.len() == 43
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn parse_request(id: &str, p: &Value) -> Result<IncomingRequest, ParseError> {
    let tool_name = str_field(p, "tool").ok_or(ParseError::BadPayload("request sem tool"))?;
    // Nome de ferramenta tem formato fechado: fora disso é payload inválido.
    if !crate::sanitize::valid_short_name(&tool_name) {
        return Err(ParseError::BadPayload("nome de ferramenta fora do formato"));
    }
    let params = match p.get("params") {
        Some(v) if v.is_object() => v.clone(),
        _ => return Err(ParseError::BadPayload("params precisa ser objeto")),
    };
    let timeout_ms = u64_field(p, "timeout_ms")
        .unwrap_or(DEFAULT_TIMEOUT_MS)
        .clamp(MIN_TIMEOUT_MS, MAX_TIMEOUT_MS);
    let requester = p
        .get("requester")
        .and_then(|r| r.get("label"))
        .and_then(Value::as_str)
        // Rótulo vem do servidor e vai para a tela: invisível vira espaço.
        .map(|s| crate::sanitize::sanitize_label(s, MAX_LABEL_LEN));
    Ok(IncomingRequest {
        id: id.to_owned(),
        tool_name,
        params,
        timeout_ms,
        requester,
    })
}

static ID_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Gera um id de mensagem único na conexão (8 a 64 caracteres, só hexadecimal).
pub fn new_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let n = ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("m{nanos:x}{n:04x}")
}

/// Data e hora RFC 3339 em UTC a partir de segundos Unix (sem depender de crate de datas).
pub fn rfc3339_utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Algoritmo de Howard Hinnant: dias desde 1970-01-01 para data civil.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3_600,
        (rem % 3_600) / 60,
        rem % 60
    )
}

/// Agora, em RFC 3339.
pub fn now_rfc3339() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    rfc3339_utc(secs)
}

fn envelope(id: &str, kind: &str, payload: Value) -> String {
    json!({ "v": PROTOCOL_VERSION, "id": id, "type": kind, "payload": payload }).to_string()
}

/// Monta o `hello`. O segredo só entra aqui, nunca em URL nem em cabeçalho.
pub fn hello_frame(id: &str, auth: &Auth, device: &DeviceInfo, paused: bool) -> String {
    let auth_json = match auth {
        Auth::PairingCode(code) => json!({ "method": "pairing_code", "code": code.expose() }),
        Auth::Token(token) => json!({ "method": "token", "token": token.expose() }),
    };
    envelope(
        id,
        "hello",
        json!({
            "auth": auth_json,
            "device": {
                "name": truncate_chars(&device.name, 80),
                "os": device.os,
                "app_version": truncate_chars(&device.app_version, 32),
                "locale": device.locale,
            },
            "paused": paused,
        }),
    )
}

pub fn pong_frame(id: &str, paused: bool) -> String {
    envelope(id, "pong", json!({ "paused": paused }))
}

pub fn response_ok(id: &str, tool: Tool, result: Value) -> String {
    envelope(
        id,
        "response",
        json!({ "ok": true, "tool": tool.as_str(), "result": result }),
    )
}

pub fn response_err(id: &str, tool: Option<Tool>, error: &ToolError) -> String {
    let mut payload = Map::new();
    payload.insert("ok".into(), Value::Bool(false));
    if let Some(tool) = tool {
        payload.insert("tool".into(), Value::String(tool.as_str().into()));
    }
    payload.insert(
        "error".into(),
        json!({
            "code": error.code.as_str(),
            "message": truncate_chars(&error.message, MAX_MESSAGE_TEXT),
        }),
    );
    envelope(id, "response", Value::Object(payload))
}

pub fn event_pause_changed(paused: bool) -> String {
    envelope(
        &new_id(),
        "event",
        json!({ "name": "pause_changed", "paused": paused }),
    )
}

/// Só contagens, nunca os caminhos.
pub fn event_permissions_changed(folders_count: usize, apps_count: usize) -> String {
    envelope(
        &new_id(),
        "event",
        json!({ "name": "permissions_changed", "folders_count": folders_count, "apps_count": apps_count }),
    )
}

/// Linha de log de uma ação, para o dashboard. Nunca leva conteúdo de arquivo.
pub fn event_action_log(
    request_id: &str,
    tool: Option<Tool>,
    requester: Option<&str>,
    target: Option<&str>,
    error: Option<ErrorCode>,
) -> Option<String> {
    // `tool` é obrigatório no schema: ferramenta desconhecida não gera evento.
    let tool = tool?;
    let mut payload = Map::new();
    payload.insert("name".into(), Value::String("action_log".into()));
    payload.insert("at".into(), Value::String(now_rfc3339()));
    payload.insert("request_id".into(), Value::String(request_id.to_owned()));
    payload.insert("tool".into(), Value::String(tool.as_str().into()));
    if let Some(label) = requester {
        payload.insert(
            "requester".into(),
            Value::String(crate::sanitize::sanitize_label(label, MAX_LABEL_LEN)),
        );
    }
    if let Some(target) = target {
        payload.insert(
            "target".into(),
            Value::String(crate::sanitize::sanitize_label(target, 512)),
        );
    }
    payload.insert(
        "outcome".into(),
        Value::String(if error.is_some() { "error" } else { "ok" }.into()),
    );
    if let Some(code) = error {
        payload.insert("error_code".into(), Value::String(code.as_str().into()));
    }
    Some(envelope(&new_id(), "event", Value::Object(payload)))
}

impl fmt::Display for Tool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQ"; // 43 caracteres

    fn frame(kind: &str, id: &str, payload: Value) -> String {
        json!({ "v": 1, "id": id, "type": kind, "payload": payload }).to_string()
    }

    #[test]
    fn token_fixture_has_43_chars() {
        assert_eq!(TOKEN.len(), 43);
        assert!(valid_token(TOKEN));
    }

    #[test]
    fn valid_id_rules() {
        assert!(valid_id("abcdefgh"));
        assert!(valid_id("A_b-1234"));
        assert!(!valid_id("curto"));
        assert!(!valid_id("com espaco aqui"));
        assert!(!valid_id(&"a".repeat(65)));
    }

    #[test]
    fn tool_roundtrip() {
        for tool in [
            Tool::AppList,
            Tool::AppOpen,
            Tool::AppClose,
            Tool::FileRead,
            Tool::FileWrite,
            Tool::FileList,
            Tool::BrowserTabs,
            Tool::BrowserRead,
            Tool::BrowserClick,
            Tool::BrowserType,
            Tool::BrowserScroll,
            Tool::BrowserNavigate,
            Tool::BrowserOpen,
            Tool::BrowserScreenshot,
            Tool::BrowserClose,
            Tool::FileMove,
            Tool::FileMkdir,
            Tool::FileDelete,
            Tool::Terminal,
            Tool::WebFetch,
        ] {
            assert_eq!(Tool::parse(tool.as_str()), Some(tool));
            assert_eq!(tool.is_browser(), tool.as_str().starts_with("browser_"));
        }
        assert_eq!(Tool::parse("local_run"), None);
    }

    #[test]
    fn parses_request_with_defaults() {
        let text = frame(
            "request",
            "req-0001",
            json!({ "tool": "file_read", "params": { "path": "/tmp/a" } }),
        );
        match parse_inbound(&text).unwrap() {
            Inbound::Request(r) => {
                assert_eq!(r.id, "req-0001");
                assert_eq!(r.tool_name, "file_read");
                assert_eq!(r.timeout_ms, DEFAULT_TIMEOUT_MS);
                assert_eq!(r.requester, None);
            }
            other => panic!("esperava Request, veio {other:?}"),
        }
    }

    #[test]
    fn request_timeout_is_clamped_and_label_truncated() {
        let long_label = "x".repeat(200);
        let text = frame(
            "request",
            "req-0002",
            json!({
                "tool": "app_list", "params": {}, "timeout_ms": 999_999_999u64,
                "requester": { "label": long_label }
            }),
        );
        match parse_inbound(&text).unwrap() {
            Inbound::Request(r) => {
                assert_eq!(r.timeout_ms, MAX_TIMEOUT_MS);
                assert_eq!(r.requester.unwrap().chars().count(), MAX_LABEL_LEN);
            }
            other => panic!("esperava Request, veio {other:?}"),
        }
    }

    #[test]
    fn request_needs_object_params() {
        let text = frame(
            "request",
            "req-0003",
            json!({ "tool": "app_list", "params": [] }),
        );
        assert!(matches!(
            parse_inbound(&text),
            Err(ParseError::BadPayload(_))
        ));
    }

    #[test]
    fn rejects_wrong_version_bad_id_and_junk() {
        let v2 = json!({ "v": 2, "id": "abcdefgh", "type": "ping", "payload": {} }).to_string();
        assert_eq!(parse_inbound(&v2), Err(ParseError::UnsupportedVersion));
        let bad_id = frame("ping", "x", json!({}));
        assert_eq!(parse_inbound(&bad_id), Err(ParseError::BadId));
        assert_eq!(parse_inbound("não é json"), Err(ParseError::BadJson));
        assert_eq!(parse_inbound("[1,2]"), Err(ParseError::BadEnvelope));
    }

    #[test]
    fn rejects_oversized_frame() {
        let huge = "a".repeat(MAX_FRAME_BYTES + 1);
        assert_eq!(parse_inbound(&huge), Err(ParseError::TooLarge));
    }

    #[test]
    fn unknown_type_is_ignored() {
        let text = frame("novidade", "abcdefgh", json!({}));
        assert_eq!(parse_inbound(&text), Ok(Inbound::Ignored));
    }

    #[test]
    fn parses_ping_cancel_revoked_and_error() {
        assert_eq!(
            parse_inbound(&frame("ping", "ping-0001", json!({}))),
            Ok(Inbound::Ping {
                id: "ping-0001".into()
            })
        );
        assert_eq!(
            parse_inbound(&frame(
                "cancel",
                "cncl-0001",
                json!({ "target_id": "req-0001" })
            )),
            Ok(Inbound::Cancel {
                target_id: "req-0001".into()
            })
        );
        assert_eq!(
            parse_inbound(&frame("revoked", "revk-0001", json!({}))),
            Ok(Inbound::Revoked)
        );
        let err = parse_inbound(&frame(
            "error",
            "errr-0001",
            json!({ "code": "rate_limited", "message": "calma", "fatal": true, "retry_after_s": 30 }),
        ))
        .unwrap();
        assert_eq!(
            err,
            Inbound::Error(ServerError {
                code: "rate_limited".into(),
                message: "calma".into(),
                fatal: true,
                retry_after_s: Some(30),
            })
        );
    }

    fn welcome_payload(token: Option<&str>, max_file: u64) -> Value {
        let mut p = json!({
            "device_id": "device-0001", "session_id": "session-0001",
            "heartbeat_interval_s": 20,
            "limits": { "max_frame_bytes": 2097152, "max_file_bytes": max_file,
                        "max_list_entries": 500, "max_timeout_ms": 120000 }
        });
        if let Some(t) = token {
            p["token"] = json!(t);
        }
        p
    }

    #[test]
    fn welcome_clamps_limits_to_local_ceiling() {
        // O servidor anuncia 10 MiB: o app continua em 1 MiB.
        let text = frame(
            "welcome",
            "welc-0001",
            welcome_payload(Some(TOKEN), 10 * 1024 * 1024),
        );
        match parse_inbound(&text).unwrap() {
            Inbound::Welcome(w) => {
                assert_eq!(w.limits.max_file_bytes, MAX_FILE_BYTES);
                assert_eq!(w.heartbeat_interval_s, 20);
                assert_eq!(w.token.unwrap().expose(), TOKEN);
            }
            other => panic!("esperava Welcome, veio {other:?}"),
        }
    }

    #[test]
    fn welcome_takes_smaller_server_limit() {
        let text = frame("welcome", "welc-0002", welcome_payload(None, 1000));
        match parse_inbound(&text).unwrap() {
            Inbound::Welcome(w) => {
                assert_eq!(w.limits.max_file_bytes, 1000);
                assert!(w.token.is_none());
            }
            other => panic!("esperava Welcome, veio {other:?}"),
        }
    }

    #[test]
    fn welcome_rejects_bad_token_and_heartbeat() {
        let bad_token = frame("welcome", "welc-0003", welcome_payload(Some("curto"), 1000));
        assert!(matches!(
            parse_inbound(&bad_token),
            Err(ParseError::BadPayload(_))
        ));
        let mut p = welcome_payload(None, 1000);
        p["heartbeat_interval_s"] = json!(1);
        assert!(matches!(
            parse_inbound(&frame("welcome", "welc-0004", p)),
            Err(ParseError::BadPayload(_))
        ));
    }

    fn device() -> DeviceInfo {
        DeviceInfo {
            name: "Mac do Fernando".into(),
            os: "macos".into(),
            app_version: "0.1.0".into(),
            locale: "pt-BR".into(),
        }
    }

    #[test]
    fn hello_with_pairing_code_matches_schema_shape() {
        let auth = Auth::PairingCode(SecretString::new("ABCD-2345"));
        let v: Value =
            serde_json::from_str(&hello_frame("hell-0001", &auth, &device(), false)).unwrap();
        assert_eq!(v["v"], 1);
        assert_eq!(v["type"], "hello");
        assert_eq!(v["payload"]["auth"]["method"], "pairing_code");
        assert_eq!(v["payload"]["auth"]["code"], "ABCD-2345");
        assert_eq!(v["payload"]["device"]["os"], "macos");
        assert_eq!(v["payload"]["paused"], false);
    }

    #[test]
    fn hello_with_token_uses_token_method() {
        let auth = Auth::Token(SecretString::new(TOKEN));
        let v: Value =
            serde_json::from_str(&hello_frame("hell-0002", &auth, &device(), true)).unwrap();
        assert_eq!(v["payload"]["auth"]["method"], "token");
        assert_eq!(v["payload"]["auth"]["token"], TOKEN);
        assert_eq!(v["payload"]["paused"], true);
    }

    #[test]
    fn response_frames_have_expected_shape() {
        let ok: Value = serde_json::from_str(&response_ok(
            "req-0001",
            Tool::AppList,
            json!({ "installed": [], "running": [] }),
        ))
        .unwrap();
        assert_eq!(ok["id"], "req-0001");
        assert_eq!(ok["payload"]["ok"], true);
        assert_eq!(ok["payload"]["tool"], "app_list");

        let err = ToolError::new(ErrorCode::Paused, "pausado");
        let bad: Value =
            serde_json::from_str(&response_err("req-0002", Some(Tool::FileRead), &err)).unwrap();
        assert_eq!(bad["payload"]["ok"], false);
        assert_eq!(bad["payload"]["error"]["code"], "paused");
        assert_eq!(bad["payload"]["tool"], "file_read");

        let no_tool: Value = serde_json::from_str(&response_err("req-0003", None, &err)).unwrap();
        assert!(no_tool["payload"].get("tool").is_none());
    }

    #[test]
    fn action_log_has_no_content_and_needs_known_tool() {
        let line = event_action_log(
            "req-0001",
            Some(Tool::FileWrite),
            Some("Cortex"),
            Some("/a/b.txt"),
            None,
        )
        .unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["payload"]["name"], "action_log");
        assert_eq!(v["payload"]["outcome"], "ok");
        assert!(v["payload"].get("error_code").is_none());
        let line = event_action_log(
            "req-0002",
            Some(Tool::FileRead),
            None,
            None,
            Some(ErrorCode::Paused),
        )
        .unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["payload"]["outcome"], "error");
        assert_eq!(v["payload"]["error_code"], "paused");
        assert!(event_action_log("req-0003", None, None, None, None).is_none());
    }

    #[test]
    fn new_ids_are_valid_and_unique() {
        let a = new_id();
        let b = new_id();
        assert!(valid_id(&a));
        assert_ne!(a, b);
    }

    #[test]
    fn rfc3339_known_values() {
        assert_eq!(rfc3339_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339_utc(951_868_799), "2000-02-29T23:59:59Z");
        assert_eq!(rfc3339_utc(1_796_821_200), "2026-12-09T13:00:00Z");
    }

    #[test]
    fn limits_clamp_never_exceeds_local() {
        let server = Limits {
            max_frame_bytes: usize::MAX,
            max_file_bytes: usize::MAX,
            max_list_entries: usize::MAX,
            max_timeout_ms: u64::MAX,
        };
        assert_eq!(Limits::local().clamp_to(&server), Limits::local());
    }
}
