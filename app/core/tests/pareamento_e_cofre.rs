//! Testes de integração de PAREAMENTO e COFRE (lado do app).
//!
//! Cobre:
//! - normalização do código digitado pelo usuário (aceita colar com espaço,
//!   minúsculas e sem hífen; recusa 0/1/I/O, pontuação e tamanho errado);
//! - o cofre do token atrás da trait `TokenVault`: grava, lê, apaga e nunca
//!   mostra o segredo no `Debug` nem em arquivo de configuração;
//! - o token guardado carrega o HOST de origem (revisão de segurança A-1):
//!   token de um servidor não pode ir para outro;
//! - a configuração local NÃO tem campo para segredo;
//! - o cliente recusa subir com URL que não seja `wss://` (não existe opção de
//!   desligar a validação do certificado) e recusa código digitado errado antes
//!   de ir à rede;
//! - as decisões de fim de conexão ligadas ao pareamento: código vencido ou já
//!   usado pede código novo; token inválido/revogado apaga o token e volta ao
//!   pareamento; `pairing_*` recebido quando a tentativa levava TOKEN também
//!   apaga o token (senão o app repetiria o mesmo token para sempre).

use std::sync::{Arc, RwLock};

use cortex_desktop_core::apps::{AllowedApps, AppController, UnsupportedApps};
use cortex_desktop_core::client::{Client, ClientError, ClientSettings, DeviceInfo, StatusSink};
use cortex_desktop_core::config::{validate_server_url, AppConfig};
use cortex_desktop_core::handlers::{DenyAll, Dispatcher, DispatcherOptions};
use cortex_desktop_core::log::LocalLog;
use cortex_desktop_core::pairing::{normalize_code, PairingError};
use cortex_desktop_core::pause::PauseState;
use cortex_desktop_core::permissions::FolderPermissions;
use cortex_desktop_core::protocol::close_code;
use cortex_desktop_core::session::{classify_close_code, classify_server_error, Disposition};
use cortex_desktop_core::vault::{MemoryVault, SecretString, StoredToken, TokenVault};

use tempfile::TempDir;

// ---------------------------------------------------------------------------
// Código de pareamento
// ---------------------------------------------------------------------------

#[test]
fn pairing_code_is_normalized_for_typing_errors() {
    assert_eq!(normalize_code("ABCD-2345").unwrap(), "ABCD-2345");
    assert_eq!(normalize_code("  abcd 2345 ").unwrap(), "ABCD-2345");
    assert_eq!(normalize_code("abcd2345").unwrap(), "ABCD-2345");
    assert_eq!(normalize_code("AB CD 23 45").unwrap(), "ABCD-2345");
}

#[test]
fn pairing_code_rejects_ambiguous_symbols_and_wrong_length() {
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
    assert_eq!(
        normalize_code("ABCD-23@5"),
        Err(PairingError::InvalidChar('@'))
    );
    assert_eq!(normalize_code("ABC-123"), Err(PairingError::WrongLength));
    assert_eq!(normalize_code("ABCD-23456"), Err(PairingError::WrongLength));
    assert_eq!(normalize_code(""), Err(PairingError::WrongLength));
    // Alfabeto é ASCII: nada de caractere acentuado virar código válido.
    assert!(normalize_code("ABCD-23Ç5").is_err());
}

// ---------------------------------------------------------------------------
// Cofre do token
// ---------------------------------------------------------------------------

#[test]
fn vault_stores_reads_and_deletes_the_token() {
    let vault = MemoryVault::new();
    assert_eq!(vault.load().unwrap(), None);
    let primeiro = StoredToken::new(
        "cortex.exemplo.com",
        SecretString::new("token-do-dispositivo"),
    );
    vault.save(&primeiro).unwrap();
    assert_eq!(
        vault.load().unwrap().unwrap().token().expose(),
        "token-do-dispositivo"
    );
    // Gravar de novo troca o token (novo pareamento).
    let novo = StoredToken::new("cortex.exemplo.com", SecretString::new("token-novo"));
    vault.save(&novo).unwrap();
    assert_eq!(
        vault.load().unwrap().unwrap().token().expose(),
        "token-novo"
    );
    vault.delete().unwrap();
    assert_eq!(vault.load().unwrap(), None);
    // Apagar duas vezes não é erro.
    vault.delete().unwrap();
}

#[test]
fn secret_never_shows_in_debug() {
    let secret = SecretString::new("token-secreto-123");
    let shown = format!("{secret:?}");
    assert!(!shown.contains("token-secreto-123"));
    assert!(shown.contains("oculto"));

    let stored = StoredToken::new("cortex.exemplo.com", SecretString::new("token-secreto-123"));
    let shown = format!("{stored:?}");
    assert!(!shown.contains("token-secreto-123"));
    assert!(shown.contains("cortex.exemplo.com"));
}

#[test]
fn vault_is_reached_through_a_trait_so_the_system_keychain_can_drop_in() {
    // O core só conhece a trait; o shell Tauri põe Keychain/Credential Manager.
    let vault: Arc<dyn TokenVault> = Arc::new(MemoryVault::new());
    vault
        .save(&StoredToken::new(
            "cortex.exemplo.com",
            SecretString::new("abc"),
        ))
        .unwrap();
    assert_eq!(vault.load().unwrap().unwrap().token().expose(), "abc");
}

/// Regressão A-1: o token gravado carrega o host do pareamento.
#[test]
fn regression_a1_vaulted_token_is_bound_to_its_host() {
    let stored = StoredToken::new("cortex.exemplo.com", SecretString::new("tok"));
    assert!(stored.is_for_host("cortex.exemplo.com"));
    assert!(!stored.is_for_host("evil.com"));
    assert!(!stored.is_for_host("cortex.exemplo.com.evil.com"));

    // Token de versão anterior (sem host) nunca casa: pede pareamento de novo.
    let antigo = StoredToken::from_storage("token-solto").unwrap();
    assert!(!antigo.is_for_host("cortex.exemplo.com"));
    assert!(!antigo.is_for_host(""));
}

#[test]
fn config_file_has_no_place_for_a_secret() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("config.json");
    AppConfig::default().save(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap().to_lowercase();
    assert!(!text.contains("token"));
    assert!(!text.contains("secret"));
    assert!(!text.contains("senha"));
}

// ---------------------------------------------------------------------------
// Fim de conexão: o que fazer com o pareamento
// ---------------------------------------------------------------------------

#[test]
fn wrong_or_expired_pairing_code_asks_for_a_new_code() {
    for code in [
        "pairing_invalid",
        "pairing_expired",
        "pairing_used",
        "pairing_locked",
        "device_mismatch",
        "capacity",
    ] {
        assert_eq!(
            classify_server_error(code, true, None),
            Disposition::NeedsNewPairingCode,
            "com código: {code}"
        );
        // O mesmo erro chegando enquanto a tentativa levava TOKEN: o estado
        // local está fora de sincronia, então apaga e volta a parear.
        assert_eq!(
            classify_server_error(code, false, None),
            Disposition::ClearTokenAndPair,
            "com token: {code}"
        );
    }
}

#[test]
fn rejected_token_clears_the_vault_and_returns_to_pairing() {
    for code in ["token_invalid", "token_revoked", "revoked"] {
        assert_eq!(
            classify_server_error(code, false, None),
            Disposition::ClearTokenAndPair,
            "{code}"
        );
    }
}

#[test]
fn close_codes_map_to_the_right_pairing_decision() {
    assert_eq!(
        classify_close_code(close_code::REVOKED, false),
        Disposition::ClearTokenAndPair
    );
    assert_eq!(
        classify_close_code(close_code::AUTH_REFUSED, false),
        Disposition::ClearTokenAndPair
    );
    assert_eq!(
        classify_close_code(close_code::AUTH_REFUSED, true),
        Disposition::NeedsNewPairingCode
    );
    assert_eq!(
        classify_close_code(close_code::UNSUPPORTED_VERSION, false),
        Disposition::UpdateRequired
    );
    assert_eq!(
        classify_close_code(close_code::REPLACED, false),
        Disposition::Stop
    );
    // Fechamento normal (1000): reconecta com espera crescente.
    assert_eq!(
        classify_close_code(close_code::NORMAL, false),
        Disposition::Retry
    );
}

// ---------------------------------------------------------------------------
// O cliente só aceita wss://
// ---------------------------------------------------------------------------

#[test]
fn server_url_must_be_wss_and_there_is_no_way_to_disable_tls() {
    assert!(validate_server_url("wss://cortex.exemplo.com/desktop").is_ok());
    for bad in [
        "ws://cortex.exemplo.com",
        "https://cortex.exemplo.com",
        "wss://",
        "",
        // A-1: IP literal e faixa local também não passam.
        "wss://127.0.0.1/desktop",
        "wss://169.254.169.254/desktop",
        "wss://192.168.0.1/desktop",
    ] {
        assert!(validate_server_url(bad).is_err(), "{bad}");
    }
}

/// Bancada mínima do cliente: sem rede, sem cofre do sistema.
fn build_client(url: &str) -> Result<Arc<Client>, ClientError> {
    let dir = TempDir::new().unwrap();
    let log = Arc::new(LocalLog::new(dir.path().join("a.log"), 100_000, 1));
    let pause = PauseState::default();
    let controller: Arc<dyn AppController> = Arc::new(UnsupportedApps);
    let dispatcher = Arc::new(Dispatcher::new(
        Arc::new(RwLock::new(FolderPermissions::new())),
        Arc::new(RwLock::new(AllowedApps::new())),
        controller,
        Arc::new(DenyAll),
        pause.clone(),
        log,
        DispatcherOptions::default(),
    ));
    let device = DeviceInfo {
        name: "Teste".into(),
        os: "macos".into(),
        app_version: "0.1.0".into(),
        locale: "pt-BR".into(),
    };
    let sink: StatusSink = Arc::new(|_| {});
    let vault: Arc<dyn TokenVault> = Arc::new(MemoryVault::new());
    Client::new(
        ClientSettings::new(url, device),
        vault,
        dispatcher,
        pause,
        sink,
    )
}

#[test]
fn client_refuses_to_start_with_an_insecure_url() {
    for url in [
        "ws://exemplo.com/desktop",
        "http://exemplo.com",
        "wss://",
        "ws://127.0.0.1.exemplo.com",
        // A-1 do lado do cliente: o construtor usa a mesma validação do config.
        "wss://10.0.0.1/desktop",
        "wss://169.254.169.254/latest/meta-data",
    ] {
        assert!(build_client(url).is_err(), "{url}");
    }
    assert!(build_client("wss://cortex.exemplo.com/desktop").is_ok());
}

#[test]
fn pairing_code_is_validated_before_it_reaches_the_network() {
    // O pedido de código novo passa pela mesma normalização: erro de digitação
    // não gasta tentativa no servidor.
    let client = build_client("wss://cortex.exemplo.com/desktop").unwrap();
    assert_eq!(
        client.submit_pairing_code("ABCD-2045"),
        Err(PairingError::InvalidChar('0'))
    );
    assert!(client.submit_pairing_code("abcd 2345").is_ok());
    client.shutdown();
}
