//! Testes de integração do cliente de conexão sem rede, do backoff e de
//! redeclaração local de tipo.
//!
//! Cobre:
//! - a configuração TLS é construída com o provedor `ring` explícito, sem
//!   depender de provedor global instalado, e sem "insecure";
//! - resposta acima do limite do quadro vira `too_large` e não passa do limite;
//! - backoff: cresce, satura no teto, jitter entra entre metade e o total, e
//!   valores inválidos de jitter não explodem;
//! - constante de concorrência do protocolo igual ao documentado (4).
//!
//! Nada aqui abre conexão de rede: TLS com raízes do sistema, handshake e
//! reconexão só se provam em máquina real contra o plugin rodando.

use std::time::Duration;

use cortex_desktop_core::backoff::Backoff;
use cortex_desktop_core::client::{fit_frame, tls_config_from_roots};
use cortex_desktop_core::protocol::{
    response_ok, ErrorCode, Tool, MAX_CONCURRENT_REQUESTS, MAX_FRAME_BYTES,
};

use serde_json::{json, Value};
use tokio_rustls::rustls::RootCertStore;

#[test]
fn tls_config_builds_with_explicit_provider() {
    // Se algum dia alguém trocar por `install_default()` global, este teste
    // continua passando; o que ele garante é que NÃO é preciso instalar antes.
    let config = tls_config_from_roots(RootCertStore::empty()).unwrap();
    assert!(config.alpn_protocols.is_empty());
}

#[test]
fn frame_under_limit_passes_untouched() {
    let frame = response_ok("req-aaaa0001", Tool::AppList, json!({ "a": 1 }));
    assert_eq!(
        fit_frame(
            "req-aaaa0001",
            Some(Tool::AppList),
            frame.clone(),
            MAX_FRAME_BYTES
        ),
        frame
    );
}

#[test]
fn frame_over_limit_becomes_standard_too_large() {
    let big = "x".repeat(5_000);
    let frame = response_ok("req-aaaa0002", Tool::FileRead, json!({ "content": big }));
    let fitted = fit_frame("req-aaaa0002", Some(Tool::FileRead), frame, 1_000);
    let value: Value = serde_json::from_str(&fitted).unwrap();
    assert_eq!(value["id"], "req-aaaa0002");
    assert_eq!(value["payload"]["ok"], false);
    assert_eq!(
        value["payload"]["error"]["code"],
        ErrorCode::TooLarge.as_str()
    );
    assert!(fitted.len() <= 1_000);
}

#[test]
fn frame_over_limit_without_tool_still_answers_with_id() {
    let fitted = fit_frame("req-aaaa0003", None, "x".repeat(2_000), 500);
    let value: Value = serde_json::from_str(&fitted).unwrap();
    assert_eq!(value["id"], "req-aaaa0003");
    assert_eq!(value["payload"]["error"]["code"], "too_large");
}

#[test]
fn backoff_grows_and_saturates() {
    let mut b = Backoff::standard();
    let delays: Vec<u64> = (0..9).map(|_| b.next_delay(1.0).as_secs()).collect();
    assert_eq!(delays, vec![1, 2, 4, 8, 16, 32, 60, 60, 60]);
    for _ in 0..500 {
        assert!(
            b.next_delay(1.0) <= Duration::from_secs(60),
            "nunca passa do teto"
        );
    }
}

#[test]
fn backoff_jitter_is_between_half_and_full() {
    let mut b = Backoff::standard();
    assert_eq!(b.next_delay(0.0), Duration::from_millis(500));
    assert_eq!(b.next_delay(0.0), Duration::from_secs(1));
    let mut c = Backoff::standard();
    assert_eq!(c.next_delay(0.5), Duration::from_millis(750));
    // Jitter inválido não quebra o cálculo.
    assert_eq!(b.next_delay(f64::NAN), Duration::from_secs(4));
    assert_eq!(b.next_delay(-5.0), Duration::from_secs(4));
}

#[test]
fn backoff_reset_starts_over() {
    let mut b = Backoff::standard();
    for _ in 0..5 {
        b.next_delay(1.0);
    }
    b.reset();
    assert_eq!(b.attempts(), 0);
    assert_eq!(b.next_delay(1.0), Duration::from_secs(1));
}

#[test]
fn protocol_constants_are_the_documented_ones() {
    assert_eq!(MAX_CONCURRENT_REQUESTS, 4);
    assert_eq!(MAX_FRAME_BYTES, 2 * 1024 * 1024);
}
