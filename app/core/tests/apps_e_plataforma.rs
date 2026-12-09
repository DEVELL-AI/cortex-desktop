//! Testes de integração da LÓGICA DE PERMISSÃO do despachante, com o fake de
//! plataforma (`FakeApps`), sem Tauri e sem tocar em app nenhum de verdade.
//!
//! Cobre:
//! - apps liberados pelo usuário: abrir/fechar só o que foi liberado, e a
//!   recusa acontece ANTES de qualquer chamada ao sistema operacional;
//! - abrir/fechar com o app pausado não chega ao sistema;
//! - app não instalado, app instalado mas não em execução;
//! - URL sem esquema perigoso, sem credencial embutida, com confirmação;
//! - caminho executável nunca é aberto, mesmo dentro de pasta liberada;
//! - lista de apps marca `allowed` e respeita `scope`;
//! - ferramenta desconhecida e parâmetro desconhecido devolvem erro padronizado.

use std::fs;
use std::sync::{Arc, RwLock};

use cortex_desktop_core::apps::{AllowedApps, AppController, FakeApps};
use cortex_desktop_core::handlers::{
    ConfirmAction, ConfirmRequest, Confirmer, Dispatcher, DispatcherOptions,
};
use cortex_desktop_core::log::LocalLog;
use cortex_desktop_core::pause::PauseState;
use cortex_desktop_core::permissions::FolderPermissions;
use cortex_desktop_core::protocol::{ErrorCode, IncomingRequest, ToolError};

use serde_json::{json, Value};
use tempfile::TempDir;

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
    confirmations: Arc<FixedConfirmer>,
    _root_dir: TempDir,
    _log_dir: TempDir,
}

fn bench_with_confirmation(answer: bool) -> Bench {
    let root_dir = TempDir::new().unwrap();
    let log_dir = TempDir::new().unwrap();
    let mut perms = FolderPermissions::new();
    let root = perms.add_folder(root_dir.path()).unwrap();

    let apps = Arc::new(FakeApps::new(&["Notes", "Safari", "Terminal"], &["Safari"]));
    let mut allowed = AllowedApps::new();
    allowed.add("Notes");
    allowed.add("Safari");

    let confirmations = Arc::new(FixedConfirmer {
        answer,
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
        log,
        DispatcherOptions::instant(),
    );

    Bench {
        dispatcher,
        root,
        apps,
        pause,
        confirmations,
        _root_dir: root_dir,
        _log_dir: log_dir,
    }
}

fn bench() -> Bench {
    bench_with_confirmation(true)
}

fn request(tool: &str, params: Value) -> IncomingRequest {
    IncomingRequest {
        id: "req-it-0002".into(),
        tool_name: tool.into(),
        params,
        timeout_ms: 30_000,
        requester: Some("Cortex".into()),
    }
}

fn call(b: &Bench, tool: &str, params: Value) -> Result<Value, ToolError> {
    b.dispatcher.handle(&request(tool, params)).outcome
}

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
// Apps liberados
// ---------------------------------------------------------------------------

#[test]
fn opening_app_that_user_did_not_release_never_reaches_the_system() {
    let b = bench();
    assert_eq!(
        code(call(&b, "app_open", json!({ "target": "Terminal" }))),
        ErrorCode::PermissionDenied
    );
    assert!(
        b.apps.calls().is_empty(),
        "o sistema não pode nem ser chamado"
    );
}

#[test]
fn closing_app_that_user_did_not_release_is_denied() {
    let b = bench();
    assert_eq!(
        code(call(&b, "app_close", json!({ "name": "Terminal" }))),
        ErrorCode::PermissionDenied
    );
    assert!(b.apps.calls().is_empty());
}

#[test]
fn opening_released_app_asks_the_platform_and_verifies() {
    let b = bench();
    let value = call(&b, "app_open", json!({ "target": "Notes" })).unwrap();
    assert_eq!(value["opened"], true);
    assert_eq!(value["verified"], true);
    assert_eq!(b.apps.calls(), vec!["open:Notes".to_string()]);
}

#[test]
fn opening_app_that_is_not_installed_fails() {
    // "Photos" está liberado e não está na lista de instalados do fake.
    let mut perms = FolderPermissions::new();
    let root_dir = TempDir::new().unwrap();
    perms.add_folder(root_dir.path()).unwrap();
    let apps = Arc::new(FakeApps::new(&["Notes"], &[]));
    let mut allowed = AllowedApps::new();
    allowed.add("Photos");
    let confirmer: Arc<dyn Confirmer> = Arc::new(FixedConfirmer {
        answer: true,
        seen: std::sync::Mutex::new(Vec::new()),
    });
    let controller: Arc<dyn AppController> = apps.clone();
    let log_dir = TempDir::new().unwrap();
    let dispatcher = Dispatcher::new(
        Arc::new(RwLock::new(perms)),
        Arc::new(RwLock::new(allowed)),
        controller,
        confirmer,
        PauseState::new(false),
        Arc::new(LocalLog::new(log_dir.path().join("a.log"), 100_000, 1)),
        DispatcherOptions::instant(),
    );

    let result = dispatcher
        .handle(&request("app_open", json!({ "target": "Photos" })))
        .outcome;
    assert_eq!(code(result), ErrorCode::NotFound);
    assert!(apps.calls().is_empty());
}

#[test]
fn closing_app_that_is_not_running_is_not_found() {
    let b = bench();
    assert_eq!(
        code(call(&b, "app_close", json!({ "name": "Notes" }))),
        ErrorCode::NotFound
    );
    assert!(b.apps.calls().is_empty());
}

#[test]
fn closing_running_app_is_graceful_then_forced_only_when_asked() {
    let b = bench();
    let value = call(&b, "app_close", json!({ "name": "Safari" })).unwrap();
    assert_eq!(value["closed"], true);
    assert_eq!(value["forced"], false);
    assert_eq!(b.apps.calls(), vec!["close:Safari:soft".to_string()]);

    let b = bench();
    b.apps.set_graceful_works(false);
    let soft = call(&b, "app_close", json!({ "name": "Safari" })).unwrap();
    assert_eq!(soft["closed"], false);
    assert_eq!(soft["forced"], false);
    let forced = call(&b, "app_close", json!({ "name": "Safari", "force": true })).unwrap();
    assert_eq!(forced["closed"], true);
    assert_eq!(forced["forced"], true);
}

#[test]
fn paused_app_actions_never_reach_the_platform() {
    let b = bench();
    b.pause.set_paused(true);
    assert_eq!(
        code(call(&b, "app_open", json!({ "target": "Notes" }))),
        ErrorCode::Paused
    );
    assert_eq!(
        code(call(&b, "app_close", json!({ "name": "Safari" }))),
        ErrorCode::Paused
    );
    assert_eq!(code(call(&b, "app_list", json!({}))), ErrorCode::Paused);
    assert!(b.apps.calls().is_empty());
}

#[test]
fn app_list_marks_allowed_and_respects_scope() {
    let b = bench();
    let all = call(&b, "app_list", json!({})).unwrap();
    let installed = all["installed"].as_array().unwrap();
    let terminal = installed.iter().find(|a| a["name"] == "Terminal").unwrap();
    let notes = installed.iter().find(|a| a["name"] == "Notes").unwrap();
    assert_eq!(terminal["allowed"], false);
    assert_eq!(notes["allowed"], true);
    assert_eq!(all["running"][0]["name"], "Safari");
    assert_eq!(all["running"][0]["allowed"], true);

    let only_running = call(&b, "app_list", json!({ "scope": "running" })).unwrap();
    assert!(only_running["installed"].as_array().unwrap().is_empty());
    let only_installed = call(&b, "app_list", json!({ "scope": "installed" })).unwrap();
    assert!(only_installed["running"].as_array().unwrap().is_empty());
}

// ---------------------------------------------------------------------------
// URL e caminho: nada executa
// ---------------------------------------------------------------------------

#[test]
fn dangerous_urls_are_refused_before_confirmation() {
    let b = bench();
    for bad in [
        "file:///etc/passwd",
        "javascript:alert(1)",
        "https://usuario:senha@exemplo.com",
        "data:text/html,<script>x</script>",
    ] {
        assert_eq!(
            code(call(
                &b,
                "app_open",
                json!({ "target": bad, "kind": "url" })
            )),
            ErrorCode::InvalidParams,
            "{bad}"
        );
    }
    assert!(b.apps.calls().is_empty());
    assert!(
        b.confirmations.seen.lock().unwrap().is_empty(),
        "nem chega a perguntar"
    );
}

#[test]
fn opening_url_asks_confirmation_and_respects_decline() {
    let b = bench();
    call(
        &b,
        "app_open",
        json!({ "target": "https://exemplo.com/a?b=1", "kind": "url" }),
    )
    .unwrap();
    assert_eq!(
        b.confirmations.seen.lock().unwrap()[0].action,
        ConfirmAction::OpenUrl
    );
    assert_eq!(
        b.apps.calls(),
        vec!["url:https://exemplo.com/a?b=1".to_string()]
    );

    let declined = bench_with_confirmation(false);
    assert_eq!(
        code(call(
            &declined,
            "app_open",
            json!({ "target": "https://exemplo.com", "kind": "url" })
        )),
        ErrorCode::UserDeclined
    );
    assert!(declined.apps.calls().is_empty());
}

#[test]
fn executable_files_are_never_opened_even_inside_released_folder() {
    let b = bench();
    fs::write(b.root.join("doc.pdf"), "x").unwrap();
    fs::write(b.root.join("run.sh"), "x").unwrap();
    fs::write(b.root.join("setup.EXE"), "x").unwrap();

    let ok = call(
        &b,
        "app_open",
        json!({ "target": inside(&b, "doc.pdf"), "kind": "path" }),
    )
    .unwrap();
    assert_eq!(ok["opened"], true);

    assert_eq!(
        code(call(
            &b,
            "app_open",
            json!({ "target": inside(&b, "run.sh"), "kind": "path" })
        )),
        ErrorCode::PermissionDenied
    );
    assert_eq!(
        code(call(
            &b,
            "app_open",
            json!({ "target": inside(&b, "setup.EXE"), "kind": "path" })
        )),
        ErrorCode::PermissionDenied
    );
    // Fora da pasta liberada também não, mesmo sendo PDF.
    assert_eq!(
        code(call(
            &b,
            "app_open",
            json!({ "target": "/etc/hosts", "kind": "path" })
        )),
        ErrorCode::PermissionDenied
    );
    assert_eq!(b.apps.calls().len(), 1);
}

// ---------------------------------------------------------------------------
// Contrato de erro
// ---------------------------------------------------------------------------

#[test]
fn unknown_tool_and_unknown_param_return_standard_codes() {
    let b = bench();
    assert_eq!(
        code(call(&b, "file_delete", json!({}))),
        ErrorCode::UnsupportedTool
    );
    assert_eq!(
        code(call(
            &b,
            "file_read",
            json!({ "path": inside(&b, "a"), "extra": 1 })
        )),
        ErrorCode::InvalidParams
    );
    assert_eq!(
        code(call(&b, "app_open", json!({}))),
        ErrorCode::InvalidParams
    );
    assert!(b.apps.calls().is_empty());
}
