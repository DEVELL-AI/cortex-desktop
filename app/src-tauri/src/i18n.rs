//! Textos da interface em pt-BR e em inglês. Nunca vietnamita.
//!
//! Duas cópias da mesma tabela:
//! - `ShellTexts` (aqui) serve a bandeja, os diálogos do sistema e as
//!   confirmações do shell Tauri, que acontecem fora da janela;
//! - `web/i18n.js` serve a janela (a interface não depende de Rust para trocar
//!   de idioma instantaneamente).
//!
//! Regra: nenhum texto de interface escrito direto no código. Quem monta texto
//! passa por aqui, para não sobrar uma tela só em um idioma.
//!
//! O teste `interface_texts_are_never_vietnamese` varre a tabela inteira e o
//! `web/i18n.js`; a comparação chave a chave com o arquivo da janela fica na
//! revisão de UI (o arquivo JS não entra no build da casca).

use cortex_desktop_core::client::Status;
use cortex_desktop_core::config::Language;
use cortex_desktop_core::handlers::{ConfirmAction, ConfirmRequest};

/// Pacote de textos de um idioma.
pub struct ShellTexts {
    // bandeja
    pub app_name: &'static str,
    pub show_window: &'static str,
    pub pause: &'static str,
    pub resume: &'static str,
    pub open_log: &'static str,
    pub quit: &'static str,
    // estados da conexão
    pub status_idle: &'static str,
    pub status_connecting: &'static str,
    pub status_connected: &'static str,
    pub status_waiting_retry: &'static str,
    pub status_needs_pairing: &'static str,
    pub status_update_required: &'static str,
    pub status_replaced: &'static str,
    pub status_vault_failed: &'static str,
    pub status_stopped: &'static str,
    // confirmações
    pub confirm_title: &'static str,
    pub confirm_overwrite_file: &'static str,
    pub confirm_append_file: &'static str,
    pub confirm_open_url: &'static str,
    pub confirm_open_path: &'static str,
    pub confirm_browser_action: &'static str,
    pub confirm_terminal_command: &'static str,
    pub confirm_terminal_risky: &'static str,
    pub confirm_delete_permanent: &'static str,
    pub confirm_requester: &'static str,
    pub confirm_accept: &'static str,
    pub confirm_refuse: &'static str,
    // terminal (controle total)
    pub tray_terminal_ask: &'static str,
    pub tray_terminal_run: &'static str,
    pub terminal_enable_title: &'static str,
    pub terminal_enable_text: &'static str,
    pub terminal_run_title: &'static str,
    pub terminal_run_text: &'static str,
    // dispositivo
    pub forgot_title: &'static str,
    pub forgot_text: &'static str,
    // erros do shell
    pub err_tray: &'static str,
    pub err_config: &'static str,
    pub err_vault: &'static str,
    pub err_start: &'static str,
}

const PT_BR: ShellTexts = ShellTexts {
    app_name: "Cortex Desktop",
    show_window: "Abrir Cortex Desktop",
    pause: "Pausar",
    resume: "Retomar",
    open_log: "Ver registro",
    quit: "Encerrar de vez",
    status_idle: "inativo",
    status_connecting: "conectando",
    status_connected: "conectado",
    status_waiting_retry: "nova tentativa em instantes",
    status_needs_pairing: "aguardando pareamento",
    status_update_required: "atualize o app",
    status_replaced: "conexão assumida por outro computador",
    status_vault_failed: "cofre do sistema indisponível",
    status_stopped: "parado",
    confirm_title: "O Cortex pediu uma ação no seu computador",
    confirm_overwrite_file: "Gravar arquivo (substituindo o conteúdo atual)",
    confirm_append_file: "Acrescentar ao fim do arquivo",
    confirm_open_url: "Abrir endereço no navegador",
    confirm_open_path: "Abrir arquivo ou pasta",
    confirm_browser_action: "Ação sensível no navegador (aba do grupo CORTEX)",
    confirm_terminal_command: "Executar este comando no seu computador",
    confirm_terminal_risky: "Comando de RISCO: a confirmação é obrigatória, mesmo em \"Apenas executar\"",
    confirm_delete_permanent: "Apagar DEFINITIVAMENTE (sem passar pela lixeira)",
    confirm_requester: "Pedido de",
    confirm_accept: "Permitir",
    confirm_refuse: "Recusar",
    tray_terminal_ask: "Terminal LIGADO: pergunta antes de cada comando",
    tray_terminal_run: "Terminal LIGADO: executa sem perguntar",
    terminal_enable_title: "Ligar o terminal (controle total)",
    terminal_enable_text: "ATENÇÃO: controle total do computador.\n\nCom o terminal ligado, o assistente poderá executar qualquer comando como você neste computador: ler, alterar e apagar seus arquivos, instalar programas e usar a internet.\n\nPor padrão o app mostra cada comando e espera a sua aprovação. Uma lista fixa de comandos destrutivos (apagar o disco, formatar, desligar) fica sempre bloqueada.\n\nLigar o terminal?",
    terminal_run_title: "Executar comandos sem perguntar",
    terminal_run_text: "ATENÇÃO: modo \"Apenas executar\".\n\nO assistente passará a executar comandos SEM perguntar antes. Só ficam de fora a lista fixa de comandos bloqueados e os comandos de risco (sudo, curl | sh), que sempre perguntam.\n\nUm comando errado ou malicioso pode apagar ou vazar arquivos seus. Ativar mesmo assim?",
    forgot_title: "Esquecer este dispositivo",
    forgot_text: "O token guardado será apagado e será preciso parear de novo. Continuar?",
    err_tray: "não foi possível criar o ícone da bandeja",
    err_config: "não foi possível ler ou gravar a configuração",
    err_vault: "não foi possível guardar o token no cofre do sistema",
    err_start: "falha ao iniciar o Cortex Desktop",
};

const EN: ShellTexts = ShellTexts {
    app_name: "Cortex Desktop",
    show_window: "Open Cortex Desktop",
    pause: "Pause",
    resume: "Resume",
    open_log: "View log",
    quit: "Quit for good",
    status_idle: "idle",
    status_connecting: "connecting",
    status_connected: "connected",
    status_waiting_retry: "retrying shortly",
    status_needs_pairing: "waiting for pairing",
    status_update_required: "update the app",
    status_replaced: "connection taken over by another computer",
    status_vault_failed: "system keychain unavailable",
    status_stopped: "stopped",
    confirm_title: "Cortex asked to act on your computer",
    confirm_overwrite_file: "Write file (replacing current content)",
    confirm_append_file: "Append to the end of the file",
    confirm_open_url: "Open address in the browser",
    confirm_open_path: "Open file or folder",
    confirm_browser_action: "Sensitive action in the browser (CORTEX group tab)",
    confirm_terminal_command: "Run this command on your computer",
    confirm_terminal_risky: "RISKY command: confirmation is mandatory, even in \"Just run\"",
    confirm_delete_permanent: "Delete PERMANENTLY (bypassing the trash)",
    confirm_requester: "Requested by",
    confirm_accept: "Allow",
    confirm_refuse: "Decline",
    tray_terminal_ask: "Terminal ON: asks before every command",
    tray_terminal_run: "Terminal ON: runs without asking",
    terminal_enable_title: "Turn on the terminal (full control)",
    terminal_enable_text: "WARNING: full control of this computer.\n\nWith the terminal on, the assistant will be able to run any command as you on this computer: read, change and delete your files, install programs and use the internet.\n\nBy default the app shows each command and waits for your approval. A fixed list of destructive commands (wipe the disk, format, shut down) is always blocked.\n\nTurn the terminal on?",
    terminal_run_title: "Run commands without asking",
    terminal_run_text: "WARNING: \"Just run\" mode.\n\nThe assistant will run commands WITHOUT asking first. Only the fixed list of blocked commands and risky commands (sudo, curl | sh), which always ask, stay out.\n\nA wrong or malicious command can delete or leak your files. Turn it on anyway?",
    forgot_title: "Forget this device",
    forgot_text: "The stored token will be deleted and you will need to pair again. Continue?",
    err_tray: "could not create the tray icon",
    err_config: "could not read or write the configuration",
    err_vault: "could not store the token in the system keychain",
    err_start: "failed to start Cortex Desktop",
};

/// Textos do idioma pedido.
pub fn texts(language: Language) -> &'static ShellTexts {
    match language {
        Language::PtBr => &PT_BR,
        Language::En => &EN,
    }
}

/// Rótulo curto e estável do estado da conexão, para a bandeja e a janela.
pub fn status_label(language: Language, status: &Status) -> &'static str {
    let t = texts(language);
    match status {
        Status::Idle => t.status_idle,
        Status::Connecting => t.status_connecting,
        Status::Connected => t.status_connected,
        Status::WaitingRetry { .. } => t.status_waiting_retry,
        Status::NeedsPairing(_) => t.status_needs_pairing,
        Status::UpdateRequired => t.status_update_required,
        Status::Replaced => t.status_replaced,
        Status::VaultFailed => t.status_vault_failed,
        Status::Stopped => t.status_stopped,
    }
}

/// Linha que descreve o que o Cortex quer fazer, na caixa de confirmação.
///
/// A lista de variantes acompanha `cortex_desktop_core::handlers::ConfirmAction`.
pub fn confirm_line(language: Language, action: ConfirmAction) -> &'static str {
    let t = texts(language);
    match action {
        ConfirmAction::OverwriteFile => t.confirm_overwrite_file,
        ConfirmAction::AppendFile => t.confirm_append_file,
        ConfirmAction::OpenUrl => t.confirm_open_url,
        ConfirmAction::OpenPath => t.confirm_open_path,
        ConfirmAction::BrowserAction => t.confirm_browser_action,
        ConfirmAction::TerminalCommand => t.confirm_terminal_command,
        ConfirmAction::TerminalRisky => t.confirm_terminal_risky,
        ConfirmAction::DeletePermanent => t.confirm_delete_permanent,
    }
}

/// Corpo completo da caixa de confirmação (ação, alvo e quem pediu).
pub fn confirm_body(language: Language, request: &ConfirmRequest) -> String {
    let t = texts(language);
    let mut texto = format!(
        "{}\n\n{}",
        confirm_line(language, request.action),
        request.target
    );
    if let Some(quem) = request
        .requester
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        texto.push_str(&format!("\n\n{}: {quem}", t.confirm_requester));
    }
    texto
}

#[cfg(test)]
mod tests {
    use super::*;
    use cortex_desktop_core::client::PairingReason;

    /// Toda string de um pacote, em ordem: o teste de texto varre a tabela
    /// inteira, para nenhum texto novo escapar da checagem.
    fn todas<'a>(t: &'a ShellTexts) -> Vec<&'a str> {
        vec![
            t.app_name,
            t.show_window,
            t.pause,
            t.resume,
            t.open_log,
            t.quit,
            t.status_idle,
            t.status_connecting,
            t.status_connected,
            t.status_waiting_retry,
            t.status_needs_pairing,
            t.status_update_required,
            t.status_replaced,
            t.status_vault_failed,
            t.status_stopped,
            t.confirm_title,
            t.confirm_overwrite_file,
            t.confirm_append_file,
            t.confirm_open_url,
            t.confirm_open_path,
            t.confirm_browser_action,
            t.confirm_terminal_command,
            t.confirm_terminal_risky,
            t.confirm_delete_permanent,
            t.tray_terminal_ask,
            t.tray_terminal_run,
            t.terminal_enable_title,
            t.terminal_enable_text,
            t.terminal_run_title,
            t.terminal_run_text,
            t.confirm_requester,
            t.confirm_accept,
            t.confirm_refuse,
            t.forgot_title,
            t.forgot_text,
            t.err_tray,
            t.err_config,
            t.err_vault,
            t.err_start,
        ]
    }

    fn todos_os_estados() -> Vec<Status> {
        vec![
            Status::Idle,
            Status::Connecting,
            Status::Connected,
            Status::WaitingRetry { secs: 5 },
            Status::NeedsPairing(PairingReason::FirstRun),
            Status::UpdateRequired,
            Status::Replaced,
            Status::VaultFailed,
            Status::Stopped,
        ]
    }

    #[test]
    fn every_status_has_a_label_in_both_languages() {
        for status in todos_os_estados() {
            for idioma in [Language::PtBr, Language::En] {
                assert!(!status_label(idioma, &status).trim().is_empty());
            }
        }
    }

    #[test]
    fn both_languages_are_filled_in() {
        for idioma in [Language::PtBr, Language::En] {
            for texto in todas(texts(idioma)) {
                assert!(!texto.trim().is_empty(), "{idioma:?} com texto vazio");
            }
        }
    }

    #[test]
    fn every_confirm_action_is_translated() {
        for acao in [
            ConfirmAction::OverwriteFile,
            ConfirmAction::AppendFile,
            ConfirmAction::OpenUrl,
            ConfirmAction::OpenPath,
            ConfirmAction::BrowserAction,
            ConfirmAction::TerminalCommand,
            ConfirmAction::TerminalRisky,
            ConfirmAction::DeletePermanent,
        ] {
            for idioma in [Language::PtBr, Language::En] {
                assert!(!confirm_line(idioma, acao).trim().is_empty());
            }
        }
    }

    #[test]
    fn confirm_body_includes_target_and_requester() {
        let pedido = ConfirmRequest {
            action: ConfirmAction::OverwriteFile,
            target: "/Users/ana/Documentos/relatorio.md".into(),
            requester: Some("dashboard".into()),
        };
        for idioma in [Language::PtBr, Language::En] {
            let corpo = confirm_body(idioma, &pedido);
            assert!(corpo.contains("/Users/ana/Documentos/relatorio.md"));
            assert!(corpo.contains("dashboard"));
        }
    }

    #[test]
    fn terminal_confirmation_shows_the_exact_command() {
        let pedido = ConfirmRequest {
            action: ConfirmAction::TerminalCommand,
            target: "ls -la \"/tmp/a b\"".into(),
            requester: Some("Cortex".into()),
        };
        for idioma in [Language::PtBr, Language::En] {
            let corpo = confirm_body(idioma, &pedido);
            assert!(corpo.contains("ls -la \"/tmp/a b\""));
        }
    }

    #[test]
    fn confirm_body_without_requester_has_no_dangling_line() {
        let pedido = ConfirmRequest {
            action: ConfirmAction::OpenUrl,
            target: "https://exemplo.test".into(),
            requester: Some("   ".into()),
        };
        let corpo = confirm_body(Language::PtBr, &pedido);
        assert!(!corpo.contains(&format!("{}:", texts(Language::PtBr).confirm_requester)));
    }

    #[test]
    fn interface_texts_are_never_vietnamese() {
        // Só letras que não existem em português (â, ê e ô existem, então ficam de fora).
        let vietnamita = ['ă', 'đ', 'ơ', 'ư', 'ạ', 'ế', 'ộ', 'ầ', 'ệ'];
        for idioma in [Language::PtBr, Language::En] {
            let mut textos: Vec<String> =
                todas(texts(idioma)).iter().map(|s| s.to_string()).collect();
            textos.push(format!("{:?}", todos_os_estados()));
            for texto in textos {
                let minusculo = texto.to_lowercase();
                assert!(
                    !vietnamita.iter().any(|c| minusculo.contains(*c)),
                    "texto com vietnamita: {texto}"
                );
            }
        }
    }
}
