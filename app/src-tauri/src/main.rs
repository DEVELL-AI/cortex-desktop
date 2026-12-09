//! Binário do Cortex Desktop: só chama a casca.
//!
//! No Windows a janela não abre console (windows_subsystem), porque o app vive
//! na bandeja.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    cortex_desktop::run();
}
