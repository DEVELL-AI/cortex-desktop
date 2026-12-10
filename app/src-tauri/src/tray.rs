//! Bandeja do sistema: menu, ícone e atalho para a janela.
//!
//! A bandeja é a cara do app: com a janela fechada é por ela que o usuário vê o
//! estado, pausa, abre o registro e sai. O menu é remontado quando o idioma ou
//! a pausa mudam, por isso `rebuild`.

use cortex_desktop_core::config::Language;
use cortex_desktop_core::handlers::TerminalMode;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};

use crate::i18n;
use crate::state::AppState;

/// Identificador da bandeja (usado para trocar o tooltip do estado).
pub const TRAY_ID: &str = "main";

/// Rótulo do tooltip: nome do app e estado atual da conexão.
fn tooltip(app: &AppHandle, idioma: Language) -> String {
    let estado = app.state::<AppState>();
    let situacao = estado.status_text(idioma);
    let base = format!("{}: {}", i18n::texts(idioma).app_name, situacao);
    match terminal_warning(app, idioma) {
        Some(aviso) => format!("{base} | {aviso}"),
        None => base,
    }
}

/// Aviso visível enquanto o terminal (controle total) está ligado.
fn terminal_warning(app: &AppHandle, idioma: Language) -> Option<&'static str> {
    let textos = i18n::texts(idioma);
    match app.state::<AppState>().terminal_state() {
        (false, _) => None,
        (true, TerminalMode::Ask) => Some(textos.tray_terminal_ask),
        (true, TerminalMode::Run) => Some(textos.tray_terminal_run),
    }
}

/// Monta a bandeja com o idioma e o estado atuais.
pub fn build(app: &AppHandle) -> Result<(), String> {
    let idioma = app.state::<AppState>().language();
    let menu = menu_for(app, idioma)?;
    let icone = tauri::image::Image::from_bytes(include_bytes!("../icons/32x32.png"))
        .map_err(|e| format!("ícone da bandeja inválido: {e}"))?;

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icone)
        .tooltip(tooltip(app, idioma))
        .menu(&menu)
        // Clique esquerdo abre a janela; o menu fica no clique direito.
        .show_menu_on_left_click(false)
        .on_menu_event(|app, evento| match evento.id().as_ref() {
            "abrir" => show_main(app),
            "pausa" => toggle_pause(app),
            "registro" => open_log(app),
            "sair" => {
                crate::ENCERRAR_DE_VEZ.store(true, std::sync::atomic::Ordering::SeqCst);
                app.exit(0)
            }
            _ => {}
        })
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

/// Remonta o menu depois de mudar idioma ou pausa.
pub fn rebuild(app: &AppHandle) -> Result<(), String> {
    let idioma = app.state::<AppState>().language();
    let menu = menu_for(app, idioma)?;
    if let Some(bandeja) = app.tray_by_id(TRAY_ID) {
        bandeja.set_menu(Some(menu)).map_err(|e| e.to_string())?;
        let _ = bandeja.set_tooltip(Some(&tooltip(app, idioma)));
    }
    Ok(())
}

fn menu_for(app: &AppHandle, idioma: Language) -> Result<Menu<tauri::Wry>, String> {
    let textos = i18n::texts(idioma);
    let pausado = app.state::<AppState>().is_paused();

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
    let separador = PredefinedMenuItem::separator(app).map_err(|e| e.to_string())?;

    // Com o terminal ligado, a primeira linha do menu avisa (item sem ação).
    if let Some(aviso) = terminal_warning(app, idioma) {
        let linha = MenuItem::with_id(app, "terminal_aviso", aviso, false, None::<&str>)
            .map_err(|e| e.to_string())?;
        let separador_aviso = PredefinedMenuItem::separator(app).map_err(|e| e.to_string())?;
        return Menu::with_items(
            app,
            &[
                &linha,
                &separador_aviso,
                &abrir,
                &pausa,
                &separador,
                &registro,
                &sair,
            ],
        )
        .map_err(|e| e.to_string());
    }
    Menu::with_items(app, &[&abrir, &pausa, &separador, &registro, &sair])
        .map_err(|e| e.to_string())
}

/// Vira o estado de pausa pelo menu da bandeja.
fn toggle_pause(app: &AppHandle) {
    let estado = app.state::<AppState>();
    let novo = estado.pause.toggle();
    {
        let mut conf = estado.config.lock().unwrap_or_else(|p| p.into_inner());
        conf.paused = novo;
    }
    if let Err(e) = estado.save_config() {
        estado.note_error(&e);
    }
    if let Some(cliente) = estado
        .client
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .clone()
    {
        cliente.notify_pause_changed();
    }
    let _ = rebuild(app);
    // A janela se repinta sozinha ao receber o retrato novo.
    let _ = app.emit("status", estado.snapshot());
}

/// Abre a janela principal, se estiver escondida.
pub fn show_main(app: &AppHandle) {
    if let Some(janela) = app.get_webview_window("main") {
        let _ = janela.show();
        let _ = janela.unminimize();
        let _ = janela.set_focus();
    }
}

/// Abre a janela já rolada até o registro local.
fn open_log(app: &AppHandle) {
    show_main(app);
    let _ = app.emit("abrir-registro", ());
}
