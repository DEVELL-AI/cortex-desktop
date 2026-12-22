//! Máquina de estados pura do cliente WebSocket.
//!
//! Separada de `client.rs` de propósito: `client.rs` tem rede, TLS e tarefas, e
//! o que se prova em Linux sem rede é a DECISÃO. Aqui ficam duas decisões que a
//! revisão de segurança pediu para fechar:
//!
//! - **M-7, resposta de pausa.** Quando um request é cancelado porque o usuário
//!   pausou, a ação pode já ter sido executada (o `file_write` já gravou). Dizer
//!   "cancelado" com `ok = false` faz o modelo repetir a escrita, e repetir uma
//!   escrita não é inofensivo. A regra: se o efeito começou, a resposta é
//!   `ok = true` com `result.applied = true` e `paused_after = true`; se não
//!   começou, é `paused`.
//! - **A-1, token preso ao host.** `AuthPlan` decide o que vai no `hello`:
//!   código do usuário, token do cofre (só para o host pareado) ou nada.
//!
//! Nada aqui faz E/S, abre socket ou olha o relógio: tudo é função pura com
//! entrada explícita, testável no servidor Linux.

use crate::config::AppConfig;
use crate::protocol::{Auth, ErrorCode, Tool};
use crate::vault::StoredToken;

/// O que o `hello` vai levar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthPlan {
    /// Código `XXXX-XXXX` digitado pelo usuário nesta sessão.
    UsePairingCode(String),
    /// Token do cofre, liberado só porque o host é o mesmo do pareamento.
    UseToken(String),
    /// Nada para enviar: falta código ou o token não vale para este host.
    /// O cliente espera o usuário em vez de mandar segredo a um servidor novo.
    NeedPairing {
        /// `true` quando existe token guardado mas o host mudou: a tela avisa
        /// "este computador foi pareado com outro servidor" em vez de fingir
        /// que é a primeira execução.
        host_changed: bool,
    },
}

/// Decide o que o `hello` leva.
///
/// `code` é o código que o usuário acabou de digitar (ainda não normalizado
/// aqui; a normalização é do `pairing`). `vaulted` é o que o cofre devolveu.
pub fn plan_auth(
    config: &AppConfig,
    vaulted: Option<&StoredToken>,
    code: Option<&str>,
) -> AuthPlan {
    if let Some(code) = code {
        return AuthPlan::UsePairingCode(code.to_owned());
    }
    let Some(stored) = vaulted else {
        return AuthPlan::NeedPairing {
            host_changed: false,
        };
    };
    let host = match crate::config::server_host_of(&config.server_url) {
        Some(host) => host,
        None => return AuthPlan::NeedPairing { host_changed: true },
    };
    if config.tokens_allowed_for(&config.server_url) && stored.is_for_host(&host) {
        AuthPlan::UseToken(stored.token().expose().to_owned())
    } else {
        // Existe token, mas para outro host: não sai daqui.
        AuthPlan::NeedPairing { host_changed: true }
    }
}

/// Converte o plano no `Auth` do protocolo (o único lugar que monta segredo).
pub fn to_auth(plan: &AuthPlan) -> Option<Auth> {
    match plan {
        AuthPlan::UsePairingCode(code) => Some(Auth::PairingCode(crate::vault::SecretString::new(
            code.clone(),
        ))),
        AuthPlan::UseToken(token) => {
            Some(Auth::Token(crate::vault::SecretString::new(token.clone())))
        }
        AuthPlan::NeedPairing { .. } => None,
    }
}

/// Estado do efeito de um request no momento em que a pausa chegou.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// Nada foi tocado no computador (a ação nem começou).
    NotStarted,
    /// A ação já pode ter acontecido (arquivo gravado, app aberto).
    Started,
}

/// Resposta a dar quando a pausa cancela um request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PauseVerdict {
    /// Erro `paused`: nada aconteceu, é seguro repetir depois de retomar.
    Refuse,
    /// `ok` com `applied = true`: o efeito pode ter acontecido; repetir é
    /// arriscado, então a resposta diz exatamente isso.
    AppliedThenPaused,
}

/// Decide a resposta de pausa a partir do estado do efeito.
///
/// Ferramentas que só LEEM nunca precisam deste caso especial: `app_list`,
/// `file_read` e `file_list` não mudam nada e voltam como `paused` comum.
pub fn pause_verdict(tool: Tool, effect: Effect) -> PauseVerdict {
    match (tool, effect) {
        (_, Effect::NotStarted) => PauseVerdict::Refuse,
        // Só ferramentas que mudam o computador têm o caso "aplicado".
        (
            Tool::FileWrite
            | Tool::FileMove
            | Tool::FileMkdir
            | Tool::FileDelete
            | Tool::Terminal
            | Tool::AppOpen
            | Tool::AppClose
            | Tool::BrowserClick
            | Tool::BrowserType
            | Tool::BrowserNavigate
            | Tool::BrowserOpen
            | Tool::BrowserClose,
            Effect::Started,
        ) => PauseVerdict::AppliedThenPaused,
        (
            Tool::AppList
            | Tool::FileRead
            | Tool::FileList
            | Tool::BrowserTabs
            | Tool::BrowserRead
            | Tool::BrowserScroll
            | Tool::BrowserScreenshot
            | Tool::WebFetch,
            Effect::Started,
        ) => PauseVerdict::Refuse,
    }
}

/// Campos do `result` quando o efeito pode ter acontecido.
pub fn applied_result(tool: Tool, target: Option<&str>) -> serde_json::Value {
    serde_json::json!({
        "applied": true,
        "paused_after": true,
        "may_have_happened": true,
        "tool": tool.as_str(),
        "target": target,
    })
}

/// Código de erro correspondente ao veredito `Refuse`.
pub fn refuse_code() -> ErrorCode {
    ErrorCode::Paused
}

/// Texto curto da resposta `Refuse` (o mesmo que já existe no protocolo).
pub fn refuse_message() -> &'static str {
    "o Cortex Desktop está pausado"
}

/// Texto curto da resposta `AppliedThenPaused`: diz o que aconteceu de verdade.
pub fn applied_message() -> &'static str {
    "a acao foi executada e o app foi pausado em seguida; nao repetir"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::{SecretString, StoredToken};

    fn config(url: &str, host: &str) -> AppConfig {
        AppConfig {
            server_url: url.into(),
            server_host: host.into(),
            ..AppConfig::default()
        }
    }

    #[test]
    fn pairing_code_wins_over_vault() {
        let cfg = config("wss://cortex.exemplo.com/d", "cortex.exemplo.com");
        let stored = StoredToken::new("cortex.exemplo.com", SecretString::new("tok"));
        assert_eq!(
            plan_auth(&cfg, Some(&stored), Some("ABCD-2345")),
            AuthPlan::UsePairingCode("ABCD-2345".into())
        );
    }

    #[test]
    fn token_is_used_only_for_the_paired_host() {
        let cfg = config("wss://cortex.exemplo.com/d", "cortex.exemplo.com");
        let stored = StoredToken::new("cortex.exemplo.com", SecretString::new("tok"));
        assert_eq!(
            plan_auth(&cfg, Some(&stored), None),
            AuthPlan::UseToken("tok".into())
        );
    }

    #[test]
    fn token_for_another_host_is_never_sent() {
        let cfg = config("wss://evil.com/d", "cortex.exemplo.com");
        let stored = StoredToken::new("cortex.exemplo.com", SecretString::new("tok"));
        assert_eq!(
            plan_auth(&cfg, Some(&stored), None),
            AuthPlan::NeedPairing { host_changed: true }
        );
    }

    #[test]
    fn first_run_asks_for_a_code_without_alarm() {
        let cfg = config("wss://cortex.exemplo.com/d", "");
        assert_eq!(
            plan_auth(&cfg, None, None),
            AuthPlan::NeedPairing {
                host_changed: false
            }
        );
    }

    #[test]
    fn no_secret_means_no_auth_frame() {
        assert!(to_auth(&AuthPlan::NeedPairing {
            host_changed: false
        })
        .is_none());
        assert!(matches!(
            to_auth(&AuthPlan::UseToken("tok".into())),
            Some(Auth::Token(_))
        ));
        assert!(matches!(
            to_auth(&AuthPlan::UsePairingCode("ABCD-2345".into())),
            Some(Auth::PairingCode(_))
        ));
    }

    #[test]
    fn regression_m7_write_that_already_happened_is_not_reported_as_cancelled() {
        // O caso do achado: a escrita já gravou e a pausa cancelou a tarefa.
        assert_eq!(
            pause_verdict(Tool::FileWrite, Effect::Started),
            PauseVerdict::AppliedThenPaused
        );
        assert_eq!(
            pause_verdict(Tool::AppOpen, Effect::Started),
            PauseVerdict::AppliedThenPaused
        );
        assert_eq!(
            pause_verdict(Tool::AppClose, Effect::Started),
            PauseVerdict::AppliedThenPaused
        );
    }

    #[test]
    fn regression_m7_write_that_did_not_start_is_a_plain_pause() {
        assert_eq!(
            pause_verdict(Tool::FileWrite, Effect::NotStarted),
            PauseVerdict::Refuse
        );
        assert_eq!(refuse_code(), ErrorCode::Paused);
    }

    #[test]
    fn regression_m7_read_only_tools_never_claim_to_have_applied() {
        for tool in [Tool::AppList, Tool::FileRead, Tool::FileList] {
            assert_eq!(
                pause_verdict(tool, Effect::Started),
                PauseVerdict::Refuse,
                "{tool} não muda nada, não pode dizer 'aplicado'"
            );
        }
    }

    #[test]
    fn applied_result_says_exactly_what_happened() {
        let v = applied_result(Tool::FileWrite, Some("/Users/ana/a.txt"));
        assert_eq!(v["applied"], true);
        assert_eq!(v["paused_after"], true);
        assert_eq!(v["may_have_happened"], true);
        assert_eq!(v["tool"], "file_write");
        assert!(!applied_message().is_empty());
    }
}
