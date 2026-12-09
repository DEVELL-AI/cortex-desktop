//! Janela de confirmação para ações sensíveis.
//!
//! A pergunta vai para a interface do app e a resposta volta pelo canal. O laço
//! de conexão fica bloqueado esperando; sem resposta no prazo, vale NEGAR.

use std::sync::mpsc;
use std::time::Duration;

use cortex_desktop_core::config::Language;
use cortex_desktop_core::handlers::{ConfirmRequest, Confirmer};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};

use crate::i18n;
use crate::state::AppState;

/// Quanto tempo a janela espera a resposta do usuário antes de negar.
const CONFIRM_TIMEOUT: Duration = Duration::from_secs(120);

/// Confirmação de verdade, com janela na tela do app.
pub struct ShellConfirmer {
    app: AppHandle,
}

impl ShellConfirmer {
    pub fn new(app: AppHandle) -> Self {
        Self { app }
    }
}

impl Confirmer for ShellConfirmer {
    fn confirm(&self, request: &ConfirmRequest) -> bool {
        let idioma = self
            .app
            .try_state::<AppState>()
            .map(|estado| estado.language())
            .unwrap_or(Language::PtBr);
        let titulo = i18n::texts(idioma).confirm_title.to_string();
        let texto = i18n::confirm_text(idioma, request);
        ask(&self.app, &titulo, &texto)
    }
}

/// Pergunta sim/não na tela. Devolve `false` se a janela não puder aparecer.
pub fn ask(app: &AppHandle, title: &str, message: &str) -> bool {
    let (tx, rx) = mpsc::channel::<bool>();
    let alvo = app.clone();
    let titulo = title.to_string();
    let texto = message.to_string();
    let agendou = app.run_on_main_thread(move || {
        alvo.dialog()
            .message(texto)
            .title(titulo)
            .buttons(MessageDialogButtons::OkCancel)
            .show(move |confirmado| {
                // Se a janela sumir sem resposta, o canal fecha e o `recv` abaixo falha: nega.
                let _ = tx.send(confirmado);
            });
    });
    if agendou.is_err() {
        return false;
    }
    rx.recv_timeout(CONFIRM_TIMEOUT).unwrap_or(false)
}
