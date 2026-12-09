//! Cofre do token no Keychain (macOS) e no Credential Manager (Windows).
//!
//! O token de pareamento nunca vai para arquivo nem para o log: fica só no
//! cofre do sistema, pela crate `keyring`. Se o cofre não estiver disponível,
//! o app entra em `Status::VaultFailed` em vez de cair para texto puro.
//!
//! Serviço fixo `com.cortex.desktop` e usuário `device-token`: uma entrada por
//! computador, apagada no "esquecer este dispositivo".

use cortex_desktop_core::vault::{StoredToken, TokenVault, VaultError};
use keyring::Entry;

/// Identificador do serviço no cofre do sistema.
const SERVICE: &str = "com.cortex.desktop";
/// Nome da entrada (o token do dispositivo pareado).
const ACCOUNT: &str = "device-token";

pub struct SystemVault;

impl SystemVault {
    pub fn new() -> Self {
        Self
    }

    fn entry(&self) -> Result<Entry, VaultError> {
        Entry::new(SERVICE, ACCOUNT).map_err(|e| VaultError::Backend(e.to_string()))
    }
}

impl Default for SystemVault {
    fn default() -> Self {
        Self::new()
    }
}

impl TokenVault for SystemVault {
    fn save(&self, token: &StoredToken) -> Result<(), VaultError> {
        self.entry()?
            .set_password(&token.to_storage())
            .map_err(|e| VaultError::Backend(e.to_string()))
    }

    fn load(&self) -> Result<Option<StoredToken>, VaultError> {
        match self.entry()?.get_password() {
            Ok(texto) => StoredToken::from_storage(&texto)
                .map(Some)
                .map_err(|e| VaultError::Backend(e.to_string())),
            // Entrada ausente é o estado normal de um app ainda não pareado.
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(VaultError::Backend(e.to_string())),
        }
    }

    fn delete(&self) -> Result<(), VaultError> {
        match self.entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(VaultError::Backend(e.to_string())),
        }
    }
}
