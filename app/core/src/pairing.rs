//! Código de pareamento digitado pelo usuário.
//!
//! O código nasce no dashboard do Cortex (sessão logada) e tem o formato
//! `XXXX-XXXX`, alfabeto `A-Z` sem `I` e `O` mais `2-9` (32 símbolos), uso
//! único, válido por 10 minutos. Aqui só normalizamos o que o usuário digitou,
//! para a UI avisar de erro de digitação antes de ir à rede. A validação de
//! verdade (validade, tentativas) é do servidor.

use thiserror::Error;

/// Tamanho do código sem o hífen.
const CODE_LEN: usize = 8;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PairingError {
    #[error("o código precisa ter 8 caracteres (formato XXXX-XXXX)")]
    WrongLength,
    #[error("o código tem caractere inválido: '{0}'")]
    InvalidChar(char),
}

fn is_code_symbol(c: char) -> bool {
    matches!(c, 'A'..='Z' if c != 'I' && c != 'O') || matches!(c, '2'..='9')
}

/// Normaliza a entrada do usuário para `XXXX-XXXX` em maiúsculas.
///
/// Ignora espaços e hifens digitados (inclusive o hífen de ao colar).
/// Não "corrige" `0`, `1`, `I`, `O`: eles não existem no alfabeto e viram erro.
pub fn normalize_code(input: &str) -> Result<String, PairingError> {
    let cleaned: Vec<char> = input
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .flat_map(|c| c.to_uppercase())
        .collect();
    if cleaned.len() != CODE_LEN {
        return Err(PairingError::WrongLength);
    }
    if let Some(bad) = cleaned.iter().find(|c| !is_code_symbol(**c)) {
        return Err(PairingError::InvalidChar(*bad));
    }
    let first: String = cleaned[..4].iter().collect();
    let second: String = cleaned[4..].iter().collect();
    Ok(format!("{first}-{second}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_canonical_code() {
        assert_eq!(normalize_code("ABCD-2345").unwrap(), "ABCD-2345");
    }

    #[test]
    fn accepts_lowercase_spaces_and_missing_hyphen() {
        assert_eq!(normalize_code("  abcd 2345 ").unwrap(), "ABCD-2345");
        assert_eq!(normalize_code("abcd2345").unwrap(), "ABCD-2345");
    }

    #[test]
    fn rejects_wrong_length() {
        assert_eq!(normalize_code("ABC-123"), Err(PairingError::WrongLength));
        assert_eq!(normalize_code("ABCD-23456"), Err(PairingError::WrongLength));
        assert_eq!(normalize_code(""), Err(PairingError::WrongLength));
    }

    #[test]
    fn rejects_ambiguous_symbols() {
        assert_eq!(
            normalize_code("ABCD-2I45"),
            Err(PairingError::InvalidChar('I'))
        );
        assert_eq!(
            normalize_code("ABCD-2O45"),
            Err(PairingError::InvalidChar('O'))
        );
        assert_eq!(
            normalize_code("ABCD-2045"),
            Err(PairingError::InvalidChar('0'))
        );
        assert_eq!(
            normalize_code("ABCD-2145"),
            Err(PairingError::InvalidChar('1'))
        );
    }

    #[test]
    fn rejects_punctuation_and_non_ascii() {
        assert_eq!(
            normalize_code("ABCD-23@5"),
            Err(PairingError::InvalidChar('@'))
        );
        assert!(normalize_code("ABCD-23Ç5").is_err());
    }
}
