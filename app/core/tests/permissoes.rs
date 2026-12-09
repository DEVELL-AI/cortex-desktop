//! Testes de integração das PERMISSÕES do Cortex Desktop (lado do app).
//!
//! Ficam em `core/tests/` de propósito: exercitam a API pública de
//! `cortex_desktop_core` (o que o shell Tauri chama), sem Tauri e sem rede.
//!
//! Cobre:
//! - pasta liberada: leitura e escrita dentro passam;
//! - `..` em qualquer posição é recusado antes de tocar no disco;
//! - caminho relativo é recusado;
//! - pasta não liberada (inclusive irmã com prefixo igual) devolve SEMPRE
//!   `permission_denied`, exista o arquivo ou não (não revela o que está fora);
//! - symlink para fora da pasta liberada é recusado (leitura e escrita);
//!   symlink pendente é recusado; symlink dentro da pasta pode ser lido mas
//!   nunca gravado;
//! - pastas e arquivos sensíveis (`.ssh`, `.env`, `id_rsa`) são recusados mesmo
//!   dentro de pasta liberada;
//! - Pausar bloqueia TUDO e não cria arquivo nenhum;
//! - arquivo grande: limite de 1 MiB (leitura e escrita) e limite negociado
//!   menor que o do servidor anuncia.

use std::fs;
use std::path::Path;
use std::sync::{Arc, RwLock};

use cortex_desktop_core::apps::{AllowedApps, AppController, FakeApps};
use cortex_desktop_core::handlers::{ConfirmRequest, Confirmer, Dispatcher, DispatcherOptions};
use cortex_desktop_core::log::LocalLog;
use cortex_desktop_core::pause::PauseState;
use cortex_desktop_core::permissions::{Access, FolderPermissions, PermissionError};
use cortex_desktop_core::protocol::{
    ErrorCode, IncomingRequest, Limits, ToolError, MAX_FILE_BYTES,
};

use serde_json::{json, Value};
use tempfile::TempDir;

// ---------------------------------------------------------------------------
// Bancada comum
// ---------------------------------------------------------------------------

/// Confirmador que sempre responde igual e guarda o que foi perguntado.
struct FixedConfirmer {
    answer: bool,
    seen: std::sync::Mutex<Vec<ConfirmRequest>>,
}

impl Confirmer for FixedConfirmer {
    fn confirm(&self, request: &ConfirmRequest) -> bool {
        self.seen
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(request.clone());
        self.answer
    }
}

struct Bench {
    dispatcher: Dispatcher,
    root: std::path::PathBuf,
    apps: Arc<FakeApps>,
    pause: PauseState,
    log: Arc<LocalLog>,
    confirmations: Arc<FixedConfirmer>,
    _root_dir: TempDir,
    _log_dir: TempDir,
}

fn bench() -> Bench {
    let root_dir = TempDir::new().unwrap();
    let log_dir = TempDir::new().unwrap();
    let mut perms = FolderPermissions::new();
    let root = perms.add_folder(root_dir.path()).unwrap();

    let apps = Arc::new(FakeApps::new(&["Notes", "Safari", "Terminal"], &["Safari"]));
    let mut allowed = AllowedApps::new();
    allowed.add("Notes");
    allowed.add("Safari");

    let confirmations = Arc::new(FixedConfirmer {
        answer: true,
        seen: std::sync::Mutex::new(Vec::new()),
    });
    let pause = PauseState::new(false);
    let log = Arc::new(LocalLog::new(log_dir.path().join("app.log"), 4_000_000, 2));

    let controller: Arc<dyn AppController> = apps.clone();
    let confirmer: Arc<dyn Confirmer> = confirmations.clone();
    let dispatcher = Dispatcher::new(
        Arc::new(RwLock::new(perms)),
        Arc::new(RwLock::new(allowed)),
        controller,
        confirmer,
        pause.clone(),
        log.clone(),
        DispatcherOptions::instant(),
    );

    Bench {
        dispatcher,
        root,
        apps,
        pause,
        log,
        confirmations,
        _root_dir: root_dir,
        _log_dir: log_dir,
    }
}

fn request(tool: &str, params: Value) -> IncomingRequest {
    IncomingRequest {
        id: "req-it-0001".into(),
        tool_name: tool.into(),
        params,
        timeout_ms: 30_000,
        requester: Some("Cortex".into()),
    }
}

fn call(b: &Bench, tool: &str, params: Value) -> Result<Value, ToolError> {
    b.dispatcher.handle(&request(tool, params)).outcome
}

/// Só o código do erro (o teste se importa com o contrato, não com o texto).
fn code(result: Result<Value, ToolError>) -> ErrorCode {
    match result {
        Ok(value) => panic!("esperava erro, veio {value:?}"),
        Err(error) => error.code,
    }
}

fn inside(b: &Bench, name: &str) -> String {
    b.root.join(name).to_string_lossy().into_owned()
}

// ---------------------------------------------------------------------------
// Pasta liberada e resolução de caminho
// ---------------------------------------------------------------------------

#[test]
fn allowed_folder_reads_and_writes_inside() {
    let b = bench();
    fs::write(b.root.join("nota.txt"), "conteudo").unwrap();

    let read = call(&b, "file_read", json!({ "path": inside(&b, "nota.txt") })).unwrap();
    assert_eq!(read["content"], "conteudo");

    let written = call(
        &b,
        "file_write",
        json!({ "path": inside(&b, "novo.txt"), "content": "abc" }),
    )
    .unwrap();
    assert_eq!(written["bytes_written"], 3);
    assert_eq!(fs::read_to_string(b.root.join("novo.txt")).unwrap(), "abc");
}

#[test]
fn relative_path_is_refused() {
    let b = bench();
    assert_eq!(
        code(call(&b, "file_read", json!({ "path": "nota.txt" }))),
        ErrorCode::InvalidParams
    );
    // E a camada de permissões, sozinha, diz "não absoluto".
    let perms = FolderPermissions::from_saved(vec![b.root.clone()]);
    assert_eq!(
        perms.resolve(Path::new("nota.txt"), Access::Read),
        Err(PermissionError::NotAbsolute)
    );
}

#[test]
fn parent_component_is_refused_even_when_it_lands_inside() {
    let b = bench();
    fs::create_dir(b.root.join("sub")).unwrap();
    fs::write(b.root.join("nota.txt"), "x").unwrap();

    // Sai e volta para dentro: ainda assim recusado (checagem léxica primeiro).
    let sneaky = format!("{}/sub/../nota.txt", b.root.display());
    assert_eq!(
        code(call(&b, "file_read", json!({ "path": sneaky }))),
        ErrorCode::PermissionDenied
    );

    // Tentativa de escapar da pasta liberada.
    let escape = format!("{}/../fora.txt", b.root.display());
    assert_eq!(
        code(call(&b, "file_read", json!({ "path": escape }))),
        ErrorCode::PermissionDenied
    );

    let perms = FolderPermissions::from_saved(vec![b.root.clone()]);
    assert_eq!(
        perms.resolve(
            &b.root.join("sub").join("..").join("nota.txt"),
            Access::Read
        ),
        Err(PermissionError::ParentComponent)
    );
}

#[test]
fn folder_not_released_is_denied_before_existence_is_known() {
    let b = bench();
    let outside = TempDir::new().unwrap();
    fs::write(outside.path().join("existe.txt"), "x").unwrap();

    let real = outside
        .path()
        .join("existe.txt")
        .to_string_lossy()
        .into_owned();
    let ghost = outside
        .path()
        .join("nao-existe.txt")
        .to_string_lossy()
        .into_owned();

    // Mesmo código para arquivo que existe e que não existe: nada vaza.
    assert_eq!(
        code(call(&b, "file_read", json!({ "path": real }))),
        ErrorCode::PermissionDenied
    );
    assert_eq!(
        code(call(&b, "file_read", json!({ "path": ghost }))),
        ErrorCode::PermissionDenied
    );

    // Escrever fora também é recusado e não cria nada.
    let target = outside
        .path()
        .join("criado.txt")
        .to_string_lossy()
        .into_owned();
    assert_eq!(
        code(call(
            &b,
            "file_write",
            json!({ "path": target, "content": "x" })
        )),
        ErrorCode::PermissionDenied
    );
    assert!(!outside.path().join("criado.txt").exists());
}

#[test]
fn sibling_folder_with_same_prefix_is_not_inside() {
    // pasta liberada X/pasta; X/pasta-irma NÃO pode casar por prefixo de texto.
    let base = TempDir::new().unwrap();
    let allowed = base.path().join("pasta");
    let sibling = base.path().join("pasta-irma");
    fs::create_dir(&allowed).unwrap();
    fs::create_dir(&sibling).unwrap();
    fs::write(sibling.join("s.txt"), "s").unwrap();

    let mut perms = FolderPermissions::new();
    perms.add_folder(&allowed).unwrap();
    assert_eq!(
        perms.resolve(&sibling.join("s.txt"), Access::Read),
        Err(PermissionError::OutsideAllowed)
    );
}

// ---------------------------------------------------------------------------
// Symlinks
// ---------------------------------------------------------------------------

#[cfg(unix)]
#[test]
fn symlink_pointing_outside_the_folder_is_denied() {
    use std::os::unix::fs::symlink;

    let b = bench();
    let outside = TempDir::new().unwrap();
    fs::write(outside.path().join("segredo.txt"), "s").unwrap();

    // Link para o arquivo de fora e link para a pasta de fora.
    symlink(outside.path().join("segredo.txt"), b.root.join("link.txt")).unwrap();
    symlink(outside.path(), b.root.join("atalho")).unwrap();

    assert_eq!(
        code(call(
            &b,
            "file_read",
            json!({ "path": inside(&b, "link.txt") })
        )),
        ErrorCode::PermissionDenied
    );
    assert_eq!(
        code(call(
            &b,
            "file_read",
            json!({ "path": inside(&b, "atalho/segredo.txt") })
        )),
        ErrorCode::PermissionDenied
    );
    // Gravar pelo link também é recusado e não altera o arquivo de fora.
    assert_eq!(
        code(call(
            &b,
            "file_write",
            json!({ "path": inside(&b, "link.txt"), "content": "y", "mode": "overwrite" })
        )),
        ErrorCode::PermissionDenied
    );
    assert_eq!(
        fs::read_to_string(outside.path().join("segredo.txt")).unwrap(),
        "s"
    );
}

#[cfg(unix)]
#[test]
fn dangling_symlink_is_refused_for_write() {
    use std::os::unix::fs::symlink;

    let dir = TempDir::new().unwrap();
    let mut perms = FolderPermissions::new();
    let root = perms.add_folder(dir.path()).unwrap();
    symlink(root.join("nao-existe"), root.join("pendente")).unwrap();
    assert_eq!(
        perms.resolve(&root.join("pendente"), Access::Write),
        Err(PermissionError::Symlink)
    );
}

#[cfg(unix)]
#[test]
fn symlink_inside_the_same_folder_is_readable_but_never_writable() {
    use std::os::unix::fs::symlink;

    let b = bench();
    fs::write(b.root.join("real.txt"), "r").unwrap();
    symlink(b.root.join("real.txt"), b.root.join("alias.txt")).unwrap();

    let read = call(&b, "file_read", json!({ "path": inside(&b, "alias.txt") })).unwrap();
    assert_eq!(read["content"], "r");

    // Escrita nunca atravessa o link, para não trocar o alvo por engano.
    assert_eq!(
        code(call(
            &b,
            "file_write",
            json!({ "path": inside(&b, "alias.txt"), "content": "z", "mode": "overwrite" })
        )),
        ErrorCode::PermissionDenied
    );
    assert_eq!(fs::read_to_string(b.root.join("real.txt")).unwrap(), "r");
}

// ---------------------------------------------------------------------------
// Pastas e arquivos sensíveis
// ---------------------------------------------------------------------------

#[test]
fn sensitive_folders_and_files_are_denied_even_inside_released_folder() {
    let b = bench();
    fs::create_dir(b.root.join(".ssh")).unwrap();
    fs::write(b.root.join(".ssh").join("config"), "Host *").unwrap();
    fs::write(b.root.join(".env"), "TOKEN=1").unwrap();
    fs::write(b.root.join("id_rsa"), "k").unwrap();

    assert_eq!(
        code(call(
            &b,
            "file_read",
            json!({ "path": inside(&b, ".ssh/config") })
        )),
        ErrorCode::PermissionDenied
    );
    assert_eq!(
        code(call(&b, "file_read", json!({ "path": inside(&b, ".env") }))),
        ErrorCode::PermissionDenied
    );
    assert_eq!(
        code(call(
            &b,
            "file_read",
            json!({ "path": inside(&b, "id_rsa") })
        )),
        ErrorCode::PermissionDenied
    );

    // A pasta sensível também não pode ser liberada pelo usuário.
    let mut perms = FolderPermissions::new();
    assert_eq!(
        perms.add_folder(&b.root.join(".ssh")),
        Err(PermissionError::Sensitive)
    );
}

// ---------------------------------------------------------------------------
// Pausar bloqueia tudo
// ---------------------------------------------------------------------------

#[test]
fn paused_blocks_every_tool_and_creates_nothing() {
    let b = bench();
    fs::write(b.root.join("nota.txt"), "x").unwrap();
    b.pause.set_paused(true);

    for tool in [
        "app_list",
        "app_open",
        "app_close",
        "file_read",
        "file_write",
        "file_list",
        "local_run",
    ] {
        assert_eq!(
            code(call(&b, tool, json!({}))),
            ErrorCode::Paused,
            "ferramenta {tool}"
        );
    }

    // Mesmo com parâmetros válidos, nada é lido nem escrito.
    let _ = call(&b, "file_read", json!({ "path": inside(&b, "nota.txt") }));
    let _ = call(
        &b,
        "file_write",
        json!({ "path": inside(&b, "novo.txt"), "content": "x" }),
    );
    assert!(!b.root.join("novo.txt").exists());
    // E nenhuma ação chegou ao sistema operacional.
    assert!(
        b.apps.calls().is_empty(),
        "nada pode chegar ao sistema com o app pausado"
    );
}

#[test]
fn unpausing_restores_actions() {
    let b = bench();
    b.pause.set_paused(true);
    assert_eq!(
        code(call(
            &b,
            "file_list",
            json!({ "path": b.root.to_string_lossy() })
        )),
        ErrorCode::Paused
    );
    b.pause.set_paused(false);
    assert!(call(&b, "file_list", json!({ "path": b.root.to_string_lossy() })).is_ok());
}

// ---------------------------------------------------------------------------
// Arquivo grande e limites negociados
// ---------------------------------------------------------------------------

#[test]
fn file_larger_than_one_mib_is_refused_on_write() {
    let b = bench();
    // 1 MiB + 1 byte: recusado, e nada é criado.
    let big = "a".repeat(MAX_FILE_BYTES + 1);
    assert_eq!(
        code(call(
            &b,
            "file_write",
            json!({ "path": inside(&b, "grande.txt"), "content": big })
        )),
        ErrorCode::TooLarge
    );
    assert!(!b.root.join("grande.txt").exists());

    // Exatamente 1 MiB cabe.
    let exact = "a".repeat(MAX_FILE_BYTES);
    let ok = call(
        &b,
        "file_write",
        json!({ "path": inside(&b, "exato.txt"), "content": exact }),
    )
    .unwrap();
    assert_eq!(ok["bytes_written"], MAX_FILE_BYTES as u64);
}

#[test]
fn file_larger_than_one_mib_is_truncated_on_read() {
    let b = bench();
    let big = vec![b'a'; MAX_FILE_BYTES + 500];
    fs::write(b.root.join("grande.bin"), &big).unwrap();

    let value = call(&b, "file_read", json!({ "path": inside(&b, "grande.bin") })).unwrap();
    assert_eq!(value["truncated"], true);
    assert_eq!(value["size"], (MAX_FILE_BYTES + 500) as u64);
    assert_eq!(value["content"].as_str().unwrap().len(), MAX_FILE_BYTES);

    // Pedir mais que o teto é erro de parâmetro, não leitura parcial silenciosa.
    assert_eq!(
        code(call(
            &b,
            "file_read",
            json!({ "path": inside(&b, "grande.bin"), "max_bytes": MAX_FILE_BYTES + 1 })
        )),
        ErrorCode::InvalidParams
    );
}

#[test]
fn negotiated_limit_lower_than_local_wins() {
    let b = bench();
    let mut limits = Limits::local();
    limits.max_file_bytes = 10;
    b.dispatcher.set_limits(limits);

    fs::write(b.root.join("a.txt"), "0123456789ABC").unwrap();
    let value = call(&b, "file_read", json!({ "path": inside(&b, "a.txt") })).unwrap();
    assert_eq!(value["content"], "0123456789");
    assert_eq!(value["truncated"], true);

    assert_eq!(
        code(call(
            &b,
            "file_write",
            json!({ "path": inside(&b, "w.txt"), "content": "12345678901" })
        )),
        ErrorCode::TooLarge
    );
}

// ---------------------------------------------------------------------------
// Registro no log local (o alvo aparece; o conteúdo nunca)
// ---------------------------------------------------------------------------

#[test]
fn audit_log_keeps_tool_and_never_content() {
    let b = bench();
    // Nome de arquivo CURTO: o defeito do `redact` (ver `log.rs.patch.md`) só
    // atinge caminho de mais de 32 caracteres, e o log local é o mesmo arquivo.
    call(
        &b,
        "file_write",
        json!({ "path": inside(&b, "s.txt"), "content": "CONTEUDO-SECRETO-XYZ" }),
    )
    .unwrap();
    let text = b.log.tail(20).unwrap().join("\n");
    assert!(text.contains("tool=file_write"));
    assert!(!text.contains("CONTEUDO-SECRETO-XYZ"));
}

#[test]
fn confirmations_are_asked_only_for_sensitive_actions() {
    // Criar arquivo novo não pergunta; sobrescrever pergunta.
    let b = bench();
    call(
        &b,
        "file_write",
        json!({ "path": inside(&b, "novo.txt"), "content": "a" }),
    )
    .unwrap();
    assert!(b.confirmations.seen.lock().unwrap().is_empty());
    call(
        &b,
        "file_write",
        json!({ "path": inside(&b, "novo.txt"), "content": "b", "mode": "overwrite" }),
    )
    .unwrap();
    assert_eq!(b.confirmations.seen.lock().unwrap().len(), 1);
}
