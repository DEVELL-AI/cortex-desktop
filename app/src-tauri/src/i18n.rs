//! Textos da interface do app. Só pt-BR e inglês, na ordem: português primeiro.

use cortex_desktop_core::client::Status;
use cortex_desktop_core::config::Language;
use cortex_desktop_core::handlers::{ConfirmAction, ConfirmRequest};

/// Conjunto de textos de um idioma.
pub struct Texts {
    pub show_window: &'static str,
    pub pause: &'static str,
    pub resume: &'static str,
    pub open_log: &'static str,
    pub quit: &'static str,
    pub confirm_title: &'static str,
    pub confirm_yes: &'static str,
    pub confirm_no: &'static str,
    pub forgot_title: &'static str,
    pub forgot_text: &'static str,
}

pub const PT: Texts = Texts {
    show_window: "Abrir janela",
    pause: "Pausar",
    resume: "Retomar",
    open_log: "Ver registro",
    quit: "Sair",
    confirm_title: "O Cortex pediu uma ação",
    confirm_yes: "Permitir",
    confirm_no: "Negar",
    forgot_title: "Desparear este computador",
    forgot_text: "O Cortex deixa de agir neste computador até um novo pareamento. Continuar?",
};

pub const EN: Texts = Texts {
    show_window: "Open window",
    pause: "Pause",
    resume: "Resume",
    open_log: "View log",
    quit: "Quit",
    confirm_title: "Cortex asked for an action",
    confirm_yes: "Allow",
    confirm_no: "Deny",
    forgot_title: "Unpair this computer",
    forgot_text: "Cortex stops acting on this computer until it is paired again. Continue?",
};

/// Textos do idioma escolhido.
pub fn texts(language: Language) -> &'static Texts {
    match language {
        Language::PtBr => &PT,
        Language::En => &EN,
    }
}

/// Rótulo do estado da conexão, para a bandeja e a janela.
pub fn status_label(language: Language, status: &Status) -> String {
    let pt = language == Language::PtBr;
    match status {
        Status::Idle => (if pt { "Parado" } else { "Idle" }).to_string(),
        Status::Connecting => (if pt { "Conectando" } else { "Connecting" }).to_string(),
        Status::Connected => (if pt { "Conectado" } else { "Connected" }).to_string(),
        Status::WaitingRetry { secs } => {
            if pt {
                format!("Tentando de novo em {secs}s")
            } else {
                format!("Retrying in {secs}s")
            }
        }
        Status::NeedsPairing(_) => (if pt {
            "Precisa parear"
        } else {
            "Needs pairing"
        })
        .to_string(),
        Status::UpdateRequired => (if pt {
            "Atualize o app"
        } else {
            "Update the app"
        })
        .to_string(),
        Status::Replaced => (if pt {
            "Outra sessão assumiu"
        } else {
            "Another session took over"
        })
        .to_string(),
        Status::VaultFailed => (if pt {
            "Cofre do sistema indisponível"
        } else {
            "System keychain unavailable"
        },)
            .to_string(),
        Status::Stopped => (if pt { "Encerrado" } else { "Stopped" }).to_string(),
    }
}

/// Nome da ação sensível, para a janela de confirmação.
pub fn action_label(language: Language, action: ConfirmAction) -> &'static str {
    let pt = language == Language::PtBr;
    match action {
        ConfirmAction::OverwriteFile => {
            if pt {
                "sobrescrever um arquivo"
            } else {
                "overwrite a file"
            }
        }
        ConfirmAction::AppendFile => {
            if pt {
                "acrescentar a um arquivo"
            } else {
                "append to a file"
            }
        }
        ConfirmAction::OpenUrl => {
            if pt {
                "abrir um endereço no navegador"
            } else {
                "open an address in the browser"
            }
        }
        ConfirmAction::OpenPath => {
            if pt {
                "abrir uma pasta ou arquivo"
            } else {
                "open a folder or file"
            }
        }
    }
}

/// Texto da janela de confirmação: ação, alvo e quem pediu. Nunca mostra conteúdo de arquivo.
pub fn confirm_text(language: Language, request: &ConfirmRequest) -> String {
    let pt = language == Language::PtBr;
    let acao = action_label(language, request.action);
    let quem = request
        .requester
        .as_deref()
        .unwrap_or(if pt { "Cortex" } else { "Cortex" });
    if pt {
        format!(
            "O Cortex quer {acao}:\n\n{}\n\nPedido por: {quem}",
            request.target
        )
    } else {
        format!(
            "Cortex wants to {acao}:\n\n{}\n\nRequested by: {quem}",
            request.target
        )
    }
}
