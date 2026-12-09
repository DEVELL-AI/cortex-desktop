// Ponto de entrada do app. No Windows em release não abre janela de console.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    cortex_desktop_app_lib::run()
}
