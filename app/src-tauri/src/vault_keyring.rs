//! Cofre do token no cofre do sistema: Keychain no macOS, Gerenciador de
//! Credenciais no Windows. Fora desses dois sistemas (build de desenvolvimento
//! em Linux) cai num cofre em memória, que não persiste nada.

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod imp {
    use cortex_desktop_core::vault::{SecretString, TokenVault, VaultError};
    use keyring::Entry;

    /// Serviço e conta usados no cofre do sistema.
    const SERVICE: &str = "ai.devell.cortex.desktop";
    const ACCOUNT: &str = "device-token";

    /// Cofre real do sistema operacional.
    pub struct SystemVault;

    impl SystemVault {
        pub fn new() -> Self {
            Self
        }

        fn entry() -> Result<Entry, VaultError> {
            Entry::new(SERVICE, ACCOUNT).map_err(|e| VaultError::Backend(e.to_string()))
        }
    }

    impl TokenVault for SystemVault {
        fn save(&self, token: &SecretString) -> Result<(), VaultError> {
            Self::entry()?
                .set_password(token.expose())
                .map_err(|e| VaultError::Backend(e.to_string()))
        }

        fn load(&self) -> Result<Option<SecretString>, VaultError> {
            match Self::entry()?.get_password() {
                Ok(texto) => Ok(Some(SecretString::new(texto))),
                // Sem token gravado não é erro: o app pede o pareamento.
                Err(keyring::Error::NoEntry) => Ok(None),
                Err(e) => Err(VaultError::Backend(e.to_string())),
            }
        }

        fn delete(&self) -> Result<(), VaultError> {
            match Self::entry()?.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(e) => Err(VaultError::Backend(e.to_string())),
            }
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod imp {
    use cortex_desktop_core::vault::{MemoryVault, SecretString, TokenVault, VaultError};

    /// Sem cofre do sistema: guarda só em memória (não persiste entre execuções).
    pub struct SystemVault {
        memoria: MemoryVault,
    }

    impl SystemVault {
        pub fn new() -> Self {
            Self {
                memoria: MemoryVault::new(),
            }
        }
    }

    impl TokenVault for SystemVault {
        fn save(&self, token: &SecretString) -> Result<(), VaultError> {
            self.memoria.save(token)
        }

        fn load(&self) -> Result<Option<SecretString>, VaultError> {
            self.memoria.load()
        }

        fn delete(&self) -> Result<(), VaultError> {
            self.memoria.delete()
        }
    }
}

pub use imp::SystemVault;
