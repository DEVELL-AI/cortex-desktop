//! Testes de regressão da revisão de segurança rodada 1 (achados do app).
//!
//! Um teste por falha, com o número do achado no nome, para a revisão 2 poder
//! conferir achado por achado. Ficam em `core/tests/` porque exercitam só a API
//! pública de `cortex_desktop_core`, sem Tauri e sem rede: rodam no servidor
//! Linux.
//!
//! Cobre:
//! - A-1: servidor só com host público por nome; token preso ao host pareado;
//! - A-2: lista de negação por padrão (`chave.pem`, `credentials.json`,
//!   `.pgpass`, `Keychains`) sem negar documento normal do usuário;
//! - A-3: rótulo e mensagem vindos do servidor não podem forjar nem reordenar
//!   linha de log, e o log cresce seguro contra caractere invisível;
//! - M-7: resposta de pausa não diz "cancelado" quando a ação pode ter sido
//!   feita.
//!
//! Os testes de `A-3` que dependem de `protocol::sanitize_label` ficam no fim,
//! marcados, porque dependem do patch de `protocolo-patch.md` (o módulo
//! `sanitize` já existe; falta o `parse_inbound` chamar as funções dele). Se o
//! patch ainda não foi aplicado, esses testes falham de propósito: é a prova do
//! achado aberto, não um teste quebrado.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use cortex_desktop_core::apps::{AllowedApps, AppController, FakeApps};
use cortex_desktop_core::config::{validate_server_url, AppConfig, ConfigError};
use cortex_desktop_core::handlers::{ConfirmRequest, Confirmer, Dispatcher, DispatcherOptions};
use cortex_desktop_core::log::{redact_target, Level, LocalLog};
use cortex_desktop_core::pause::PauseState;
use cortex_desktop_core::permissions::{
    path_looks_sensitive, Access, FolderPermissions, PermissionError,
};
use cortex_desktop_core::vault::{SecretString, StoredToken};
use serde_json::json;
use tempfile::TempDir;

// ---------------------------------------------------------------------------
// A-1: servidor e token
// ---------------------------------------------------------------------------

#[test]
fn regression_a1_only_public_dns_name_is_accepted() {
    assert!(validate_server_url("wss://cortex.exemplo.com/desktop").is_ok());
    for url in [
        "wss://127.0.0.1:8443/desktop",
        "wss://169.254.169.254/latest/meta-data",
        "wss://192.168.0.10/desktop",
        "wss://10.1.1.1/desktop",
        "wss://[::1]/desktop",
        "wss://[fe80::1]/desktop",
        "wss://93.184.216.34/desktop",
        "http://cortex.exemplo.com/desktop",
        "wss://",
        "wss://user:senha@cortex.exemplo.com/desktop",
    ] {
        assert!(
            validate_server_url(url).is_err(),
            "{url} precisava ser recusado"
        );
    }
    // A faixa privada é recusada com erro próprio, para a tela explicar o motivo.
    assert!(matches!(
        validate_server_url("wss://10.0.0.5/desktop"),
        Err(ConfigError::PrivateOrLocalServer)
    ));
}

#[test]
fn regression_a1_token_never_follows_a_new_host() {
    let mut cfg = AppConfig {
        server_url: "wss://cortex.exemplo.com/desktop".into(),
        ..AppConfig::default()
    };
    cfg.bind_server_host();
    let stored = StoredToken::new("cortex.exemplo.com", SecretString::new("tok"));

    assert!(stored.is_for_host("cortex.exemplo.com"));
    assert!(cfg.tokens_allowed_for("wss://cortex.exemplo.com/desktop"));

    // Servidor trocado depois do pareamento: o token não pode ir junto.
    assert!(!stored.is_for_host("atacante.example"));
    assert!(!cfg.tokens_allowed_for("wss://atacante.example/desktop"));
    assert!(!cfg.tokens_allowed_for("wss://cortex.exemplo.com.atacante.example/desktop"));
}

#[test]
fn regression_a1_vault_keeps_token_tied_to_host() {
    let stored = StoredToken::new("Cortex.Exemplo.com", SecretString::new("tok-abc"));
    let raw = stored.to_storage();
    let back = StoredToken::from_storage(&raw).unwrap();
    assert_eq!(back.host(), "cortex.exemplo.com");
    assert!(back.is_for_host("cortex.exemplo.com"));
    assert!(!back.is_for_host("outro.example"));

    // Token de versão anterior (sem host) nunca casa: pede pareamento.
    let antigo = StoredToken::from_storage("token-solto").unwrap();
    assert!(!antigo.is_for_host("cortex.exemplo.com"));
}

// ---------------------------------------------------------------------------
// A-2: lista de negação por padrão
// ---------------------------------------------------------------------------

fn perms_with_temp_root() -> (FolderPermissions, PathBuf, TempDir) {
    let dir = TempDir::new().unwrap();
    let mut perms = FolderPermissions::new();
    let root = perms.add_folder(dir.path()).unwrap();
    (perms, root, dir)
}

#[test]
fn regression_a2_private_key_and_credentials_names_are_denied() {
    let (perms, root, _g) = perms_with_temp_root();
    for nome in [
        "chave.pem",
        "minha-chave.PEM",
        "server.key",
        "cert.p12",
        "store.pfx",
        "credentials.json",
        "credentials-prod.json",
        ".pgpass",
        ".git-credentials",
        "service-account.json",
        "secrets.yaml",
        "app.env",
        ".env.local",
        "banco.kdbx",
    ] {
        fs::write(root.join(nome), "x").unwrap();
        assert_eq!(
            perms.resolve(&root.join(nome), Access::Read),
            Err(PermissionError::Sensitive),
            "{nome} devia ser recusado pela leitura"
        );
    }
}

#[test]
fn regression_a2_keychains_inside_released_folder_is_denied() {
    let (perms, root, _g) = perms_with_temp_root();
    // Cenário do macOS: o usuário libera ~/Library e a pasta Keychains vem junto.
    let keychains = root.join("Keychains");
    fs::create_dir_all(&keychains).unwrap();
    fs::write(keychains.join("login.keychain-db"), "x").unwrap();
    assert_eq!(
        perms.resolve(&keychains.join("login.keychain-db"), Access::Read),
        Err(PermissionError::Sensitive)
    );
    let mut novo = FolderPermissions::new();
    assert_eq!(novo.add_folder(&keychains), Err(PermissionError::Sensitive));
}

#[test]
fn regression_a2_deny_list_does_not_break_normal_documents() {
    let (perms, root, _g) = perms_with_temp_root();
    for nome in [
        "chaves-do-imovel.docx",
        "keys.txt",
        "keynote-2026.pdf",
        "checklist.md",
        "planilha.xlsx",
        "secretsanta.docx",
    ] {
        fs::write(root.join(nome), "x").unwrap();
        assert!(
            perms.resolve(&root.join(nome), Access::Read).is_ok(),
            "{nome} é documento normal e devia passar"
        );
    }
}

#[test]
fn regression_a2_path_that_looks_sensitive_is_flagged_for_confirmation() {
    assert!(path_looks_sensitive(Path::new(
        "/Users/ana/projeto/keys/planilha.csv"
    )));
    assert!(path_looks_sensitive(Path::new("/Users/ana/chave.pem")));
    assert!(!path_looks_sensitive(Path::new(
        "/Users/ana/Documentos/notas.md"
    )));
}

// ---------------------------------------------------------------------------
// A-3: log local não aceita controle nem marca de direção
// ---------------------------------------------------------------------------

#[test]
fn regression_a3_log_line_cannot_be_reordered_or_forged() {
    let dir = TempDir::new().unwrap();
    let log = LocalLog::new(dir.path().join("local.log"), 100_000, 1);

    // `target` com marca de direção: na tela o nome pareceria outro arquivo.
    log.append_field(
        Level::Info,
        "target=/tmp/relatorio\u{202E}txt.exe result=ok",
    )
    .unwrap();
    // `requester` com controle e quebra de linha: tentativa de forjar uma linha.
    log.append_field(
        Level::Warn,
        "requester=ana\u{0007}\n2026-01-01T00:00:00Z ERROR falso",
    )
    .unwrap();

    let text = fs::read_to_string(log.path()).unwrap();
    for invisivel in ['\u{202E}', '\u{0007}', '\u{200B}', '\u{2066}'] {
        assert!(
            !text.contains(invisivel),
            "caractere invisível {invisivel:?} chegou ao arquivo"
        );
    }
    // A linha forjada não existe: as duas chamadas viraram no máximo duas
    // linhas e nenhuma delas COMEÇA com o texto injetado. O controle virou
    // espaço, então o conteúdo ficou preso dentro da linha do campo, em vez de
    // abrir uma entrada nova no log.
    assert_eq!(text.lines().count(), 2, "log tem linha forjada: {text:?}");
    for linha in text.lines() {
        assert!(
            !linha.starts_with("2026-01-01T00:00:00Z ERROR"),
            "o servidor forjou uma entrada de log: {linha:?}"
        );
    }
}

#[test]
fn regression_a3_redact_target_still_masks_secrets() {
    // A limpeza de controle não pode afrouxar a redação de segredo.
    assert!(!redact_target("token=SEGREDO123abc").contains("SEGREDO123abc"));
    assert!(!redact_target("Authorization: Bearer abc.def").contains("abc.def"));
}

// ---------------------------------------------------------------------------
// M-7: pausa não pode dizer "cancelado" quando a ação já aconteceu
// ---------------------------------------------------------------------------

struct AlwaysYes;
impl Confirmer for AlwaysYes {
    fn confirm(&self, _r: &ConfirmRequest) -> bool {
        true
    }
}

fn dispatcher_bench() -> (Dispatcher, PathBuf, TempDir) {
    let root_dir = TempDir::new().unwrap();
    let log_dir = TempDir::new().unwrap();
    let mut perms = FolderPermissions::new();
    let root = perms.add_folder(root_dir.path()).unwrap();
    let apps = Arc::new(FakeApps::new(&["Notes"], &["Notes"]));
    let mut allowed = AllowedApps::new();
    allowed.add("Notes");
    let controller: Arc<dyn AppController> = apps;
    let log = Arc::new(LocalLog::new(
        log_dir.path().join("local.log"),
        1_000_000,
        1,
    ));
    let dispatcher = Dispatcher::new(
        Arc::new(RwLock::new(perms)),
        Arc::new(RwLock::new(allowed)),
        controller,
        Arc::new(AlwaysYes),
        PauseState::new(false),
        log,
        DispatcherOptions::default(),
    );
    (dispatcher, root, root_dir)
}

#[test]
fn regression_m7_write_before_pause_is_reported_as_applied() {
    // Ordem real: o request chega ativo, a escrita acontece e só então a pausa
    // chega. O que o servidor NÃO pode receber é `ok=false/cancelled`, porque o
    // arquivo já existe e repetir a escrita muda o resultado.
    let (dispatcher, root, _g) = dispatcher_bench();
    let alvo = root.join("saida.txt");
    let req = cortex_desktop_core::protocol::IncomingRequest {
        id: "req-0001".into(),
        tool_name: "file_write".into(),
        params: json!({ "path": alvo.to_string_lossy(), "content": "oi", "mode": "overwrite" }),
        timeout_ms: 30_000,
        requester: Some("Cortex".into()),
    };
    let report = dispatcher.handle(&req);
    assert!(alvo.exists(), "a escrita devia ter acontecido");
    // A resposta do despachante é a de sucesso, não a de cancelamento.
    let frame = report.response_frame(&req.id);
    assert!(
        frame.contains("\"ok\":true"),
        "resposta não pode ser de erro: {frame}"
    );
    assert!(!frame.contains("cancelled"));

    // E a decisão pura que o cliente usa depois confirma a regra.
    use cortex_desktop_core::client_state_machine::{pause_verdict, Effect, PauseVerdict};
    use cortex_desktop_core::protocol::Tool;
    assert_eq!(
        pause_verdict(Tool::FileWrite, Effect::Started),
        PauseVerdict::AppliedThenPaused
    );
    assert_eq!(
        pause_verdict(Tool::FileWrite, Effect::NotStarted),
        PauseVerdict::Refuse
    );
}

// ---------------------------------------------------------------------------
// A-3, lado do protocolo: campos do servidor sanitizados na leitura
// ---------------------------------------------------------------------------

#[test]
fn regression_a3_protocol_sanitizes_requester_label() {
    use cortex_desktop_core::protocol::{parse_inbound, Inbound};
    let frame = json!({
        "v": 1, "id": "req-0001", "type": "request",
        "payload": {
            "tool": "app_list", "params": {},
            "requester": { "label": "ana\u{202E}\u{0007}desc\ntroca" }
        }
    })
    .to_string();
    match parse_inbound(&frame).unwrap() {
        Inbound::Request(r) => {
            let label = r.requester.unwrap();
            assert!(!label.contains('\u{202E}'));
            assert!(!label.contains('\u{0007}'));
            assert!(!label.contains('\n'));
        }
        outro => panic!("esperava request, veio {outro:?}"),
    }
}

#[test]
fn regression_a3_protocol_rejects_tool_name_with_odd_chars() {
    use cortex_desktop_core::protocol::{parse_inbound, ParseError};
    let frame = json!({
        "v": 1, "id": "req-0002", "type": "request",
        "payload": { "tool": "file_read\u{202E}", "params": {} }
    })
    .to_string();
    assert!(matches!(
        parse_inbound(&frame),
        Err(ParseError::BadPayload(_))
    ));
}
