//! Comandos que a interface do app chama (`invoke`).
//!
//! Todos devolvem o retrato atualizado do estado, para a janela nunca ficar
//! mostrando algo diferente do que o app realmente tem gravado. Nenhum comando
//! recebe segredo por parâmetro além do código de pareamento, que vai direto
//! para o cliente e nunca para o disco.

use std::path::PathBuf;
use std::time::Duration;

use cortex_desktop_core::apps::{normalize_app_name, valid_app_name};
use cortex_desktop_core::config::{validate_server_url, Language};
use cortex_desktop_core::handlers::TerminalMode;
use serde_json::Value;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_dialog::DialogExt;

use crate::confirm::{ask, ask_titled};
use crate::i18n;
use crate::state::{self, AppState};

/// Converte o idioma vindo da interface (string) para o enum do núcleo.
fn parse_language(language: &str) -> Result<Language, String> {
    match language {
        "pt-BR" => Ok(Language::PtBr),
        "en" => Ok(Language::En),
        outro => Err(format!("idioma desconhecido: {outro}")),
    }
}

/// Retrato completo do estado (status, pausa, idioma, pastas, apps, log).
#[tauri::command]
pub fn snapshot(state: State<'_, AppState>) -> Value {
    state.snapshot()
}

/// Últimas linhas do registro local.
#[tauri::command]
pub fn read_log(state: State<'_, AppState>, limit: usize) -> Vec<String> {
    state.tail_log(limit.clamp(1, 500))
}

/// Limpa o registro local (rotaciona o arquivo em vez de apagar em silêncio).
#[tauri::command]
pub fn clear_log(app: AppHandle) -> Result<Value, String> {
    let estado = app.state::<AppState>();
    estado.log.rotate_now().map_err(|e| e.to_string())?;
    Ok(app.state::<AppState>().snapshot())
}

/// Troca o idioma da interface e da bandeja.
#[tauri::command]
pub fn set_language(app: AppHandle, language: String) -> Result<Value, String> {
    let novo = parse_language(&language)?;
    {
        let estado = app.state::<AppState>();
        let mut conf = estado.config.lock().unwrap_or_else(|p| p.into_inner());
        conf.language = novo;
    }
    app.state::<AppState>().save_config()?;
    crate::tray::rebuild(&app)?;
    Ok(app.state::<AppState>().snapshot())
}

/// Grava o endereço do servidor Cortex e reconecta.
#[tauri::command]
pub fn set_server_url(app: AppHandle, url: String) -> Result<Value, String> {
    let limpo = url.trim().to_string();
    validate_server_url(&limpo).map_err(|e| e.to_string())?;
    {
        let estado = app.state::<AppState>();
        let mut conf = estado.config.lock().unwrap_or_else(|p| p.into_inner());
        conf.server_url = limpo;
    }
    app.state::<AppState>().save_config()?;
    state::restart_client(&app);
    Ok(app.state::<AppState>().snapshot())
}

/// Envia o código de pareamento `XXXX-XXXX` mostrado no dashboard.
#[tauri::command]
pub fn submit_pairing_code(app: AppHandle, code: String) -> Result<Value, String> {
    let cliente = {
        let estado = app.state::<AppState>();
        let guarda = estado.client.lock().unwrap_or_else(|p| p.into_inner());
        let copia = guarda.clone();
        drop(guarda);
        copia
    };
    let cliente = cliente.ok_or_else(|| "defina o endereço do servidor primeiro".to_string())?;
    cliente
        .submit_pairing_code(&code)
        .map_err(|e| e.to_string())?;
    Ok(app.state::<AppState>().snapshot())
}

/// Pausa ou retoma o app (nenhuma ação roda enquanto estiver pausado).
#[tauri::command]
pub fn set_paused(app: AppHandle, paused: bool) -> Result<Value, String> {
    let estado = app.state::<AppState>();
    estado.pause.set_paused(paused);
    {
        let mut conf = estado.config.lock().unwrap_or_else(|p| p.into_inner());
        conf.paused = paused;
    }
    estado.save_config()?;
    if let Some(cliente) = estado
        .client
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .clone()
    {
        cliente.notify_pause_changed();
    }
    crate::tray::rebuild(&app)?;
    Ok(app.state::<AppState>().snapshot())
}

/// Abre a janela do sistema para escolher uma pasta e devolve o caminho.
#[tauri::command]
pub async fn pick_folder(app: AppHandle) -> Result<Option<String>, String> {
    let (tx, rx) = std::sync::mpsc::channel::<Option<String>>();
    let alvo = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        alvo.dialog().file().pick_folder(move |escolhido| {
            let caminho = escolhido
                .and_then(|p| p.into_path().ok())
                .map(|p| p.display().to_string());
            let _ = tx.send(caminho);
        });
        rx.recv_timeout(Duration::from_secs(600)).unwrap_or(None)
    })
    .await
    .map_err(|e| e.to_string())
}

/// Libera uma pasta para o Cortex ler e gravar.
#[tauri::command]
pub fn add_folder(app: AppHandle, path: String) -> Result<Value, String> {
    let estado = app.state::<AppState>();
    let resolvido = {
        let mut perms = estado.perms.write().unwrap_or_else(|p| p.into_inner());
        perms
            .add_folder(std::path::Path::new(&path))
            .map_err(|e| e.to_string())?
    };
    {
        let mut conf = estado.config.lock().unwrap_or_else(|p| p.into_inner());
        if !conf.folders.contains(&resolvido) {
            conf.folders.push(resolvido);
        }
    }
    estado.save_config()?;
    Ok(app.state::<AppState>().snapshot())
}

/// Tira a pasta da lista liberada.
#[tauri::command]
pub fn remove_folder(app: AppHandle, path: String) -> Result<Value, String> {
    let estado = app.state::<AppState>();
    let alvo = PathBuf::from(path);
    {
        let mut perms = estado.perms.write().unwrap_or_else(|p| p.into_inner());
        perms.remove_folder(&alvo);
    }
    {
        let mut conf = estado.config.lock().unwrap_or_else(|p| p.into_inner());
        conf.folders.retain(|p| p != &alvo);
    }
    estado.save_config()?;
    Ok(app.state::<AppState>().snapshot())
}

/// Libera um app (nome como o usuário digita, guardado normalizado).
#[tauri::command]
pub fn add_app(app: AppHandle, name: String) -> Result<Value, String> {
    if !valid_app_name(&name) {
        return Err("nome de app inválido".to_string());
    }
    let estado = app.state::<AppState>();
    {
        let mut apps = estado.apps.write().unwrap_or_else(|p| p.into_inner());
        apps.add(&name);
    }
    let normalizado = normalize_app_name(&name);
    {
        let mut conf = estado.config.lock().unwrap_or_else(|p| p.into_inner());
        if !conf.apps.iter().any(|a| a == &normalizado) {
            conf.apps.push(normalizado);
        }
    }
    estado.save_config()?;
    Ok(app.state::<AppState>().snapshot())
}

/// Liga ou desliga o modo "liberar todos os apps" (a lista de bloqueio fixa
/// continua valendo). Ligar pede confirmação numa janela do sistema.
#[tauri::command]
pub fn set_allow_all_apps(app: AppHandle, enabled: bool) -> Result<Value, String> {
    if enabled {
        let idioma = app.state::<AppState>().language();
        let textos = i18n::texts(idioma);
        let pergunta = match idioma {
            Language::PtBr => "Liberar TODOS os apps para o Cortex abrir e fechar? Terminal, Senhas, Ajustes do Sistema e outros sensiveis continuam bloqueados.",
            Language::En => "Allow Cortex to open and close ALL apps? Terminal, Passwords, System Settings and other sensitive apps stay blocked.",
        };
        if !ask(&app, pergunta.to_string(), textos) {
            return Ok(app.state::<AppState>().snapshot());
        }
    }
    let estado = app.state::<AppState>();
    {
        let mut apps = estado.apps.write().unwrap_or_else(|p| p.into_inner());
        apps.set_allow_all(enabled);
    }
    {
        let mut conf = estado.config.lock().unwrap_or_else(|p| p.into_inner());
        conf.allow_all_apps = enabled;
    }
    estado.save_config()?;
    Ok(app.state::<AppState>().snapshot())
}

/// Liga ou desliga o terminal (controle total). LIGAR mostra um alerta forte
/// numa janela do sistema e só vale com a confirmação explícita; a página não
/// consegue ligar sozinha. Desligar volta a modalidade para "avisar antes".
#[tauri::command]
pub fn set_terminal_enabled(app: AppHandle, enabled: bool) -> Result<Value, String> {
    let estado = app.state::<AppState>();
    let (ligado, _) = estado.terminal_state();
    if enabled && !ligado {
        let textos = i18n::texts(estado.language());
        let confirmado = ask_titled(
            &app,
            textos.terminal_enable_title,
            textos.terminal_enable_text.to_string(),
            textos,
        );
        if !confirmado {
            return Ok(estado.snapshot());
        }
    }
    {
        let mut conf = estado.config.lock().unwrap_or_else(|p| p.into_inner());
        conf.terminal_enabled = enabled;
        if !enabled {
            conf.terminal_mode = "ask".to_string();
        }
    }
    estado.save_config()?;
    estado.apply_terminal();
    estado.note_warn(if enabled {
        "terminal LIGADO pelo usuario (controle total)"
    } else {
        "terminal desligado pelo usuario"
    });
    let _ = crate::tray::rebuild(&app);
    Ok(estado.snapshot())
}

/// Escolhe a modalidade do terminal: `ask` (avisar antes de cada comando) ou
/// `run` (apenas executar). Escolher `run` mostra um segundo alerta.
#[tauri::command]
pub fn set_terminal_mode(app: AppHandle, mode: String) -> Result<Value, String> {
    if mode != "ask" && mode != "run" {
        return Err(format!("modalidade desconhecida: {mode}"));
    }
    let estado = app.state::<AppState>();
    let (ligado, atual) = estado.terminal_state();
    if !ligado {
        return Err("terminal desligado".to_string());
    }
    if mode == "run" && atual != TerminalMode::Run {
        let textos = i18n::texts(estado.language());
        let confirmado = ask_titled(
            &app,
            textos.terminal_run_title,
            textos.terminal_run_text.to_string(),
            textos,
        );
        if !confirmado {
            return Ok(estado.snapshot());
        }
    }
    {
        let mut conf = estado.config.lock().unwrap_or_else(|p| p.into_inner());
        conf.terminal_mode = mode.clone();
    }
    estado.save_config()?;
    estado.apply_terminal();
    estado.note_warn(&format!("terminal: modalidade {mode}"));
    let _ = crate::tray::rebuild(&app);
    Ok(estado.snapshot())
}

/// Tira o app da lista liberada.
#[tauri::command]
pub fn remove_app(app: AppHandle, name: String) -> Result<Value, String> {
    let estado = app.state::<AppState>();
    {
        let mut apps = estado.apps.write().unwrap_or_else(|p| p.into_inner());
        apps.remove(&name);
    }
    let normalizado = normalize_app_name(&name);
    {
        let mut conf = estado.config.lock().unwrap_or_else(|p| p.into_inner());
        conf.apps.retain(|a| a != &normalizado);
    }
    estado.save_config()?;
    Ok(app.state::<AppState>().snapshot())
}

/// Esquece o dispositivo: apaga o token do cofre e exige novo pareamento.
#[tauri::command]
pub fn forget_device(app: AppHandle) -> Result<Value, String> {
    let idioma = app.state::<AppState>().language();
    let textos = i18n::texts(idioma);
    if !ask(&app, textos.forgot_text.to_string(), textos) {
        return Ok(app.state::<AppState>().snapshot());
    }
    let estado = app.state::<AppState>();
    estado.vault.delete().map_err(|e| e.to_string())?;
    {
        let mut conf = estado.config.lock().unwrap_or_else(|p| p.into_inner());
        conf.server_url.clear();
    }
    estado.save_config()?;
    state::restart_client(&app);
    Ok(app.state::<AppState>().snapshot())
}

/// Mostra a janela principal (usado pela bandeja e pela interface).
#[tauri::command]
pub fn show_window(app: AppHandle) {
    crate::tray::show_main(&app);
}

/// Diz se o app abre sozinho quando o computador liga.
#[tauri::command]
pub fn get_autostart(app: AppHandle) -> bool {
    app.autolaunch().is_enabled().unwrap_or(false)
}

/// Liga ou desliga a abertura automática ao iniciar o computador.
#[tauri::command]
pub fn set_autostart(app: AppHandle, enabled: bool) -> Result<bool, String> {
    let auto = app.autolaunch();
    if enabled {
        auto.enable().map_err(|e| e.to_string())?;
    } else {
        auto.disable().map_err(|e| e.to_string())?;
    }
    Ok(auto.is_enabled().unwrap_or(false))
}

/// Gera um código novo para a extensão. O código antigo deixa de valer e a
/// extensão conectada é desconectada na hora.
#[tauri::command]
pub fn regenerate_ext_code(app: AppHandle) -> Result<Value, String> {
    let estado = app.state::<AppState>();
    let novo = cortex_desktop_core::browser_bridge::generate_code().map_err(|e| e.to_string())?;
    cortex_desktop_core::browser_bridge::save_code(&estado.ext_code_path, &novo)
        .map_err(|e| e.to_string())?;
    estado.bridge.rotate_code(novo);
    state::emit_browser(&app);
    Ok(app.state::<AppState>().snapshot())
}

/// Liga ou desliga a ponte com a extensão e define a porta local.
#[tauri::command]
pub fn set_browser_bridge(app: AppHandle, enabled: bool, port: u16) -> Result<Value, String> {
    if port < 1024 {
        return Err("a porta deve estar entre 1024 e 65535".to_string());
    }
    {
        let estado = app.state::<AppState>();
        let mut conf = estado.config.lock().unwrap_or_else(|p| p.into_inner());
        conf.browser_bridge_enabled = enabled;
        conf.browser_bridge_port = port;
    }
    app.state::<AppState>().save_config()?;
    state::restart_bridge(&app);
    Ok(app.state::<AppState>().snapshot())
}
