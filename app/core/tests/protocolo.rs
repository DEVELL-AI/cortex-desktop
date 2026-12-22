//! Testes de integração do PROTOCOLO (envelopes) e do despacho por ferramenta.
//!
//! Cobre, contra a API pública de `cortex_desktop_core`:
//! - `hello` com código e com token: o segredo aparece SÓ no `hello`, com o
//!   `method` certo, e nunca no log;
//! - validação de envelope: JSON inválido, sem campo, `v` errada, `id` inválido,
//!   `params` que não é objeto, `tool` desconhecida;
//! - `welcome`: limites limitados ao teto local, `heartbeat` fora da faixa,
//!   `token` com formato inválido, `device_id` inválido;
//! - `cancel`, `ping`/`pong`, `revoked`, `error` e tipo desconhecido;
//! - respostas (`response_ok` / `response_err`) com código padronizado e texto
//!   curto, e recusa de resposta acima do limite do quadro;
//! - eventos (`pause_changed`, `permissions_changed`, `action_log`) sem conteúdo
//!   de arquivo e sem caminho na contagem de permissões;
//! - normalização do código de pareamento digitado pelo usuário.

use cortex_desktop_core::client::fit_frame;
use cortex_desktop_core::protocol::{
    hello_frame, new_id, parse_inbound, valid_id, valid_token, Auth, DeviceInfo, ErrorCode,
    Inbound, Limits, ParseError, Tool, ToolError, MAX_FILE_BYTES, MAX_FRAME_BYTES, MAX_PATH_LEN,
    PROTOCOL_VERSION,
};
use cortex_desktop_core::vault::SecretString;

use serde_json::{json, Value};

const TOKEN: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQ"; // 43 caracteres

fn device() -> DeviceInfo {
    DeviceInfo {
        name: "Mac da Ana".into(),
        os: "macos".into(),
        app_version: "0.1.0".into(),
        locale: "pt-BR".into(),
    }
}

fn frame(kind: &str, id: &str, payload: Value) -> String {
    json!({ "v": 1, "id": id, "type": kind, "payload": payload }).to_string()
}

fn welcome_payload(token: Option<&str>, max_file: u64) -> Value {
    let mut payload = json!({
        "device_id": "device-0001",
        "session_id": "session-0001",
        "heartbeat_interval_s": 20,
        "limits": {
            "max_frame_bytes": 2097152,
            "max_file_bytes": max_file,
            "max_list_entries": 500,
            "max_timeout_ms": 120000
        }
    });
    if let Some(token) = token {
        payload["token"] = json!(token);
    }
    payload
}

// ---------------------------------------------------------------------------
// hello: o único lugar onde o segredo aparece
// ---------------------------------------------------------------------------

#[test]
fn hello_with_pairing_code_carries_method_and_code() {
    let text = hello_frame(
        "hell-0001",
        &Auth::PairingCode(SecretString::new("ABCD-2345")),
        &device(),
        false,
    );
    let value: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["v"], PROTOCOL_VERSION);
    assert_eq!(value["type"], "hello");
    assert_eq!(value["payload"]["auth"]["method"], "pairing_code");
    assert_eq!(value["payload"]["auth"]["code"], "ABCD-2345");
    assert_eq!(value["payload"]["device"]["name"], "Mac da Ana");
    assert_eq!(value["payload"]["device"]["locale"], "pt-BR");
    assert_eq!(value["payload"]["paused"], false);
}

#[test]
fn hello_with_token_carries_method_and_token_and_marks_paused() {
    let text = hello_frame(
        "hell-0002",
        &Auth::Token(SecretString::new(TOKEN)),
        &device(),
        true,
    );
    let value: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["payload"]["auth"]["method"], "token");
    assert_eq!(value["payload"]["auth"]["token"], TOKEN);
    assert_eq!(value["payload"]["paused"], true);
    // O token nunca vai para a URL nem para um cabeçalho: o hello é o único lugar.
    assert!(!text.contains("wss://"));
}

#[test]
fn debug_of_secret_never_shows_the_value() {
    let secret = SecretString::new("super-segredo-123");
    assert!(!format!("{secret:?}").contains("super-segredo-123"));
}

#[test]
fn generated_ids_are_valid_and_unique() {
    let mut seen = std::collections::HashSet::new();
    for _ in 0..1000 {
        let id = new_id();
        assert!(valid_id(&id), "{id}");
        assert!(seen.insert(id));
    }
}

// ---------------------------------------------------------------------------
// Envelope inválido
// ---------------------------------------------------------------------------

#[test]
fn malformed_envelopes_are_rejected_with_the_right_reason() {
    assert_eq!(parse_inbound("nao e json"), Err(ParseError::BadJson));
    assert_eq!(parse_inbound("[]"), Err(ParseError::BadEnvelope));
    // falta `type`
    assert_eq!(
        parse_inbound(&json!({ "v": 1, "id": "abcd-0001", "payload": {} }).to_string()),
        Err(ParseError::BadEnvelope)
    );
    // versão errada
    assert_eq!(
        parse_inbound(
            &json!({ "v": 2, "id": "abcd-0001", "type": "ping", "payload": {} }).to_string()
        ),
        Err(ParseError::UnsupportedVersion)
    );
    // id curto, com espaço e longo demais
    assert_eq!(
        parse_inbound(&json!({ "v": 1, "id": "curto", "type": "ping", "payload": {} }).to_string()),
        Err(ParseError::BadId)
    );
    assert_eq!(
        parse_inbound(&frame("ping", "com espaco aqui", json!({}))),
        Err(ParseError::BadId)
    );
    assert_eq!(
        parse_inbound(&frame("ping", &"a".repeat(65), json!({}))),
        Err(ParseError::BadId)
    );
}

#[test]
fn request_frame_is_validated() {
    // params ausente ou não-objeto
    assert_eq!(
        parse_inbound(&frame(
            "request",
            "reqs-0001",
            json!({ "tool": "file_read" })
        )),
        Err(ParseError::BadPayload("params precisa ser objeto"))
    );
    // sem tool
    assert_eq!(
        parse_inbound(&frame("request", "reqs-0002", json!({ "params": {} }))),
        Err(ParseError::BadPayload("request sem tool"))
    );
    // ok, com timeout fora da faixa limitado ao intervalo permitido
    match parse_inbound(&frame(
        "request",
        "reqs-0003",
        json!({ "tool": "file_read", "params": { "path": "/x" }, "timeout_ms": 1 }),
    )) {
        Ok(Inbound::Request(request)) => {
            assert_eq!(request.tool_name, "file_read");
            assert_eq!(request.timeout_ms, 1_000, "timeout é preso ao mínimo");
        }
        other => panic!("esperava Request, veio {other:?}"),
    }
    let huge = parse_inbound(&frame(
        "request",
        "reqs-0004",
        json!({ "tool": "file_read", "params": {}, "timeout_ms": 10_000_000 }),
    ))
    .unwrap();
    match huge {
        Inbound::Request(request) => assert_eq!(request.timeout_ms, 120_000),
        other => panic!("esperava Request, veio {other:?}"),
    }
}

#[test]
fn unknown_type_is_ignored_not_fatal() {
    assert_eq!(
        parse_inbound(&frame("telemetry", "tele-0001", json!({ "x": 1 }))),
        Ok(Inbound::Ignored)
    );
}

#[test]
fn frame_over_two_mib_is_rejected_before_parsing() {
    let big = "x".repeat(MAX_FRAME_BYTES + 1);
    assert_eq!(parse_inbound(&big), Err(ParseError::TooLarge));
}

// ---------------------------------------------------------------------------
// welcome
// ---------------------------------------------------------------------------

#[test]
fn welcome_clamps_server_limits_to_local_ceiling() {
    let text = frame(
        "welcome",
        "welc-0001",
        welcome_payload(Some(TOKEN), 10 * 1024 * 1024),
    );
    match parse_inbound(&text) {
        Ok(Inbound::Welcome(welcome)) => {
            assert_eq!(welcome.limits.max_file_bytes, MAX_FILE_BYTES);
            assert_eq!(welcome.heartbeat_interval_s, 20);
            assert_eq!(welcome.token.unwrap().expose(), TOKEN);
        }
        other => panic!("esperava Welcome, veio {other:?}"),
    }
}

#[test]
fn welcome_takes_smaller_server_limit() {
    match parse_inbound(&frame("welcome", "welc-0002", welcome_payload(None, 1000))) {
        Ok(Inbound::Welcome(welcome)) => {
            assert_eq!(welcome.limits.max_file_bytes, 1000);
            assert!(welcome.token.is_none());
        }
        other => panic!("esperava Welcome, veio {other:?}"),
    }
}

#[test]
fn welcome_validation_rejects_bad_values() {
    let mut payload = welcome_payload(None, 1000);
    payload["heartbeat_interval_s"] = json!(300);
    assert_eq!(
        parse_inbound(&frame("welcome", "welc-0003", payload)),
        Err(ParseError::BadPayload("heartbeat fora de 5 a 120 s"))
    );

    let mut payload = welcome_payload(None, 1000);
    payload["device_id"] = json!("curto");
    assert_eq!(
        parse_inbound(&frame("welcome", "welc-0004", payload)),
        Err(ParseError::BadPayload("welcome com id inválido"))
    );

    let mut payload = welcome_payload(None, 1000);
    payload["token"] = json!("token-com-formato-errado");
    assert_eq!(
        parse_inbound(&frame("welcome", "welc-0005", payload)),
        Err(ParseError::BadPayload("token com formato inválido"))
    );

    let mut payload = welcome_payload(None, 1000);
    payload["limits"] = json!({ "max_frame_bytes": 1024 });
    assert!(matches!(
        parse_inbound(&frame("welcome", "welc-0006", payload)),
        Err(ParseError::BadPayload(_))
    ));
}

#[test]
fn token_rules() {
    assert!(valid_token(TOKEN));
    assert!(!valid_token(&TOKEN[..42]));
    assert!(!valid_token(&format!("{TOKEN}=")), "padding não é aceito");
    assert!(!valid_token(&"a".repeat(43).replace('a', "!")));
}

// ---------------------------------------------------------------------------
// cancel, ping, pong, revoked, error
// ---------------------------------------------------------------------------

#[test]
fn cancel_ping_pong_revoked_and_error_roundtrip() {
    assert_eq!(
        parse_inbound(&frame(
            "cancel",
            "canc-0001",
            json!({ "target_id": "reqs-0003" })
        )),
        Ok(Inbound::Cancel {
            target_id: "reqs-0003".into()
        })
    );
    assert_eq!(
        parse_inbound(&frame(
            "cancel",
            "canc-0002",
            json!({ "target_id": "curto" })
        )),
        Err(ParseError::BadId)
    );
    assert_eq!(
        parse_inbound(&frame("cancel", "canc-0003", json!({}))),
        Err(ParseError::BadPayload("cancel sem target_id"))
    );
    assert_eq!(
        parse_inbound(&frame("ping", "ping-0001", json!({}))),
        Ok(Inbound::Ping {
            id: "ping-0001".into()
        })
    );

    let pong: Value = serde_json::from_str(&cortex_desktop_core::protocol::pong_frame(
        "ping-0001",
        true,
    ))
    .unwrap();
    assert_eq!(pong["type"], "pong");
    assert_eq!(pong["payload"]["paused"], true);

    assert_eq!(
        parse_inbound(&frame("revoked", "revk-0001", json!({}))),
        Ok(Inbound::Revoked)
    );

    match parse_inbound(&frame(
        "error",
        "errr-0001",
        json!({ "code": "rate_limited", "message": "calma", "fatal": true, "retry_after_s": 30 }),
    )) {
        Ok(Inbound::Error(error)) => {
            assert_eq!(error.code, "rate_limited");
            assert_eq!(error.message, "calma");
            assert!(error.fatal);
            assert_eq!(error.retry_after_s, Some(30));
        }
        other => panic!("esperava Error, veio {other:?}"),
    }
    assert_eq!(
        parse_inbound(&frame("error", "errr-0002", json!({}))),
        Err(ParseError::BadPayload("error sem code"))
    );
}

// ---------------------------------------------------------------------------
// Respostas e eventos
// ---------------------------------------------------------------------------

#[test]
fn error_codes_are_the_standard_strings() {
    let pairs = [
        (ErrorCode::PermissionDenied, "permission_denied"),
        (ErrorCode::Paused, "paused"),
        (ErrorCode::NotFound, "not_found"),
        (ErrorCode::Timeout, "timeout"),
        (ErrorCode::InvalidParams, "invalid_params"),
        (ErrorCode::AlreadyExists, "already_exists"),
        (ErrorCode::TooLarge, "too_large"),
        (ErrorCode::NotAFile, "not_a_file"),
        (ErrorCode::NotADirectory, "not_a_directory"),
        (ErrorCode::UserDeclined, "user_declined"),
        (ErrorCode::UnsupportedTool, "unsupported_tool"),
        (ErrorCode::Cancelled, "cancelled"),
        (ErrorCode::Internal, "internal"),
    ];
    for (code, text) in pairs {
        assert_eq!(code.as_str(), text);
    }
}

#[test]
fn response_frames_are_well_formed() {
    let ok = cortex_desktop_core::protocol::response_ok(
        "reqs-0001",
        Tool::AppList,
        json!({ "running": [] }),
    );
    let value: Value = serde_json::from_str(&ok).unwrap();
    assert_eq!(value["type"], "response");
    assert_eq!(value["payload"]["ok"], true);
    assert_eq!(value["payload"]["tool"], "app_list");

    let error = ToolError::new(ErrorCode::NotFound, "não existe");
    let err = cortex_desktop_core::protocol::response_err("reqs-0002", None, &error);
    let value: Value = serde_json::from_str(&err).unwrap();
    assert_eq!(value["payload"]["ok"], false);
    assert_eq!(value["payload"]["error"]["code"], "not_found");
    assert!(
        value["payload"].get("tool").is_none(),
        "ferramenta desconhecida não vai no tool"
    );
}

#[test]
fn response_above_frame_limit_becomes_too_large() {
    let big = "x".repeat(5_000);
    let frame = cortex_desktop_core::protocol::response_ok(
        "reqs-0003",
        Tool::FileRead,
        json!({ "content": big }),
    );
    let fitted = fit_frame("reqs-0003", Some(Tool::FileRead), frame, 1_000);
    let value: Value = serde_json::from_str(&fitted).unwrap();
    assert_eq!(value["payload"]["ok"], false);
    assert_eq!(value["payload"]["error"]["code"], "too_large");
    assert!(fitted.len() <= 1_000);
}

#[test]
fn events_carry_no_content_and_no_paths() {
    let pause = cortex_desktop_core::protocol::event_pause_changed(true);
    let value: Value = serde_json::from_str(&pause).unwrap();
    assert_eq!(value["payload"]["name"], "pause_changed");
    assert_eq!(value["payload"]["paused"], true);

    let perms = cortex_desktop_core::protocol::event_permissions_changed(2, 1);
    let value: Value = serde_json::from_str(&perms).unwrap();
    assert_eq!(value["payload"]["folders_count"], 2);
    // Só contagem: nenhum caminho pode ir para o dashboard.
    assert!(value["payload"].get("folders").is_none());

    let log = cortex_desktop_core::protocol::event_action_log(
        "reqs-0004",
        Some(Tool::FileRead),
        Some("Cortex"),
        Some("/Users/ana/Documentos/a.txt"),
        None,
    )
    .unwrap();
    let value: Value = serde_json::from_str(&log).unwrap();
    assert_eq!(value["payload"]["outcome"], "ok");
    assert!(value["payload"].get("content").is_none());

    // Ferramenta desconhecida não gera evento (o schema exige `tool`).
    assert!(
        cortex_desktop_core::protocol::event_action_log("reqs-0005", None, None, None, None)
            .is_none()
    );
}

#[test]
fn tool_names_roundtrip_and_unknown_is_none() {
    for tool in [
        Tool::AppList,
        Tool::AppOpen,
        Tool::AppClose,
        Tool::FileRead,
        Tool::FileWrite,
        Tool::FileList,
        Tool::Terminal,
        Tool::WebFetch,
    ] {
        assert_eq!(Tool::parse(tool.as_str()), Some(tool));
    }
    assert_eq!(Tool::parse("local_run"), None);
    assert_eq!(Tool::parse("file_copy"), None);
    assert_eq!(Tool::parse("terminal"), Some(Tool::Terminal));
}

#[test]
fn limits_local_ceiling_is_the_documented_one() {
    let local = Limits::local();
    assert_eq!(local.max_frame_bytes, MAX_FRAME_BYTES);
    assert_eq!(local.max_file_bytes, MAX_FILE_BYTES);
    assert_eq!(local.max_timeout_ms, 120_000);
    assert!(cortex_desktop_core::protocol::MAX_PATH_LEN == MAX_PATH_LEN);
}
