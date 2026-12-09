//! Cofre do token de pareamento.
//!
//! O core só define a interface. A implementação real usa o Keychain (macOS) e
//! o Credential Manager (Windows) pela crate `keyring`, no shell `src-tauri`,
//! para manter este crate livre de dependências do sistema. O token nunca vai
//! para arquivo de configuração nem para o log.

use std::fmt;
use std::sync::Mutex;

use thiserror::Error;

/// Texto secreto: o `Debug` nunca mostra o conteúdo, para não vazar em logs.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretString(String);

impl SecretString {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Acesso explícito ao valor; use só na hora de enviar ao servidor.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretString([oculto])")
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum VaultError {
    /// Falha do cofre do sistema (sem acesso, bloqueado, indisponível).
    #[error("falha no cofre do sistema: {0}")]
    Backend(String),
    #[error("cofre indisponível (estado interno corrompido)")]
    Poisoned,
}

/// Interface do cofre do token.
pub trait TokenVault: Send + Sync {
    fn save(&self, token: &SecretString) -> Result<(), VaultError>;
    fn load(&self) -> Result<Option<SecretString>, VaultError>;
    /// Apaga o token; não falha se ele não existir.
    fn delete(&self) -> Result<(), VaultError>;
}

/// Cofre em memória, para testes e para o modo sem cofre do sistema.
#[derive(Default)]
pub struct MemoryVault {
    slot: Mutex<Option<SecretString>>,
}

impl MemoryVault {
    pub fn new() -> Self {
        Self::default()
    }
}

impl TokenVault for MemoryVault {
    fn save(&self, token: &SecretString) -> Result<(), VaultError> {
        *self.slot.lock().map_err(|_| VaultError::Poisoned)? = Some(token.clone());
        Ok(())
    }

    fn load(&self) -> Result<Option<SecretString>, VaultError> {
        Ok(self.slot.lock().map_err(|_| VaultError::Poisoned)?.clone())
    }

    fn delete(&self) -> Result<(), VaultError> {
        *self.slot.lock().map_err(|_| VaultError::Poisoned)? = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_shows_secret() {
        let s = SecretString::new("super-segredo-123");
        let shown = format!("{s:?}");
        assert!(!shown.contains("super-segredo-123"));
    }

    #[test]
    fn save_load_delete_roundtrip() {
        let v = MemoryVault::new();
        assert_eq!(v.load().unwrap(), None);
        v.save(&SecretString::new("tok")).unwrap();
        assert_eq!(v.load().unwrap().unwrap().expose(), "tok");
        v.delete().unwrap();
        assert_eq!(v.load().unwrap(), None);
    }

    #[test]
    fn delete_is_idempotent() {
        let v = MemoryVault::new();
        v.delete().unwrap();
        v.delete().unwrap();
    }

    #[test]
    fn save_overwrites_previous_token() {
        let v = MemoryVault::new();
        v.save(&SecretString::new("a")).unwrap();
        v.save(&SecretString::new("b")).unwrap();
        assert_eq!(v.load().unwrap().unwrap().expose(), "b");
    }
}
