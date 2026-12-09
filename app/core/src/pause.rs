//! Estado de pausa do app.
//!
//! Com o app pausado, nenhuma ação pedida pelo servidor pode ser executada.
//! O estado é compartilhado por clones (bandeja, UI e conexão olham o mesmo
//! valor) e a verificação é feita por [`PauseState::ensure_active`] antes de
//! qualquer ação.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use thiserror::Error;

/// Erro devolvido quando uma ação é tentada com o app pausado.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("o Cortex Desktop está pausado")]
pub struct Paused;

/// Indicador de pausa compartilhado entre threads.
#[derive(Debug, Clone, Default)]
pub struct PauseState {
    paused: Arc<AtomicBool>,
}

impl PauseState {
    /// Cria o estado já pausado ou ativo (usado ao restaurar do disco).
    pub fn new(paused: bool) -> Self {
        Self {
            paused: Arc::new(AtomicBool::new(paused)),
        }
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    pub fn set_paused(&self, value: bool) {
        self.paused.store(value, Ordering::SeqCst);
    }

    /// Inverte o estado e devolve o novo valor (botão da bandeja).
    pub fn toggle(&self) -> bool {
        !self.paused.fetch_xor(true, Ordering::SeqCst)
    }

    /// Falha com [`Paused`] se o app estiver pausado.
    pub fn ensure_active(&self) -> Result<(), Paused> {
        if self.is_paused() {
            Err(Paused)
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_active_by_default() {
        let s = PauseState::default();
        assert!(!s.is_paused());
        assert!(s.ensure_active().is_ok());
    }

    #[test]
    fn paused_blocks_actions() {
        let s = PauseState::new(true);
        assert_eq!(s.ensure_active(), Err(Paused));
    }

    #[test]
    fn toggle_returns_new_value() {
        let s = PauseState::default();
        assert!(s.toggle());
        assert!(s.is_paused());
        assert!(!s.toggle());
        assert!(!s.is_paused());
    }

    #[test]
    fn clones_share_state() {
        let a = PauseState::default();
        let b = a.clone();
        a.set_paused(true);
        assert!(b.is_paused());
    }
}
