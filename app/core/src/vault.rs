//! Cofre do token de pareamento.
//!
//! O core só define a interface. A implementação real usa o Keychain (macOS) e
//! o Credential Manager (Windows) pela crate `keyring`, no shell `src-tauri`,
//! para manter este crate livre de dependências do sistema. O token nunca vai
//! para arquivo de configuração nem para o log.
//!
//! O token é guardado junto do HOST para o qual ele foi emitido
//! (`StoredToken`), o que fecha o A-1 do lado do cofre: se a configuração
//! apontar para outro host, o token do host antigo não pode ser enviado. A
//! carga lê o formato novo (`host` + `token`) e, por compatibilidade, aceita o
//! token puro gravado por uma versão anterior; nesse caso o host vem vazio e o
//! app trata como "sem host": pede pareamento de novo em vez de mandar o token.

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
    #[error("conteúdo do cofre em formato inválido")]
    Corrupt,
}

/// Token guardado com o host para o qual ele vale.
#[derive(Clone, PartialEq, Eq)]
pub struct StoredToken {
    host: String,
    token: SecretString,
}

impl StoredToken {
    pub fn new(host: impl Into<String>, token: SecretString) -> Self {
        Self {
            host: host.into().trim().to_lowercase(),
            token,
        }
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn token(&self) -> &SecretString {
        &self.token
    }

    /// Diz se o token pode ir para este host. Host vazio (token antigo) nunca
    /// casa: melhor parear de novo do que arriscar mandar o token para outro
    /// servidor.
    pub fn is_for_host(&self, host: &str) -> bool {
        !self.host.is_empty() && self.host == host.trim().to_lowercase()
    }

    /// Formato gravado no cofre: `<host>\n<token>`.
    ///
    /// O host não é segredo, mas o campo fica dentro do mesmo item do cofre
    /// para não existir um arquivo extra com metadado de pareamento.
    pub fn to_storage(&self) -> String {
        format!("{}\n{}", self.host, self.token.expose())
    }

    /// Lê o formato gravado. Sem quebra de linha, o conteúdo é tratado como
    /// token puro de versão anterior (host vazio).
    pub fn from_storage(raw: &str) -> Result<Self, VaultError> {
        match raw.split_once('\n') {
            Some((host, token)) if !token.is_empty() => {
                Ok(Self::new(host, SecretString::new(token)))
            }
            Some(_) => Err(VaultError::Corrupt),
            None if !raw.is_empty() => Ok(Self::new("", SecretString::new(raw))),
            None => Err(VaultError::Corrupt),
        }
    }
}

impl fmt::Debug for StoredToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoredToken")
            .field("host", &self.host)
            .field("token", &"[oculto]")
            .finish()
    }
}

/// Interface do cofre do token.
pub trait TokenVault: Send + Sync {
    fn save(&self, token: &StoredToken) -> Result<(), VaultError>;
    fn load(&self) -> Result<Option<StoredToken>, VaultError>;
    /// Apaga o token; não falha se ele não existir.
    fn delete(&self) -> Result<(), VaultError>;
}

/// Cofre em memória, para testes e para o modo sem cofre do sistema.
#[derive(Default)]
pub struct MemoryVault {
    slot: Mutex<Option<StoredToken>>,
}

impl MemoryVault {
    pub fn new() -> Self {
        Self::default()
    }
}

impl TokenVault for MemoryVault {
    fn save(&self, token: &StoredToken) -> Result<(), VaultError> {
        *self.slot.lock().map_err(|_| VaultError::Poisoned)? = Some(token.clone());
        Ok(())
    }

    fn load(&self) -> Result<Option<StoredToken>, VaultError> {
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
        let stored = StoredToken::new("cortex.exemplo.com", s);
        let shown = format!("{stored:?}");
        assert!(!shown.contains("super-segredo-123"));
        assert!(shown.contains("cortex.exemplo.com"));
    }

    #[test]
    fn save_load_delete_roundtrip() {
        let v = MemoryVault::new();
        assert_eq!(v.load().unwrap(), None);
        let stored = StoredToken::new("cortex.exemplo.com", SecretString::new("tok"));
        v.save(&stored).unwrap();
        assert_eq!(v.load().unwrap().unwrap().token().expose(), "tok");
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
        v.save(&StoredToken::new("a.example", SecretString::new("a")))
            .unwrap();
        v.save(&StoredToken::new("a.example", SecretString::new("b")))
            .unwrap();
        assert_eq!(v.load().unwrap().unwrap().token().expose(), "b");
    }

    // -----------------------------------------------------------------
    // Regressão A-1 (lado do cofre): token preso ao host de origem.
    // -----------------------------------------------------------------

    #[test]
    fn regression_a1_token_does_not_travel_to_another_host() {
        let stored = StoredToken::new("cortex.exemplo.com", SecretString::new("tok"));
        assert!(stored.is_for_host("CORTEX.exemplo.com"));
        assert!(!stored.is_for_host("evil.com"));
        assert!(!stored.is_for_host("cortex.exemplo.com.evil.com"));
        // Token gravado por versão antiga (sem host) nunca casa.
        let antigo = StoredToken::new("", SecretString::new("tok"));
        assert!(!antigo.is_for_host("cortex.exemplo.com"));
        assert!(!antigo.is_for_host(""));
    }

    #[test]
    fn storage_format_keeps_host_and_token_together() {
        let stored = StoredToken::new("Cortex.Exemplo.com", SecretString::new("tok-123"));
        let raw = stored.to_storage();
        assert_eq!(raw, "cortex.exemplo.com\ntok-123");
        let back = StoredToken::from_storage(&raw).unwrap();
        assert_eq!(back.host(), "cortex.exemplo.com");
        assert_eq!(back.token().expose(), "tok-123");
    }

    #[test]
    fn legacy_token_without_host_is_accepted_but_never_matches() {
        let back = StoredToken::from_storage("apenas-o-token").unwrap();
        assert_eq!(back.host(), "");
        assert!(!back.is_for_host("cortex.exemplo.com"));
    }

    #[test]
    fn corrupt_storage_is_an_error() {
        assert_eq!(
            StoredToken::from_storage("").err(),
            Some(VaultError::Corrupt)
        );
        assert_eq!(
            StoredToken::from_storage("host\n").err(),
            Some(VaultError::Corrupt)
        );
    }
}
