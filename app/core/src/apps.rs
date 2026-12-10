//! Controle de apps do computador (listar, abrir, fechar) atrás de uma trait.
//!
//! A parte específica de sistema (Mac e Windows) fica em `platform.rs`. Aqui
//! ficam a trait, a lista de apps liberados pelo usuário e um fake para testes.

use std::path::Path;
use std::sync::Mutex;

use thiserror::Error;

/// Apps listados no máximo por chamada (o schema aceita até 1000).
pub const MAX_APPS_LISTED: usize = 1000;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AppError {
    #[error("app não encontrado")]
    NotFound,
    #[error("ação sem suporte neste sistema")]
    Unsupported,
    #[error("falha no sistema: {0}")]
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningApp {
    pub name: String,
    pub pid: Option<u32>,
}

/// O que o app sabe fazer no sistema. Implementações: Mac, Windows e o fake.
pub trait AppController: Send + Sync {
    /// Nomes dos apps instalados (sem extensão `.app` ou `.exe`).
    fn list_installed(&self) -> Result<Vec<String>, AppError>;
    /// Apps em execução.
    fn list_running(&self) -> Result<Vec<RunningApp>, AppError>;
    /// Pede ao sistema para abrir o app. Quem chama confere depois se subiu.
    fn open_app(&self, name: &str) -> Result<(), AppError>;
    /// Abre uma URL `http` ou `https` no navegador padrão (já validada).
    fn open_url(&self, url: &str) -> Result<(), AppError>;
    /// Abre um arquivo ou pasta com o app padrão (caminho já autorizado).
    fn open_path(&self, path: &Path) -> Result<(), AppError>;
    /// Fecha o app. `force = false` pede o fim normal; `true` encerra à força.
    fn close_app(&self, name: &str, force: bool) -> Result<(), AppError>;
}

/// Normaliza o nome para comparar: sem espaços nas pontas, minúsculas e sem
/// `.app` ou `.exe` no fim.
pub fn normalize_app_name(name: &str) -> String {
    let lower = name.trim().to_lowercase();
    for suffix in [".app", ".exe"] {
        if let Some(stripped) = lower.strip_suffix(suffix) {
            return stripped.trim().to_owned();
        }
    }
    lower
}

/// Nome de app aceitável para chegar ao sistema: sem separador de caminho,
/// sem caractere de controle e sem começar com `-` (viraria opção de comando).
pub fn valid_app_name(name: &str) -> bool {
    let trimmed = name.trim();
    !trimmed.is_empty()
        && trimmed.chars().count() <= 256
        && !trimmed.starts_with('-')
        && !trimmed
            .chars()
            .any(|c| c.is_control() || c == '/' || c == '\\')
}

/// Apps que NUNCA são liberados pelo modo "liberar todos os apps" (nomes
/// normalizados). Dão acesso a comandos, senhas ou configurações do sistema e
/// ao próprio Cortex Desktop. O usuário ainda pode liberar um deles de
/// propósito, digitando o nome na lista individual.
pub const BLOCKED_APPS: &[&str] = &[
    "terminal",
    "tabby",
    "iterm",
    "iterm2",
    "powershell",
    "windows powershell",
    "cmd",
    "command prompt",
    "windows terminal",
    "passwords",
    "keychain access",
    "system settings",
    "system preferences",
    "activity monitor",
    "script editor",
    "shortcuts",
    "automator",
    "console",
    "task manager",
    "registry editor",
    "control panel",
    "cortex desktop",
    "cortex os",
];

/// `true` se o app está na lista de bloqueio fixa do modo "liberar todos".
pub fn is_blocked_app(name: &str) -> bool {
    let key = normalize_app_name(name);
    BLOCKED_APPS.iter().any(|b| *b == key)
}

/// Apps que o usuário liberou para abrir e fechar. Tudo fora da lista é negado,
/// a menos que o modo "liberar todos" esteja ligado (e mesmo assim os apps da
/// lista de bloqueio continuam negados).
#[derive(Debug, Clone, Default)]
pub struct AllowedApps {
    names: Vec<String>,
    allow_all: bool,
}

impl AllowedApps {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reconstrói a lista salva na configuração (descarta nomes inválidos).
    pub fn from_saved<I: IntoIterator<Item = String>>(saved: I) -> Self {
        let mut allowed = Self::new();
        for name in saved {
            let _ = allowed.add(&name);
        }
        allowed
    }

    /// Libera um app. Devolve `false` se o nome é inválido.
    pub fn add(&mut self, name: &str) -> bool {
        if !valid_app_name(name) {
            return false;
        }
        if !self.is_allowed(name) {
            self.names.push(name.trim().to_owned());
        }
        true
    }

    pub fn remove(&mut self, name: &str) -> bool {
        let key = normalize_app_name(name);
        let before = self.names.len();
        self.names.retain(|n| normalize_app_name(n) != key);
        self.names.len() != before
    }

    pub fn is_allowed(&self, name: &str) -> bool {
        let key = normalize_app_name(name);
        if key.is_empty() {
            return false;
        }
        if self.names.iter().any(|n| normalize_app_name(n) == key) {
            return true;
        }
        self.allow_all && valid_app_name(name) && !is_blocked_app(name)
    }

    /// Liga ou desliga o modo "liberar todos os apps (menos os bloqueados)".
    pub fn set_allow_all(&mut self, on: bool) {
        self.allow_all = on;
    }

    pub fn allow_all(&self) -> bool {
        self.allow_all
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }
}

/// Fake em memória para testes do despachante e do cliente.
pub struct FakeApps {
    inner: Mutex<FakeInner>,
}

struct FakeInner {
    installed: Vec<String>,
    running: Vec<RunningApp>,
    open_verifies: bool,
    graceful_works: bool,
    calls: Vec<String>,
}

impl FakeApps {
    pub fn new(installed: &[&str], running: &[&str]) -> Self {
        Self {
            inner: Mutex::new(FakeInner {
                installed: installed.iter().map(|s| s.to_string()).collect(),
                running: running
                    .iter()
                    .enumerate()
                    .map(|(i, s)| RunningApp {
                        name: s.to_string(),
                        pid: Some(100 + i as u32),
                    })
                    .collect(),
                open_verifies: true,
                graceful_works: true,
                calls: Vec::new(),
            }),
        }
    }

    /// Se `false`, abrir "dá certo" mas o app nunca aparece em execução.
    pub fn set_open_verifies(&self, value: bool) {
        self.lock().open_verifies = value;
    }

    /// Se `false`, o fim normal não fecha o app; só o forçado fecha.
    pub fn set_graceful_works(&self, value: bool) {
        self.lock().graceful_works = value;
    }

    /// Chamadas recebidas, na ordem (`open:Nome`, `close:Nome:force`...).
    pub fn calls(&self) -> Vec<String> {
        self.lock().calls.clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, FakeInner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }
}

impl AppController for FakeApps {
    fn list_installed(&self) -> Result<Vec<String>, AppError> {
        Ok(self.lock().installed.clone())
    }

    fn list_running(&self) -> Result<Vec<RunningApp>, AppError> {
        Ok(self.lock().running.clone())
    }

    fn open_app(&self, name: &str) -> Result<(), AppError> {
        let mut inner = self.lock();
        inner.calls.push(format!("open:{name}"));
        let key = normalize_app_name(name);
        if !inner.installed.iter().any(|n| normalize_app_name(n) == key) {
            return Err(AppError::NotFound);
        }
        let already = inner
            .running
            .iter()
            .any(|r| normalize_app_name(&r.name) == key);
        if inner.open_verifies && !already {
            inner.running.push(RunningApp {
                name: name.to_owned(),
                pid: Some(900),
            });
        }
        Ok(())
    }

    fn open_url(&self, url: &str) -> Result<(), AppError> {
        self.lock().calls.push(format!("url:{url}"));
        Ok(())
    }

    fn open_path(&self, path: &Path) -> Result<(), AppError> {
        self.lock().calls.push(format!("path:{}", path.display()));
        Ok(())
    }

    fn close_app(&self, name: &str, force: bool) -> Result<(), AppError> {
        let mut inner = self.lock();
        inner.calls.push(format!(
            "close:{name}:{}",
            if force { "force" } else { "soft" }
        ));
        if force || inner.graceful_works {
            let key = normalize_app_name(name);
            inner.running.retain(|r| normalize_app_name(&r.name) != key);
        }
        Ok(())
    }
}

/// Controlador de sistemas sem suporte (Linux): tudo devolve `Unsupported`.
pub struct UnsupportedApps;

impl AppController for UnsupportedApps {
    fn list_installed(&self) -> Result<Vec<String>, AppError> {
        Err(AppError::Unsupported)
    }
    fn list_running(&self) -> Result<Vec<RunningApp>, AppError> {
        Err(AppError::Unsupported)
    }
    fn open_app(&self, _name: &str) -> Result<(), AppError> {
        Err(AppError::Unsupported)
    }
    fn open_url(&self, _url: &str) -> Result<(), AppError> {
        Err(AppError::Unsupported)
    }
    fn open_path(&self, _path: &Path) -> Result<(), AppError> {
        Err(AppError::Unsupported)
    }
    fn close_app(&self, _name: &str, _force: bool) -> Result<(), AppError> {
        Err(AppError::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_strips_suffix_and_case() {
        assert_eq!(normalize_app_name("  Safari.APP "), "safari");
        assert_eq!(normalize_app_name("Chrome.exe"), "chrome");
        assert_eq!(
            normalize_app_name("Visual Studio Code"),
            "visual studio code"
        );
    }

    #[test]
    fn app_name_validation() {
        assert!(valid_app_name("Safari"));
        assert!(valid_app_name("Visual Studio Code"));
        assert!(!valid_app_name(""));
        assert!(!valid_app_name("   "));
        assert!(!valid_app_name("-a"));
        assert!(!valid_app_name("../Safari"));
        assert!(!valid_app_name("C:\\Windows\\cmd.exe"));
        assert!(!valid_app_name("nome\ncom quebra"));
        assert!(!valid_app_name(&"a".repeat(257)));
    }

    #[test]
    fn allowlist_matches_regardless_of_case_and_extension() {
        let mut allowed = AllowedApps::new();
        assert!(allowed.add("Safari"));
        assert!(allowed.is_allowed("safari"));
        assert!(allowed.is_allowed("SAFARI.app"));
        assert!(!allowed.is_allowed("Terminal"));
        assert!(!allowed.is_allowed(""));
    }

    #[test]
    fn allowlist_rejects_invalid_and_dedups() {
        let mut allowed = AllowedApps::new();
        assert!(!allowed.add("-rf"));
        assert!(allowed.add("Notes"));
        assert!(allowed.add("notes.app"));
        assert_eq!(allowed.names().len(), 1);
        assert!(allowed.remove("NOTES"));
        assert!(!allowed.remove("Notes"));
        assert!(allowed.names().is_empty());
    }

    #[test]
    fn allow_all_opens_everything_except_blocked() {
        let mut allowed = AllowedApps::new();
        assert!(!allowed.is_allowed("Calculator"));
        allowed.set_allow_all(true);
        assert!(allowed.allow_all());
        assert!(allowed.is_allowed("Calculator"));
        assert!(allowed.is_allowed("Google Chrome.app"));
        for bloqueado in [
            "Terminal",
            "TERMINAL.app",
            "Passwords",
            "System Settings",
            "Cortex Desktop",
            "Tabby",
        ] {
            assert!(
                !allowed.is_allowed(bloqueado),
                "{bloqueado} deveria ficar bloqueado"
            );
        }
        assert!(!allowed.is_allowed("../etc"));
        assert!(!allowed.is_allowed(""));
    }

    #[test]
    fn allow_all_off_by_default_and_explicit_entry_still_wins() {
        let mut allowed = AllowedApps::new();
        assert!(!allowed.allow_all());
        // O usuário pode liberar de propósito um app da lista de bloqueio.
        assert!(allowed.add("Terminal"));
        assert!(allowed.is_allowed("terminal"));
        allowed.set_allow_all(true);
        allowed.set_allow_all(false);
        assert!(!allowed.is_allowed("Calculator"));
    }

    #[test]
    fn from_saved_skips_invalid_names() {
        let allowed = AllowedApps::from_saved(vec!["Safari".into(), "/bin/sh".into()]);
        assert_eq!(allowed.names(), &["Safari".to_string()]);
    }

    #[test]
    fn fake_open_then_close() {
        let fake = FakeApps::new(&["Notes"], &[]);
        fake.open_app("Notes").unwrap();
        assert_eq!(fake.list_running().unwrap().len(), 1);
        fake.close_app("notes", false).unwrap();
        assert!(fake.list_running().unwrap().is_empty());
        assert_eq!(fake.open_app("Outro"), Err(AppError::NotFound));
        assert_eq!(fake.calls()[0], "open:Notes");
    }

    #[test]
    fn fake_graceful_failure_needs_force() {
        let fake = FakeApps::new(&["Notes"], &["Notes"]);
        fake.set_graceful_works(false);
        fake.close_app("Notes", false).unwrap();
        assert_eq!(fake.list_running().unwrap().len(), 1);
        fake.close_app("Notes", true).unwrap();
        assert!(fake.list_running().unwrap().is_empty());
    }
}
