//! Casca Tauri do Cortex Desktop.
//!
//! O shell só liga o núcleo (`cortex-desktop-core`) à interface, à bandeja e ao
//! cofre do sistema. Toda a regra de segurança fica no núcleo, que é testado sem
//! Tauri. A única porta aberta é a da extensão do navegador, só em 127.0.0.1.

mod commands;
mod confirm;
mod i18n;
mod state;
mod tray;
mod vault_keyring;
mod web_window;

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::Manager;

/// Só vira `true` quando o usuário escolhe "Encerrar de vez" na bandeja.
/// Qualquer outro pedido de saída (Cmd+Q, menu do app) é recusado.
pub static ENCERRAR_DE_VEZ: AtomicBool = AtomicBool::new(false);

/// Sobe a interface, a bandeja e a conexão.
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .setup(|app| {
            // macOS: app só de barra superior. Sem ícone no Dock; a janela abre
            // pelo ícone da barra. (O Info.plist com LSUIElement evita o piscar
            // do Dock na abertura; aqui garantimos o mesmo em tempo de execução.)
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            let handle = app.handle().clone();
            let estado = state::boot(&handle).map_err(Box::<dyn std::error::Error>::from)?;
            handle.manage(estado);
            tray::build(&handle).map_err(Box::<dyn std::error::Error>::from)?;
            state::restart_client(&handle);
            state::restart_bridge(&handle);
            Ok(())
        })
        .on_window_event(|janela, evento| {
            // Fechar a janela não encerra o app: ele continua na bandeja.
            if let tauri::WindowEvent::CloseRequested { api, .. } = evento {
                api.prevent_close();
                let _ = janela.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::snapshot,
            commands::read_log,
            commands::clear_log,
            commands::set_language,
            commands::set_server_url,
            commands::submit_pairing_code,
            commands::set_paused,
            commands::pick_folder,
            commands::add_folder,
            commands::remove_folder,
            commands::add_app,
            commands::remove_app,
            commands::set_allow_all_apps,
            commands::get_autostart,
            commands::set_autostart,
            commands::forget_device,
            commands::show_window,
            commands::regenerate_ext_code,
            commands::set_browser_bridge,
            commands::set_terminal_enabled,
            commands::set_terminal_mode,
        ])
        .build(tauri::generate_context!())
        .expect("falha ao iniciar o Cortex Desktop")
        .run(|_app, evento| {
            // Cmd+Q e o "Sair" do menu do app não encerram: o app segue na barra
            // superior, e só ali existe "Encerrar de vez".
            if let tauri::RunEvent::ExitRequested { api, .. } = evento {
                if !ENCERRAR_DE_VEZ.load(Ordering::SeqCst) {
                    api.prevent_exit();
                }
            }
        });
}
