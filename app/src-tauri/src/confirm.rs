//! Caixa de confirmação do shell para as ações sensíveis.
//!
//! O núcleo (`cortex_desktop_core::handlers::Confirmer`) decide QUANDO pedir
//! confirmação; aqui só mostramos a caixa do sistema e esperamos a resposta.
//! Enquanto o usuário não responde, a chamada fica bloqueada (ela roda em
//! `spawn_blocking` do lado do cliente).

use std::sync::mpsc;
use std::time::Duration;

use cortex_desktop_core::config::Language;
use cortex_desktop_core::handlers::{ConfirmRequest, Confirmer};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

use crate::i18n;
use crate::state::AppState;

/// Quanto tempo a caixa fica aberta esperando resposta. Sem resposta vale não.
const CONFIRM_TIMEOUT: Duration = Duration::from_secs(120);

pub struct ShellConfirmer {
    app: AppHandle,
}

impl ShellConfirmer {
    pub fn new(app: AppHandle) -> Self {
        Self { app }
    }

    fn language(&self) -> Language {
        self.app
            .try_state::<AppState>()
            .map(|estado| estado.language())
            .unwrap_or(Language::PtBr)
    }
}

impl Confirmer for ShellConfirmer {
    fn confirm(&self, request: &ConfirmRequest) -> bool {
        let idioma = self.language();
        ask(
            &self.app,
            i18n::confirm_body(idioma, request),
            i18n::texts(idioma),
        )
    }
}

/// Mostra a caixa e devolve a resposta. Fecha junto com o app, de propósito:
/// o usuário sempre vê o que foi pedido antes de permitir.
pub fn ask(app: &AppHandle, body: String, texts: &i18n::ShellTexts) -> bool {
    ask_titled(app, texts.confirm_title, body, texts)
}

/// Como `ask`, com título próprio (alertas de ligar o terminal).
pub fn ask_titled(app: &AppHandle, title: &str, body: String, texts: &i18n::ShellTexts) -> bool {
    let (tx, rx) = mpsc::channel::<bool>();
    app.dialog()
        .message(body)
        .title(title)
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            texts.confirm_accept.to_string(),
            texts.confirm_refuse.to_string(),
        ))
        .show(move |permitido| {
            let _ = tx.send(permitido);
        });
    rx.recv_timeout(CONFIRM_TIMEOUT).unwrap_or(false)
}
