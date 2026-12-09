//! Script de build do shell Tauri.
//!
//! Só gera os metadados do Tauri (`tauri-build`). O núcleo (`../core`) é uma
//! crate separada, sem Tauri, para que `cargo test` rode no Linux sem WebKit.

fn main() {
    tauri_build::build()
}
