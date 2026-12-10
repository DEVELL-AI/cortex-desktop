//! Configuração local do app (idioma, servidor, pausa, pastas liberadas).
//!
//! O token NUNCA entra aqui: ele vive só no cofre do sistema (ver `vault`).
//! Esta struct nem tem campo para segredo, de propósito.
//!
//! Regra de servidor (revisão de segurança A-1):
//! - só `wss://` e só host público POR NOME. IP literal é recusado sempre, e
//!   faixa privada, loopback, link-local e `169.254.169.254` (metadados de
//!   nuvem) idem. A conexão já é de saída, mas apontar o token para o host de
//!   outra pessoa continua sendo exfiltração.
//! - o token fica preso ao host: `AppConfig` guarda `server_host`, e o app só
//!   envia token (ou código) quando o host da URL é o mesmo do último pareamento
//!   (`tokens_allowed_for`). Host novo exige código novo, digitado pelo usuário.
//! - `ws://` só existe em build de depuração e só para loopback EXATO, com
//!   porta explícita, comparado por `Url::parse` (o prefixo de texto antigo
//!   aceitava `ws://127.0.0.1.evil.com`).

use std::fs;
use std::io::Write;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use url::{Host, Url};

/// Idiomas da interface. Só pt-BR e inglês.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Language {
    #[default]
    #[serde(rename = "pt-BR")]
    PtBr,
    #[serde(rename = "en")]
    En,
}

impl Language {
    /// Escolhe o idioma pelo locale do sistema: "pt*" vira pt-BR, o resto inglês.
    pub fn from_locale(locale: &str) -> Self {
        if locale.trim().to_lowercase().starts_with("pt") {
            Language::PtBr
        } else {
            Language::En
        }
    }
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("a URL do servidor precisa usar wss://")]
    InsecureServerUrl,
    #[error("endereço de rede local, loopback ou IP literal é recusado")]
    PrivateOrLocalServer,
    #[error("endereço de servidor inválido")]
    InvalidServerUrl,
    #[error("erro ao ler ou gravar a configuração: {0}")]
    Io(#[from] std::io::Error),
    #[error("configuração corrompida: {0}")]
    Parse(#[from] serde_json::Error),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub language: Language,
    /// Endereço do servidor Cortex (`wss://...`).
    pub server_url: String,
    /// Host do último pareamento bem-sucedido. O token só é enviado para ele.
    #[serde(default)]
    pub server_host: String,
    /// Estado de pausa persistido entre reinícios.
    pub paused: bool,
    /// Pastas liberadas pelo usuário.
    pub folders: Vec<PathBuf>,
    /// Apps liberados pelo usuário (nomes normalizados).
    #[serde(default)]
    pub apps: Vec<String>,
    /// Modo "liberar todos os apps" (menos a lista de bloqueio fixa).
    #[serde(default)]
    pub allow_all_apps: bool,
    /// Ponte local com a extensão do navegador (127.0.0.1). Ligada por padrão.
    #[serde(default = "default_bridge_enabled")]
    pub browser_bridge_enabled: bool,
    /// Porta da ponte da extensão (só 127.0.0.1).
    #[serde(default = "default_bridge_port")]
    pub browser_bridge_port: u16,
    /// Ferramenta de terminal (controle total). DESLIGADA por padrão.
    #[serde(default)]
    pub terminal_enabled: bool,
    /// Modalidade do terminal: `"ask"` (avisa antes de cada comando) ou `"run"`.
    #[serde(default = "default_terminal_mode")]
    pub terminal_mode: String,
    /// Timeout padrão de um comando, em segundos.
    #[serde(default = "default_terminal_timeout")]
    pub terminal_default_timeout_secs: u64,
    /// Teto do timeout que o assistente pode pedir, em segundos.
    #[serde(default = "default_terminal_max_timeout")]
    pub terminal_max_timeout_secs: u64,
}

fn default_terminal_mode() -> String {
    "ask".to_string()
}

fn default_terminal_timeout() -> u64 {
    crate::terminal::DEFAULT_TIMEOUT_SECS
}

fn default_terminal_max_timeout() -> u64 {
    crate::terminal::DEFAULT_MAX_TIMEOUT_SECS
}

/// Porta padrão da ponte da extensão do navegador.
pub const DEFAULT_BRIDGE_PORT: u16 = 47891;

fn default_bridge_enabled() -> bool {
    true
}

fn default_bridge_port() -> u16 {
    DEFAULT_BRIDGE_PORT
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            language: Language::default(),
            server_url: String::new(),
            server_host: String::new(),
            paused: false,
            folders: Vec::new(),
            apps: Vec::new(),
            allow_all_apps: false,
            browser_bridge_enabled: true,
            browser_bridge_port: DEFAULT_BRIDGE_PORT,
            terminal_enabled: false,
            terminal_mode: default_terminal_mode(),
            terminal_default_timeout_secs: default_terminal_timeout(),
            terminal_max_timeout_secs: default_terminal_max_timeout(),
        }
    }
}

impl AppConfig {
    /// Valores do terminal dentro dos limites (arquivo editado à mão, por exemplo).
    pub fn sanitize_terminal(&mut self) {
        use crate::terminal::{MAX_TIMEOUT_SECS_LIMIT, MIN_TIMEOUT_SECS};
        if self.terminal_mode != "run" {
            self.terminal_mode = "ask".to_string();
        }
        self.terminal_max_timeout_secs = self
            .terminal_max_timeout_secs
            .clamp(10, MAX_TIMEOUT_SECS_LIMIT);
        self.terminal_default_timeout_secs = self
            .terminal_default_timeout_secs
            .clamp(MIN_TIMEOUT_SECS, self.terminal_max_timeout_secs);
    }
}

/// Host canônico de uma URL de servidor (minúsculo, sem porta).
pub fn server_host(url: &Url) -> Option<String> {
    match url.host()? {
        Host::Domain(d) => Some(d.to_lowercase()),
        Host::Ipv4(ip) => Some(ip.to_string()),
        Host::Ipv6(ip) => Some(ip.to_string()),
    }
}

/// Host canônico a partir de uma URL em texto (atalho para `server_host`).
pub fn server_host_of(url: &str) -> Option<String> {
    Url::parse(url.trim())
        .ok()
        .and_then(|parsed| server_host(&parsed))
}

/// Diz se um IP é de rede privada, loopback, link-local ou de uso especial.
fn is_private_or_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.is_documentation()
                || v4.is_unspecified()
                || o[0] == 0
                || (o[0] == 100 && (64..=127).contains(&o[1]))
                || (o[0] == 198 && (18..=19).contains(&o[1]))
                || o[0] >= 240
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
                || v6.is_multicast()
                // IPv4 mapeado em IPv6 segue a regra do IPv4.
                || v6
                    .to_ipv4_mapped()
                    .map(|v4| is_private_or_local(IpAddr::V4(v4)))
                    .unwrap_or(false)
        }
    }
}

/// Aceita só `wss://` para host público por nome. `ws://` apenas em build de
/// depuração e apenas para loopback com porta explícita.
pub fn validate_server_url(url: &str) -> Result<(), ConfigError> {
    let parsed = Url::parse(url.trim()).map_err(|_| ConfigError::InvalidServerUrl)?;
    let host = match parsed.host() {
        Some(host) => host,
        None => return Err(ConfigError::InvalidServerUrl),
    };
    // Usuário ou senha na URL: o segredo iria parar em log de proxy.
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(ConfigError::InvalidServerUrl);
    }
    match parsed.scheme() {
        "wss" => match host {
            Host::Domain(_) => Ok(()),
            // IP literal é recusado sempre: o certificado e a política do
            // produto falam de nome DNS, e IP é o caminho curto para uma faixa
            // interna que os testes de faixa não pegam por DNS rebinding.
            Host::Ipv4(ip) => Err(ip_guard(IpAddr::V4(ip))),
            Host::Ipv6(ip) => Err(ip_guard(IpAddr::V6(ip))),
        },
        "ws" if cfg!(debug_assertions) => {
            let is_loopback = match host {
                Host::Ipv4(ip) => IpAddr::V4(ip).is_loopback(),
                Host::Ipv6(ip) => IpAddr::V6(ip).is_loopback(),
                Host::Domain(_) => false,
            };
            if is_loopback && parsed.port().is_some() {
                Ok(())
            } else {
                Err(ConfigError::InsecureServerUrl)
            }
        }
        _ => Err(ConfigError::InsecureServerUrl),
    }
}

fn ip_guard(ip: IpAddr) -> ConfigError {
    if is_private_or_local(ip) {
        ConfigError::PrivateOrLocalServer
    } else {
        ConfigError::InvalidServerUrl
    }
}

impl AppConfig {
    /// Lê a configuração; arquivo ausente devolve o padrão.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        match fs::read_to_string(path) {
            Ok(text) => {
                let mut cfg: Self = serde_json::from_str(&text)?;
                cfg.sanitize_terminal();
                Ok(cfg)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    /// Grava de forma atômica (arquivo temporário + rename).
    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        let json = serde_json::to_vec_pretty(self)?;
        {
            let mut file = fs::File::create(&tmp)?;
            file.write_all(&json)?;
            file.sync_all()?;
        }
        fs::rename(&tmp, path)?;
        Ok(())
    }

    /// Fixa o host do pareamento: o token só vale para ele.
    pub fn bind_server_host(&mut self) {
        self.server_host = Url::parse(&self.server_url)
            .ok()
            .and_then(|url| server_host(&url))
            .unwrap_or_default();
    }

    /// Diz se o token pode ser enviado para o endereço atual.
    ///
    /// Falso quando não há host gravado (nunca pareado) ou quando o endereço
    /// aponta para outro host: aí o app pede código novo em vez de mandar o
    /// token para um servidor desconhecido.
    pub fn tokens_allowed_for(&self, url: &str) -> bool {
        if self.server_host.is_empty() {
            return false;
        }
        match Url::parse(url.trim()) {
            Ok(parsed) => server_host(&parsed)
                .map(|host| host == self.server_host)
                .unwrap_or(false),
            Err(_) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn missing_file_gives_default() {
        let dir = TempDir::new().unwrap();
        let cfg = AppConfig::load(&dir.path().join("nada.json")).unwrap();
        assert_eq!(cfg, AppConfig::default());
    }

    #[test]
    fn save_and_load_roundtrip() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("sub").join("config.json");
        let cfg = AppConfig {
            language: Language::En,
            server_url: "wss://cortex.exemplo.com/desktop".into(),
            server_host: "cortex.exemplo.com".into(),
            paused: true,
            folders: vec![PathBuf::from("/tmp/x")],
            apps: vec!["safari".into()],
            allow_all_apps: true,
            browser_bridge_enabled: false,
            browser_bridge_port: 50000,
            terminal_enabled: true,
            terminal_mode: "run".into(),
            terminal_default_timeout_secs: 30,
            terminal_max_timeout_secs: 600,
        };
        cfg.save(&path).unwrap();
        assert_eq!(AppConfig::load(&path).unwrap(), cfg);
    }

    #[test]
    fn terminal_is_off_by_default_and_old_files_still_load() {
        let cfg = AppConfig::default();
        assert!(!cfg.terminal_enabled);
        assert_eq!(cfg.terminal_mode, "ask");
        assert_eq!(cfg.terminal_default_timeout_secs, 120);
        let old: AppConfig = serde_json::from_str(r#"{"language":"pt-BR","folders":[]}"#).unwrap();
        assert!(!old.terminal_enabled);
        assert_eq!(old.terminal_mode, "ask");
    }

    #[test]
    fn sanitize_terminal_clamps_values() {
        let mut cfg = AppConfig {
            terminal_mode: "qualquer".into(),
            terminal_max_timeout_secs: 999_999,
            terminal_default_timeout_secs: 0,
            ..AppConfig::default()
        };
        cfg.sanitize_terminal();
        assert_eq!(cfg.terminal_mode, "ask");
        assert_eq!(cfg.terminal_max_timeout_secs, 7200);
        assert_eq!(cfg.terminal_default_timeout_secs, 1);
        cfg.terminal_mode = "run".into();
        cfg.sanitize_terminal();
        assert_eq!(cfg.terminal_mode, "run");
    }

    #[test]
    fn corrupt_file_is_an_error() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        fs::write(&path, "{ não é json").unwrap();
        assert!(matches!(AppConfig::load(&path), Err(ConfigError::Parse(_))));
    }

    #[test]
    fn unknown_or_missing_fields_use_defaults() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        fs::write(&path, r#"{"paused": true}"#).unwrap();
        let cfg = AppConfig::load(&path).unwrap();
        assert!(cfg.paused);
        assert_eq!(cfg.language, Language::PtBr);
        assert!(cfg.apps.is_empty());
        assert!(cfg.server_host.is_empty());
        // A ponte da extensão vem ligada, na porta padrão, em configuração antiga.
        assert!(cfg.browser_bridge_enabled);
        assert_eq!(cfg.browser_bridge_port, DEFAULT_BRIDGE_PORT);
    }

    #[test]
    fn saved_file_has_no_secret_fields() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        AppConfig::default().save(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap().to_lowercase();
        assert!(!text.contains("token"));
        assert!(!text.contains("secret"));
    }

    #[test]
    fn language_follows_locale_and_never_vietnamese() {
        assert_eq!(Language::from_locale("pt-BR"), Language::PtBr);
        assert_eq!(Language::from_locale("pt_PT"), Language::PtBr);
        assert_eq!(Language::from_locale("en-US"), Language::En);
        assert_eq!(Language::from_locale("vi-VN"), Language::En);
    }

    #[test]
    fn server_url_must_be_wss() {
        assert!(validate_server_url("wss://cortex.exemplo.com").is_ok());
        assert!(validate_server_url("ws://cortex.exemplo.com").is_err());
        assert!(validate_server_url("https://cortex.exemplo.com").is_err());
        assert!(validate_server_url("wss://").is_err());
        assert!(validate_server_url("").is_err());
        assert!(validate_server_url("wss://user:senha@cortex.exemplo.com").is_err());
    }

    // -----------------------------------------------------------------
    // Regressão A-1: a URL só passa com host público por nome.
    // -----------------------------------------------------------------

    #[test]
    fn regression_a1_no_private_loopback_or_link_local_host() {
        for url in [
            "wss://127.0.0.1/desktop",
            "wss://10.0.0.5/desktop",
            "wss://192.168.1.10/desktop",
            "wss://169.254.169.254/latest/meta-data",
            "wss://[::1]/desktop",
            "wss://[fd00::1]/desktop",
            "wss://172.16.4.2/desktop",
            "wss://100.64.0.1/desktop",
        ] {
            assert!(
                validate_server_url(url).is_err(),
                "{url} devia ser recusado e passou"
            );
        }
    }

    #[test]
    fn regression_a1_ip_literal_is_refused_even_when_public() {
        assert!(validate_server_url("wss://93.184.216.34/desktop").is_err());
        assert!(validate_server_url("wss://[2606:4700::1111]/desktop").is_err());
    }

    #[test]
    fn regression_a1_debug_ws_loopback_is_compared_as_a_real_url() {
        // O prefixo antigo aceitava `ws://127.0.0.1.evil.com`: aqui o host real
        // é o domínio, não o loopback, então continua recusado.
        assert!(validate_server_url("ws://127.0.0.1.evil.com/desktop").is_err());
        assert!(validate_server_url("ws://127.0.0.1@evil.com/desktop").is_err());
        assert!(
            validate_server_url("ws://127.0.0.1/desktop").is_err(),
            "sem porta explícita"
        );
        if cfg!(debug_assertions) {
            assert!(validate_server_url("ws://127.0.0.1:8787/desktop").is_ok());
        } else {
            assert!(validate_server_url("ws://127.0.0.1:8787/desktop").is_err());
        }
    }

    #[test]
    fn regression_a1_token_is_bound_to_the_paired_host() {
        let mut cfg = AppConfig {
            server_url: "wss://cortex.exemplo.com/desktop".into(),
            ..AppConfig::default()
        };
        // Sem pareamento, nenhum host recebe o token.
        assert!(!cfg.tokens_allowed_for("wss://cortex.exemplo.com/desktop"));
        cfg.bind_server_host();
        assert_eq!(cfg.server_host, "cortex.exemplo.com");
        assert!(cfg.tokens_allowed_for("wss://cortex.exemplo.com/desktop"));
        assert!(cfg.tokens_allowed_for("wss://CORTEX.exemplo.com/outro-caminho"));
        // Host diferente, subdomínio diferente e golpe de sufixo: sem token.
        assert!(!cfg.tokens_allowed_for("wss://evil.com/desktop"));
        assert!(!cfg.tokens_allowed_for("wss://cortex.exemplo.com.evil.com/desktop"));
        assert!(!cfg.tokens_allowed_for("wss://outro.exemplo.com/desktop"));
    }

    #[test]
    fn private_ip_classification_covers_the_dangerous_ranges() {
        for ip in [
            "10.1.2.3",
            "192.168.0.1",
            "169.254.169.254",
            "127.0.0.1",
            "0.0.0.0",
            "100.64.0.1",
            "224.0.0.1",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:10.0.0.1",
        ] {
            let parsed: IpAddr = ip.parse().unwrap();
            assert!(is_private_or_local(parsed), "{ip} devia ser local");
        }
        for ip in ["93.184.216.34", "2606:4700::1111"] {
            let parsed: IpAddr = ip.parse().unwrap();
            assert!(!is_private_or_local(parsed), "{ip} é público");
        }
    }
}
