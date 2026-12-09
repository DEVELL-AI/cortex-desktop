//! Decisões puras sobre o fim de uma conexão: o que fazer depois de um `error`
//! do servidor ou de um código de fechamento WebSocket.
//!
//! Nada aqui faz E/S; o cliente aplica a decisão (apagar token, esperar, parar).

use std::time::Duration;

use crate::protocol::close_code;

/// O que o cliente deve fazer em seguida.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Disposition {
    /// Reconectar com a espera crescente normal.
    Retry,
    /// Reconectar só depois do tempo que o servidor pediu.
    RetryAfter(Duration),
    /// Token recusado ou revogado: apagar do cofre e voltar ao pareamento.
    ClearTokenAndPair,
    /// Código de pareamento errado ou vencido: pedir um novo código ao usuário.
    NeedsNewPairingCode,
    /// Versão do protocolo incompatível: o usuário precisa atualizar o app.
    UpdateRequired,
    /// Outra conexão do mesmo dispositivo assumiu: parar sem reconectar.
    Stop,
}

/// Espera máxima que aceitamos do servidor em `retry_after_s`.
const MAX_RETRY_AFTER_S: u64 = 3600;

/// Pareamento recusado: o código estava errado ou venceu.
/// A lista espelha a seção 11 do `PROTOCOL.md` e o que o servidor do plugin envia.
/// `pairing_used`, `pairing_locked`, `device_mismatch` e `capacity` entram aqui
/// porque, do lado do app, o que resolve é pedir um código NOVO: insistir com o
/// mesmo código só queima tentativa.
pub fn is_pairing_rejection(code: &str) -> bool {
    matches!(
        code,
        "pairing_invalid"
            | "pairing_expired"
            | "pairing_used"
            | "pairing_locked"
            | "device_mismatch"
            | "capacity"
    )
}

/// Token recusado: apaga do cofre e volta ao pareamento.
pub fn is_token_rejection(code: &str) -> bool {
    matches!(code, "token_invalid" | "token_revoked" | "revoked")
}

/// Classifica um `error` recebido do servidor.
///
/// `sent_pairing` diz o que ESTA tentativa levou no `hello` (código ou token).
/// Antes daqui a regra era interpretar qualquer `pairing_*` como "peça código
/// novo", mesmo quando a tentativa levava token; agora um `error` de token vence
/// sempre, e um `error` de pareamento só vale se de fato mandamos código.
pub fn classify_server_error(
    code: &str,
    sent_pairing: bool,
    retry_after_s: Option<u64>,
) -> Disposition {
    if is_token_rejection(code) {
        return Disposition::ClearTokenAndPair;
    }
    if is_pairing_rejection(code) {
        return if sent_pairing {
            Disposition::NeedsNewPairingCode
        } else {
            // O servidor reclamou de pareamento numa tentativa com token: o estado
            // local está fora de sincronia, então descarta o token e pareia de novo.
            Disposition::ClearTokenAndPair
        };
    }
    match code {
        "rate_limited" => {
            if sent_pairing {
                // Insistir com código de pareamento só piora o bloqueio.
                Disposition::NeedsNewPairingCode
            } else {
                let secs = retry_after_s.unwrap_or(60).clamp(1, MAX_RETRY_AFTER_S);
                Disposition::RetryAfter(Duration::from_secs(secs))
            }
        }
        "unsupported_version" => Disposition::UpdateRequired,
        "replaced" => Disposition::Stop,
        _ => Disposition::Retry,
    }
}

/// Classifica o código de fechamento WebSocket (quando não veio um `error` antes).
pub fn classify_close_code(code: u16, sent_pairing: bool) -> Disposition {
    match code {
        close_code::REVOKED => Disposition::ClearTokenAndPair,
        close_code::AUTH_REFUSED => {
            if sent_pairing {
                Disposition::NeedsNewPairingCode
            } else {
                Disposition::ClearTokenAndPair
            }
        }
        close_code::UNSUPPORTED_VERSION => Disposition::UpdateRequired,
        close_code::REPLACED => Disposition::Stop,
        close_code::RATE_LIMITED => {
            if sent_pairing {
                Disposition::NeedsNewPairingCode
            } else {
                Disposition::RetryAfter(Duration::from_secs(60))
            }
        }
        // 1000, 1009, 4400, 4408 e qualquer outro: tenta de novo com backoff.
        _ => Disposition::Retry,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_problems_clear_the_token() {
        for code in ["token_invalid", "token_revoked", "revoked"] {
            assert_eq!(
                classify_server_error(code, false, None),
                Disposition::ClearTokenAndPair
            );
        }
    }

    #[test]
    fn token_problem_wins_over_pairing_hint() {
        // Mesmo se a tentativa era de pareamento, um erro de token manda apagar o cofre
        // só quando havia token; aqui o app nem mandou token, então não apaga nada de válido.
        assert_eq!(
            classify_server_error("token_invalid", true, None),
            Disposition::ClearTokenAndPair
        );
    }

    #[test]
    fn pairing_problems_ask_for_a_new_code() {
        for code in ["pairing_invalid", "pairing_expired"] {
            assert_eq!(
                classify_server_error(code, true, None),
                Disposition::NeedsNewPairingCode
            );
        }
    }

    #[test]
    fn pairing_list_from_protocol_section_11_asks_for_a_new_code() {
        // Códigos que o servidor do plugin pode devolver e que exigem código novo.
        for code in [
            "pairing_used",
            "pairing_locked",
            "device_mismatch",
            "capacity",
        ] {
            assert_eq!(
                classify_server_error(code, true, None),
                Disposition::NeedsNewPairingCode,
                "{code}"
            );
        }
    }

    #[test]
    fn pairing_error_while_using_token_resyncs_the_vault() {
        // Antes: caía em Retry e o laço repetia o mesmo token para sempre.
        for code in [
            "pairing_invalid",
            "pairing_expired",
            "pairing_used",
            "pairing_locked",
            "device_mismatch",
            "capacity",
        ] {
            assert_eq!(
                classify_server_error(code, false, None),
                Disposition::ClearTokenAndPair,
                "{code}"
            );
        }
    }

    #[test]
    fn rate_limit_respects_retry_after_but_not_while_pairing() {
        assert_eq!(
            classify_server_error("rate_limited", false, Some(30)),
            Disposition::RetryAfter(Duration::from_secs(30))
        );
        assert_eq!(
            classify_server_error("rate_limited", false, None),
            Disposition::RetryAfter(Duration::from_secs(60))
        );
        assert_eq!(
            classify_server_error("rate_limited", false, Some(10_000_000)),
            Disposition::RetryAfter(Duration::from_secs(3600))
        );
        assert_eq!(
            classify_server_error("rate_limited", false, Some(0)),
            Disposition::RetryAfter(Duration::from_secs(1))
        );
        assert_eq!(
            classify_server_error("rate_limited", true, Some(30)),
            Disposition::NeedsNewPairingCode
        );
    }

    #[test]
    fn version_and_replaced_do_not_loop() {
        assert_eq!(
            classify_server_error("unsupported_version", false, None),
            Disposition::UpdateRequired
        );
        assert_eq!(
            classify_server_error("replaced", false, None),
            Disposition::Stop
        );
    }

    #[test]
    fn unknown_errors_retry_with_backoff() {
        assert_eq!(
            classify_server_error("internal", false, None),
            Disposition::Retry
        );
        assert_eq!(
            classify_server_error("algo_novo", false, None),
            Disposition::Retry
        );
        assert_eq!(
            classify_server_error("hello_timeout", false, None),
            Disposition::Retry
        );
    }

    #[test]
    fn close_codes_map_to_dispositions() {
        assert_eq!(
            classify_close_code(4001, false),
            Disposition::ClearTokenAndPair
        );
        assert_eq!(
            classify_close_code(4401, true),
            Disposition::NeedsNewPairingCode
        );
        assert_eq!(
            classify_close_code(4401, false),
            Disposition::ClearTokenAndPair
        );
        assert_eq!(
            classify_close_code(4409, false),
            Disposition::UpdateRequired
        );
        assert_eq!(classify_close_code(4009, false), Disposition::Stop);
        assert_eq!(
            classify_close_code(4429, false),
            Disposition::RetryAfter(Duration::from_secs(60))
        );
        assert_eq!(
            classify_close_code(4429, true),
            Disposition::NeedsNewPairingCode
        );
        for code in [1000u16, 1009, 4400, 4408, 1006, 4999] {
            assert_eq!(
                classify_close_code(code, false),
                Disposition::Retry,
                "{code}"
            );
        }
    }
}
