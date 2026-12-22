//! Núcleo do Cortex Desktop, sem nenhuma dependência do Tauri.
//!
//! Tudo que é lógica (permissões de pastas, pausa, log local, cofre do token,
//! configuração, protocolo, comandos e cliente WebSocket) fica aqui para que
//! `cargo test` rode em qualquer Linux, sem WebKit/GTK. O shell Tauri
//! (`src-tauri`) só liga estes módulos à interface.

pub mod apps;
pub mod backoff;
pub mod browser_bridge;
pub mod browser_tools;
pub mod client;
pub mod client_state_machine;
pub mod config;
pub mod handlers;
pub mod log;
pub mod pairing;
pub mod pause;
pub mod permissions;
pub mod platform;
pub mod protocol;
pub mod sanitize;
pub mod session;
pub mod terminal;
pub mod vault;
pub mod web_human;
