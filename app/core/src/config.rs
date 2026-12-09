//! Configuração local do app (idioma, servidor, pausa, pastas e apps liberados).
//!
//! O token NUNCA entra aqui: ele vive só no cofre do sistema (ver `vault`).
//! Esta struct nem tem campo para segredo, de propósito.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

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
    #[error("erro ao ler ou gravar a configuração: {0}")]
    Io(#[from] std::io::Error),
    #[error("configuração corrompida: {0}")]
    Parse(#[from] serde_json::Error),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub language: Language,
    /// Endereço do servidor Cortex (wss://...). Vazio até o pareamento.
    pub server_url: String,
    /// Estado de pausa persistido entre reinícios.
    pub paused: bool,
    /// Pastas liberadas pelo usuário.
    pub folders: Vec<PathBuf>,
    /// Apps liberados pelo usuário (nomes normalizados, guardados em minúsculas).
    pub apps: Vec<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            language: Language::default(),
            server_url: String::new(),
            paused: false,
            folders: Vec::new(),
            apps: Vec::new(),
        }
    }
}

/// Aceita só `wss://`. `ws://` apenas em build de depuração e só para o próprio computador.
///
/// O endereço é comparado pelo HOST inteiro, nunca por prefixo: `ws://127.0.0.1.exemplo.com`
/// é um domínio de terceiro e continua recusado.
pub fn validate_server_url(url: &str) -> Result<(), ConfigError> {
    if url.starts_with("wss://") && url.len() > "wss://".len() {
        return Ok(());
    }
    if cfg!(debug_assertions) {
        if let Some(resto) = url.strip_prefix("ws://") {
            let host = resto
                .split(['/', '?', '#'])
                .next()
                .unwrap_or("")
                .rsplit_once(':')
                .map(|(h, _porta)| h)
                .unwrap_or_else(|| resto.split(['/', '?', '#']).next().unwrap_or(""));
            if host == "127.0.0.1" || host == "[::1]" {
                return Ok(());
            }
        }
    }
    Err(ConfigError::InsecureServerUrl)
}

impl AppConfig {
    /// Lê a configuração; arquivo ausente devolve o padrão.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        match fs::read_to_string(path) {
            Ok(text) => Ok(serde_json::from_str(&text)?),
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
            paused: true,
            folders: vec![PathBuf::from("/tmp/x")],
            apps: vec!["safari".into(), "notas".into()],
        };
        cfg.save(&path).unwrap();
        assert_eq!(AppConfig::load(&path).unwrap(), cfg);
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
    fn loopback_prefix_is_not_loopback() {
        // Em build de depuração o próprio computador é aceito, mas só o host inteiro.
        assert!(validate_server_url("ws://127.0.0.1:8765/desktop").is_ok());
        assert!(validate_server_url("ws://127.0.0.1.exemplo.com/desktop").is_err());
        assert!(validate_server_url("ws://[::1]:8765/desktop").is_ok());
    }

    #[test]
    fn server_url_must_be_wss() {
        assert!(validate_server_url("wss://cortex.exemplo.com").is_ok());
        assert!(validate_server_url("ws://cortex.exemplo.com").is_err());
        assert!(validate_server_url("https://cortex.exemplo.com").is_err());
        assert!(validate_server_url("wss://").is_err());
        assert!(validate_server_url("").is_err());
    }
}
