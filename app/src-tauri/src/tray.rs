//! Bandeja do sistema: menu, ícone e atalho para a janela.
//!
//! A bandeja é a cara do app: com a janela fechada é por ela que o usuário vê o
//! estado, pausa, abre o registro e sai. O menu é remontado quando o idioma ou a
//! pausa mudam, por isso `rebuild`.

use cortex_desktop_core::config::Language;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};

use crate::i18n;
use crate::state::AppState;

/// Monta a bandeja com o idioma e o estado atuais.
pub fn build(app: &AppHandle) -> Result<(), String> {
    let (idioma, pausado, status) = {
        let estado = app.state::<AppState>();
        let status = estado
            .status
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        (estado.language(), estado.is_paused(), status)
    };
    let textos = i18n::texts(idioma);

    let abrir = MenuItem::with_id(app, "abrir", textos.show_window, true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let pausa = MenuItem::with_id(
        app,
        "pausa",
        if pausado { textos.resume } else { textos.pause },
        true,
        None::<&str>,
    )
    .map_err(|e| e.to_string())?;
    let registro = MenuItem::with_id(app, "registro", textos.open_log, true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let sair = MenuItem::with_id(app, "sair", textos.quit, true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let menu =
        Menu::with_items(app, &[&abrir, &pausa, &registro, &sair]).map_err(|e| e.to_string())?;

    let icone = app
        .default_window_icon()
        .cloned()
        .ok_or_else(|| "ícone do app não configurado".to_string())?;
    let dica = format!("Cortex Desktop: {}", i18n::status_label(idioma, &status));

    TrayIconBuilder::with_id("main")
        .icon(icone)
        // No Mac o ícone da bandeja é monocromático e segue o tema do sistema.
        .icon_as_template(cfg!(target_os = "macos"))
        .tooltip(dica)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, evento| on_menu(app, evento.id.as_ref()))
        .on_tray_icon_event(|bandeja, evento| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = evento
            {
                show_main(bandeja.app_handle());
            }
        })
        .build(app)
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Remonta a bandeja (idioma ou pausa mudaram).
pub fn rebuild(app: &AppHandle) -> Result<(), String> {
    app.remove_tray_by_id("main");
    build(app)
}

/// Ações do menu da bandeja.
fn on_menu(app: &AppHandle, id: &str) {
    match id {
        "abrir" => show_main(app),
        "pausa" => {
            let pausado = app.state::<AppState>().is_paused();
            let _ = crate::commands::set_paused(app.clone(), !pausado);
        }
        "registro" => {
            show_main(app);
            let _ = app.emit("abrir-registro", ());
        }
        "sair" => app.exit(0),
        _ => {}
    }
}

/// Mostra e traz para a frente a janela principal.
pub fn show_main(app: &AppHandle) {
    if let Some(janela) = app.get_webview_window("main") {
        let _ = janela.show();
        let _ = janela.unminimize();
        let _ = janela.set_focus();
    }
}

/// Texto do estado no idioma pedido (usado pela bandeja e pela janela).
#[allow(dead_code)]
pub fn rotulo_do_status(app: &AppHandle) -> String {
    let (idioma, status) = {
        let estado = app.state::<AppState>();
        let status = estado
            .status
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        (estado.language(), status)
    };
    i18n::status_label(idioma, &status)
}

/// Idioma atual, para quem monta texto fora do estado.
#[allow(dead_code)]
pub fn idioma(app: &AppHandle) -> Language {
    app.state::<AppState>().language()
}
