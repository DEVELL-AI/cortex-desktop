//! Casca Tauri do Cortex Desktop.
//!
//! O shell só liga o núcleo (`cortex-desktop-core`) à interface, à bandeja e ao
//! cofre do sistema. Toda a regra de segurança fica no núcleo, que é testado sem
//! Tauri. Nenhuma porta é aberta: o app só abre conexão de saída para o Cortex.

mod commands;
mod confirm;
mod i18n;
mod state;
mod tray;
mod vault_keyring;

use tauri::Manager;

/// Sobe a interface, a bandeja e a conexão.
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let handle = app.handle().clone();
            let estado = state::boot(&handle).map_err(Box::<dyn std::error::Error>::from)?;
            handle.manage(estado);
            tray::build(&handle).map_err(Box::<dyn std::error::Error>::from)?;
            state::restart_client(&handle);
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
            commands::forget_device,
            commands::show_window,
        ])
        .run(tauri::generate_context!())
        .expect("falha ao iniciar o Cortex Desktop");
}
