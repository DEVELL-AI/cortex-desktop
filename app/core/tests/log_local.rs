//! Testes de integração do LOG LOCAL: o que entra, o que nunca entra e o que é
//! descartado como segredo.
//!
//! Cobre:
//! - token, senha e `Authorization` nunca aparecem no arquivo;
//! - palavra longa (típica de token/hash) é mascarada na mensagem livre;
//! - quebra de linha da mensagem não forja linha nova no log;
//! - o alvo (caminho) aparece na linha de auditoria, curto ou longo, e o
//!   conteúdo do arquivo nunca;
//! - rotação por tamanho mantém no máximo N arquivos e o `tail` devolve as
//!   últimas linhas em ordem.

use std::fs;

use cortex_desktop_core::log::{redact, redact_target, Level, LocalLog};

use tempfile::TempDir;

fn log_in(dir: &TempDir, max_bytes: usize, keep: usize) -> LocalLog {
    LocalLog::new(
        dir.path().join("cortex-desktop.log"),
        max_bytes as u64,
        keep,
    )
}

#[test]
fn secrets_never_reach_the_file() {
    let dir = TempDir::new().unwrap();
    let log = log_in(&dir, 1_000_000, 2);
    log.append(Level::Info, "login token=abc123def ok").unwrap();
    log.append(Level::Info, r#"{"password":"hunter2","x":1}"#)
        .unwrap();
    log.append(Level::Info, "Authorization: Bearer abc.def.ghi")
        .unwrap();
    log.append(Level::Info, "codigo=ABCD-2345").unwrap();

    let text = fs::read_to_string(log.path()).unwrap();
    assert!(!text.contains("abc123def"));
    assert!(!text.contains("hunter2"));
    assert!(!text.contains("abc.def.ghi"));
    assert!(!text.contains("ABCD-2345"));
}

#[test]
fn long_words_are_masked_in_free_message() {
    let token = "a".repeat(43);
    assert!(!redact(&format!("enviando {token} agora")).contains(&token));
    // Palavra curta continua aparecendo (o log precisa ser útil).
    assert!(redact("abrindo Notes").contains("Notes"));
}

#[test]
fn newlines_cannot_forge_log_lines() {
    let dir = TempDir::new().unwrap();
    let log = log_in(&dir, 1_000_000, 2);
    log.append(
        Level::Warn,
        "primeira linha\n2024-01-01 00:00:00 INFO linha falsa",
    )
    .unwrap();
    let text = fs::read_to_string(log.path()).unwrap();
    assert_eq!(text.lines().count(), 1, "quebra de linha virou espaço");
}

#[test]
fn audit_line_keeps_short_target_and_tool() {
    // Contrato do log de auditoria: ferramenta, solicitante e resultado ficam
    // legíveis; o conteúdo do arquivo nunca entra na linha.
    let dir = TempDir::new().unwrap();
    let log = log_in(&dir, 1_000_000, 2);
    let target = "/Users/ana/nota.txt";
    log.append(
        Level::Info,
        &format!("request id=m1a tool=file_read target={target} requester=Cortex result=ok"),
    )
    .unwrap();
    let text = fs::read_to_string(log.path()).unwrap();
    assert!(text.contains("tool=file_read"));
    assert!(text.contains("requester=Cortex"));
    assert!(text.contains(target));
    assert!(!text.contains("CONTEUDO"));
}

#[test]
fn long_path_stays_readable_in_audit_line() {
    // Defeito corrigido nesta rodada: caminho de mais de 32 caracteres virava
    // `[redigido]` e a linha de auditoria perdia o alvo. Agora o alvo entra por
    // `append_field` e aparece inteiro, mesmo comprido.
    let path = "/Users/ana/Downloads/relatorio-trimestral-2024-completo.xlsx";
    assert!(path.len() > 32);
    let dir = TempDir::new().unwrap();
    let log = log_in(&dir, 1_000_000, 2);
    log.append_field(Level::Warn, &format!("target={path}"))
        .unwrap();
    let text = fs::read_to_string(log.path()).unwrap();
    assert!(text.contains(path), "o alvo da ação sumiu do log: {text}");
    // A mensagem livre continua estrita, de propósito.
    assert!(!redact(&format!("target={path}")).contains(path));
    assert_eq!(redact_target(path), path);
}

#[test]
fn known_field_mode_still_masks_secrets() {
    // Preservar campo conhecido não abre porta para token: segredo explícito
    // continua mascarado nos dois modos.
    assert!(!redact_target("token=abc123def").contains("abc123def"));
    assert!(!redact_target("Authorization: Bearer abc.def").contains("abc.def"));
}

#[test]
fn rotation_keeps_bounded_number_of_files() {
    let dir = TempDir::new().unwrap();
    let log = log_in(&dir, 400, 2);
    for i in 0..200 {
        log.append(
            Level::Info,
            &format!("linha numero {i} com algum texto para encher"),
        )
        .unwrap();
    }
    let files = fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .count();
    assert!(
        files <= 3,
        "no maximo o atual e duas rotacoes, veio {files}"
    );
}

#[test]
fn tail_returns_last_lines_in_order() {
    let dir = TempDir::new().unwrap();
    let log = log_in(&dir, 1_000_000, 1);
    for i in 0..5 {
        log.append(Level::Info, &format!("linha {i}")).unwrap();
    }
    let tail = log.tail(3).unwrap();
    assert_eq!(tail.len(), 3);
    assert!(tail[0].contains("linha 2"));
    assert!(tail[2].contains("linha 4"));
}

#[test]
fn missing_file_has_empty_tail() {
    let dir = TempDir::new().unwrap();
    let log = log_in(&dir, 1_000, 1);
    assert!(log.tail(10).unwrap().is_empty());
}
