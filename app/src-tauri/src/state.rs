//! Estado compartilhado do app: configuração, permissões, pausa, log, cofre e cliente.
//!
//! Uma única instância vive no `AppHandle` (Tauri `manage`). A bandeja, a janela
//! e o laço de conexão leem e escrevem nesta mesma instância: pausa, pastas e
//! apps liberados nunca divergem entre a tela e o que o servidor pode fazer.
//!
//! Regra de dependência deste módulo com o núcleo: só API que existe em
//! `cortex-desktop-core`. O que não existe no núcleo (nome do computador, locale
//! do sistema) fica aqui, no shell.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};

use cortex_desktop_core::apps::AllowedApps;
use cortex_desktop_core::browser_bridge::{self, BridgeServer, BrowserBridge};
use cortex_desktop_core::client::{Client, ClientSettings, PairingReason, Status, StatusSink};
use cortex_desktop_core::config::{AppConfig, Language};
use cortex_desktop_core::handlers::{
    Dispatcher, DispatcherOptions, TerminalMode, TerminalSettings,
};
use cortex_desktop_core::log::{Level, LocalLog};
use cortex_desktop_core::pause::PauseState;
use cortex_desktop_core::permissions::FolderPermissions;
use cortex_desktop_core::platform;
use cortex_desktop_core::protocol::DeviceInfo;
use cortex_desktop_core::vault::TokenVault;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

use crate::confirm::ShellConfirmer;
use crate::i18n;
use crate::vault_keyring::SystemVault;

/// Estado do app inteiro.
pub struct AppState {
    pub config_path: PathBuf,
    pub config: Mutex<AppConfig>,
    pub perms: Arc<RwLock<FolderPermissions>>,
    pub apps: Arc<RwLock<AllowedApps>>,
    pub pause: PauseState,
    pub log: Arc<LocalLog>,
    pub vault: Arc<dyn TokenVault>,
    pub dispatcher: Arc<Dispatcher>,
    pub status: Arc<Mutex<Status>>,
    pub device: DeviceInfo,
    /// Cliente da conexão atual; trocado quando o endereço do servidor muda.
    pub client: Mutex<Option<Arc<Client>>>,
    /// Ponte com a extensão do navegador (sempre existe; o servidor local só
    /// sobe quando `browser_bridge_enabled` está ligado).
    pub bridge: Arc<BrowserBridge>,
    /// Arquivo do código da extensão (fora do config.json, permissão 0600).
    pub ext_code_path: PathBuf,
    /// Servidor local da ponte, enquanto estiver no ar.
    pub bridge_server: Mutex<Option<BridgeServer>>,
    /// Último erro ao subir o servidor local (porta ocupada, por exemplo).
    pub bridge_error: Mutex<Option<String>>,
}

impl AppState {
    /// Idioma da interface.
    pub fn language(&self) -> Language {
        self.config
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .language
    }

    /// Diz se o app está pausado.
    pub fn is_paused(&self) -> bool {
        self.pause.is_paused()
    }

    /// Rótulo do estado da conexão, no idioma atual.
    pub fn status_text(&self, idioma: Language) -> &'static str {
        let status = self
            .status
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        i18n::status_label(idioma, &status)
    }

    /// Escreve um erro do shell no log local (sem segredo, modo mensagem).
    pub fn note_error(&self, message: &str) {
        let _ = self.log.append(Level::Error, message);
    }

    /// Últimas linhas do registro local.
    pub fn tail_log(&self, linhas: usize) -> Vec<String> {
        self.log.tail(linhas).unwrap_or_default()
    }

    /// Grava a configuração no disco.
    pub fn save_config(&self) -> Result<(), String> {
        let conf = self
            .config
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        conf.save(&self.config_path).map_err(|e| e.to_string())
    }

    /// Retrato do estado para a interface (tudo que a janela mostra).
    pub fn snapshot(&self) -> Value {
        let conf = self
            .config
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let pastas: Vec<String> = self
            .perms
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .folders()
            .iter()
            .map(|p| p.display().to_string())
            .collect();
        let apps: Vec<String> = self
            .apps
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .names()
            .to_vec();
        let status = self
            .status
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let ponte = self.bridge.status();
        let ponte_erro = self
            .bridge_error
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let ponte_no_ar = self
            .bridge_server
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .is_some();
        json!({
            "status": status_json(&status),
            "status_label": i18n::status_label(conf.language, &status),
            "paused": self.pause.is_paused(),
            "language": match conf.language { Language::PtBr => "pt-BR", Language::En => "en" },
            "server_url": conf.server_url,
            "folders": pastas,
            "apps": apps,
            "allow_all_apps": conf.allow_all_apps,
            "blocked_apps": cortex_desktop_core::apps::BLOCKED_APPS,
            "device": {
                "name": self.device.name,
                "os": self.device.os,
                "app_version": self.device.app_version,
            },
            "browser": {
                "enabled": conf.browser_bridge_enabled,
                "port": conf.browser_bridge_port,
                "listening": ponte_no_ar,
                "connected": ponte.connected,
                "tabs": ponte.tabs,
                "ext_version": ponte.ext_version,
                "code": self.bridge.code().expose(),
                "error": ponte_erro,
            },
            "terminal": {
                "enabled": conf.terminal_enabled,
                "mode": conf.terminal_mode,
                "default_timeout_secs": conf.terminal_default_timeout_secs,
                "max_timeout_secs": conf.terminal_max_timeout_secs,
            },
            "log": self.tail_log(60),
        })
    }

    /// Terminal ligado e a modalidade (para o aviso da bandeja).
    pub fn terminal_state(&self) -> (bool, TerminalMode) {
        let conf = self.config.lock().unwrap_or_else(|p| p.into_inner());
        (
            conf.terminal_enabled,
            TerminalMode::from_config(&conf.terminal_mode),
        )
    }

    /// Passa a configuração do terminal (gravada) para o despachante.
    pub fn apply_terminal(&self) {
        let conf = self
            .config
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        self.dispatcher.set_terminal(terminal_settings(&conf));
    }

    /// Linha de aviso no log local (nível Warn, sem segredo).
    pub fn note_warn(&self, message: &str) {
        let _ = self.log.append(Level::Warn, message);
    }
}

/// Configuração do terminal a partir da config do app.
pub fn terminal_settings(conf: &AppConfig) -> TerminalSettings {
    TerminalSettings {
        enabled: conf.terminal_enabled,
        mode: TerminalMode::from_config(&conf.terminal_mode),
        default_timeout_secs: conf.terminal_default_timeout_secs,
        max_timeout_secs: conf.terminal_max_timeout_secs,
    }
}

/// Estado da conexão em JSON, para a interface.
pub fn status_json(status: &Status) -> Value {
    match status {
        Status::Idle => json!({ "kind": "idle" }),
        Status::Connecting => json!({ "kind": "connecting" }),
        Status::Connected => json!({ "kind": "connected" }),
        Status::WaitingRetry { secs } => json!({ "kind": "waiting_retry", "secs": secs }),
        Status::NeedsPairing(motivo) => json!({
            "kind": "needs_pairing",
            "reason": match motivo {
                PairingReason::FirstRun => "first_run",
                PairingReason::CodeRejected => "code_rejected",
                PairingReason::TokenRejected => "token_rejected",
            },
        }),
        Status::UpdateRequired => json!({ "kind": "update_required" }),
        Status::Replaced => json!({ "kind": "replaced" }),
        Status::VaultFailed => json!({ "kind": "vault_failed" }),
        Status::Stopped => json!({ "kind": "stopped" }),
    }
}

/// Monta o estado na inicialização, lendo a configuração do disco.
pub fn boot(app: &AppHandle) -> Result<AppState, String> {
    let base = app.path().app_config_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;
    let caminho_conf = base.join("config.json");

    let primeiro_uso = !caminho_conf.exists();
    let mut conf = AppConfig::load(&caminho_conf).map_err(|e| e.to_string())?;
    if primeiro_uso {
        // Primeira execução: segue o idioma do sistema, com pt-BR como padrão.
        conf.language = Language::from_locale(&locale_do_sistema());
        let _ = conf.save(&caminho_conf);
    }

    let log = Arc::new(LocalLog::new(
        base.join("logs").join("local.log"),
        2 * 1024 * 1024,
        3,
    ));
    let pause = PauseState::new(conf.paused);
    let perms = Arc::new(RwLock::new(FolderPermissions::from_saved(
        conf.folders.iter().cloned(),
    )));
    let mut permitidos = AllowedApps::from_saved(conf.apps.iter().cloned());
    permitidos.set_allow_all(conf.allow_all_apps);
    let apps = Arc::new(RwLock::new(permitidos));
    let vault: Arc<dyn TokenVault> = Arc::new(SystemVault::new());

    let confirmer = Arc::new(ShellConfirmer::new(app.clone()));
    let dispatcher = Arc::new(Dispatcher::new(
        perms.clone(),
        apps.clone(),
        platform::default_controller(),
        confirmer,
        pause.clone(),
        log.clone(),
        DispatcherOptions::default(),
    ));

    // Terminal: desligado por padrão; só liga se o usuário ligou antes.
    dispatcher.set_terminal(terminal_settings(&conf));

    // Ponte com a extensão do navegador: o código fica em arquivo próprio.
    let ext_code_path = base.join("ext-code");
    let codigo = browser_bridge::load_or_create_code(&ext_code_path)
        .or_else(|_| browser_bridge::generate_code())
        .map_err(|e| e.to_string())?;
    let bridge = BrowserBridge::new(codigo, Some(log.clone()));
    dispatcher.set_browser(Some(bridge.clone()));
    // Navegador humano: janela própria, no IP do usuário; ele conclui a verificação.
    dispatcher.set_web_human(Some(Arc::new(crate::web_window::WebWindow::new(
        app.clone(),
        crate::web_window::profile_dir(app),
    ))));
    let aviso = app.clone();
    bridge.set_change_hook(Some(Arc::new(move || emit_browser(&aviso))));

    let device = DeviceInfo {
        name: nome_do_computador(),
        os: std::env::consts::OS.to_string(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        locale: match conf.language {
            Language::PtBr => "pt-BR".to_string(),
            Language::En => "en".to_string(),
        },
    };

    Ok(AppState {
        config_path: caminho_conf,
        config: Mutex::new(conf),
        perms,
        apps,
        pause,
        log,
        vault,
        dispatcher,
        status: Arc::new(Mutex::new(Status::Idle)),
        device,
        client: Mutex::new(None),
        bridge,
        ext_code_path,
        bridge_server: Mutex::new(None),
        bridge_error: Mutex::new(None),
    })
}

/// (Re)liga o servidor local da extensão conforme a configuração atual.
pub fn restart_bridge(app: &AppHandle) {
    let estado = app.state::<AppState>();
    // Soltar o servidor antigo fecha a porta e derruba a extensão conectada.
    let anterior = estado
        .bridge_server
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .take();
    drop(anterior);
    *estado
        .bridge_error
        .lock()
        .unwrap_or_else(|p| p.into_inner()) = None;

    let (ligada, porta) = {
        let conf = estado.config.lock().unwrap_or_else(|p| p.into_inner());
        (conf.browser_bridge_enabled, conf.browser_bridge_port)
    };
    if ligada {
        match estado.bridge.start(porta) {
            Ok(servidor) => {
                *estado
                    .bridge_server
                    .lock()
                    .unwrap_or_else(|p| p.into_inner()) = Some(servidor);
            }
            Err(e) => {
                estado.note_error(&format!("[extensao] porta {porta} indisponível: {e}"));
                *estado
                    .bridge_error
                    .lock()
                    .unwrap_or_else(|p| p.into_inner()) = Some(e.to_string());
            }
        }
    }
    emit_browser(app);
}

/// Avisa a janela que o estado da extensão mudou.
pub fn emit_browser(app: &AppHandle) {
    if let Some(estado) = app.try_state::<AppState>() {
        let _ = app.emit("browser_status", estado.snapshot()["browser"].clone());
    }
}

/// (Re)inicia a conexão com o servidor conforme a configuração atual.
pub fn restart_client(app: &AppHandle) {
    let estado = app.state::<AppState>();
    let anterior = estado
        .client
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .take();
    if let Some(cliente) = anterior {
        cliente.shutdown();
    }

    let conf = estado
        .config
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .clone();
    if conf.server_url.is_empty() {
        *estado.status.lock().unwrap_or_else(|p| p.into_inner()) =
            Status::NeedsPairing(PairingReason::FirstRun);
        emit_status(app);
        return;
    }

    let sink: StatusSink = status_sink(app, estado.status.clone());
    let settings = ClientSettings::new(conf.server_url.clone(), estado.device.clone());
    let cliente = match Client::new(
        settings,
        estado.vault.clone(),
        estado.dispatcher.clone(),
        estado.pause.clone(),
        sink,
    ) {
        Ok(c) => c,
        Err(e) => {
            estado.note_error(&format!("[conexao] {e}"));
            *estado.status.lock().unwrap_or_else(|p| p.into_inner()) = Status::VaultFailed;
            emit_status(app);
            return;
        }
    };
    *estado.client.lock().unwrap_or_else(|p| p.into_inner()) = Some(cliente.clone());

    // O laço de conexão tem runtime próprio: a interface nunca espera a rede.
    std::thread::Builder::new()
        .name("cortex-desktop-conexao".into())
        .spawn(move || {
            let rt = match tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(e) => {
                    eprintln!("sem runtime tokio: {e}");
                    return;
                }
            };
            rt.block_on(cliente.run());
        })
        .ok();
}

/// Avisa a bandeja e a janela quando o estado da conexão muda.
fn status_sink(app: &AppHandle, status: Arc<Mutex<Status>>) -> StatusSink {
    let handle = app.clone();
    Arc::new(move |novo: Status| {
        *status.lock().unwrap_or_else(|p| p.into_inner()) = novo.clone();
        let idioma = handle
            .try_state::<AppState>()
            .map(|estado| estado.language())
            .unwrap_or(Language::PtBr);
        if let Some(bandeja) = handle.tray_by_id(crate::tray::TRAY_ID) {
            let texto = format!(
                "{}: {}",
                i18n::texts(idioma).app_name,
                i18n::status_label(idioma, &novo)
            );
            let _ = bandeja.set_tooltip(Some(&texto));
        }
        let _ = handle.emit("status", status_json(&novo));
    })
}

/// Reemite o status atual para a interface.
pub fn emit_status(app: &AppHandle) {
    if let Some(estado) = app.try_state::<AppState>() {
        let status = estado
            .status
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let _ = app.emit("status", status_json(&status));
    }
}

/// Locale do sistema na primeira execução ("pt-BR", "en-US").
fn locale_do_sistema() -> String {
    for chave in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(valor) = std::env::var(chave) {
            if !valor.trim().is_empty() {
                return valor;
            }
        }
    }
    if cfg!(target_os = "windows") {
        "en-US".to_string()
    } else {
        "pt-BR".to_string()
    }
}

/// Nome do computador, como o usuário reconhece no dashboard.
fn nome_do_computador() -> String {
    for chave in ["COMPUTERNAME", "HOSTNAME"] {
        if let Ok(valor) = std::env::var(chave) {
            if !valor.trim().is_empty() {
                return valor;
            }
        }
    }
    "computador".to_string()
}
