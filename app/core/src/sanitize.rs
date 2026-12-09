//! Texto vindo do servidor que vai para a tela ou para o log.
//!
//! Módulo separado para o patch de `protocol.rs` poder ser pequeno: o
//! `protocol.rs` do rascunho já está escrito e enorme, e reescrevê-lo inteiro
//! aqui só aumentava a chance de erro de digitação. O patch em
//! `protocolo-patch.md` troca cinco pontos de `protocol.rs` para chamar as
//! funções daqui.
//!
//! Regra (revisão de segurança A-3): rótulo de quem pediu, mensagem de erro,
//! nome de ferramenta e código de erro vêm do servidor. Quebra de linha,
//! caractere de controle e marca de direção de texto são trocados por espaço
//! ANTES de qualquer uso; nome de ferramenta e código de erro têm formato
//! fechado e são recusados fora dele.

use crate::log::is_invisible_control;

/// Deixa um texto vindo do servidor em uma linha visível e curta.
///
/// Quebra de linha, caractere de controle e marca de direção de texto viram
/// espaço, e o resultado é cortado em `max` caracteres.
pub fn sanitize_label(text: &str, max: usize) -> String {
    text.chars()
        .take(max)
        .map(|c| if is_invisible_control(c) { ' ' } else { c })
        .collect()
}

/// Nome de ferramenta ou código de erro em formato fechado (`[A-Za-z0-9_-]`).
pub fn valid_short_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_loses_control_and_direction_chars() {
        let out = sanitize_label("ana\u{202E}ide\u{0007}manda\nlinha2", 80);
        assert!(!out.contains('\u{202E}'));
        assert!(!out.contains('\u{0007}'));
        assert!(!out.contains('\n'));
        assert_eq!(out, "ana ide manda linha2");
    }

    #[test]
    fn label_is_truncated_by_chars_not_bytes() {
        let out = sanitize_label("açãoção", 3);
        assert_eq!(out, "açã");
    }

    #[test]
    fn short_name_rejects_space_dot_and_empty() {
        assert!(valid_short_name("file_read"));
        assert!(valid_short_name("app-close"));
        assert!(!valid_short_name(""));
        assert!(!valid_short_name("file read"));
        assert!(!valid_short_name("../etc"));
        assert!(!valid_short_name(&"a".repeat(65)));
    }
}
