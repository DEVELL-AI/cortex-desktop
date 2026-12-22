//! Janela do "navegador humano": abre uma página pública numa janela própria do app,
//! no IP do usuário. Se o site pedir verificação, a janela aparece e o USUÁRIO conclui;
//! o app nunca resolve sozinho, não disfarça o navegador e não usa captcha de terceiros.
//! Ao ler o texto, a janela fecha. Perfil e cookies ficam só neste computador.
//!
//! Como o texto sai da página: um script injetado grava o resultado no fragmento (#)
//! da URL da própria janela e o Rust lê `window.url()`. Assim não é preciso liberar
//! IPC do Tauri para sites externos.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use cortex_desktop_core::web_human::{WebError, WebHumanLink, WebPage, WebRequest};
use percent_encoding::percent_decode_str;
use serde::Deserialize;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

const LABEL: &str = "web-humano";
/// Tempo de espera antes de mostrar a janela: muitos desafios passam sozinhos.
const SHOW_AFTER: Duration = Duration::from_secs(4);
const POLL: Duration = Duration::from_millis(300);
const MARK: &str = "__cx=";

/// Roda em toda página da janela. Só observa e escreve o resultado no fragmento.
const INIT_SCRIPT: &str = r##"
(function () {
  if (window.__cxHuman) return; window.__cxHuman = true;
  var last = "";
  function challenge() {
    var t = (document.title || "").toLowerCase();
    if (/just a moment|um momento|attention required|verificando|verifying|checking your browser/.test(t)) return true;
    if (document.querySelector('iframe[src*="challenges.cloudflare.com"], #challenge-form, #cf-challenge-running, .cf-turnstile')) return true;
    return false;
  }
  function tick() {
    try {
      if (location.protocol !== "http:" && location.protocol !== "https:") return;
      var out;
      if (challenge()) { out = { c: 1 }; }
      else if (document.readyState === "complete") {
        var txt = (document.body && document.body.innerText) || "";
        out = { c: 0, title: document.title || "", text: txt.slice(0, 70000) };
      } else { return; }
      var s = encodeURIComponent(JSON.stringify(out));
      if (s !== last) { last = s; history.replaceState(null, "", location.pathname + location.search + "#__cx=" + s); }
    } catch (e) {}
  }
  setInterval(tick, 700);
})();
"##;

#[derive(Deserialize)]
struct Reading {
    c: u8,
    #[serde(default)]
    title: String,
    #[serde(default)]
    text: String,
}

pub struct WebWindow {
    app: AppHandle,
    profile: PathBuf,
}

impl WebWindow {
    pub fn new(app: AppHandle, profile: PathBuf) -> Self {
        Self { app, profile }
    }

    fn close(&self) {
        if let Some(w) = self.app.get_webview_window(LABEL) {
            let _ = w.destroy();
        }
    }
}

fn read_fragment(url: &tauri::Url) -> Option<Reading> {
    let frag = url.fragment()?;
    let raw = frag.strip_prefix(MARK)?;
    let json = percent_decode_str(raw).decode_utf8().ok()?;
    serde_json::from_str(&json).ok()
}

impl WebHumanLink for WebWindow {
    fn fetch(
        &self,
        request: &WebRequest,
        deadline: Duration,
        should_stop: &dyn Fn() -> bool,
    ) -> Result<WebPage, WebError> {
        self.close();
        let alvo = request
            .url
            .parse::<tauri::Url>()
            .map_err(|e| WebError::Unavailable(e.to_string()))?;
        let _ = std::fs::create_dir_all(&self.profile);

        let janela = WebviewWindowBuilder::new(&self.app, LABEL, WebviewUrl::External(alvo))
            .title("Cortex: verificação do site")
            .inner_size(980.0, 720.0)
            .visible(false)
            .skip_taskbar(true)
            .data_directory(self.profile.clone())
            .initialization_script(INIT_SCRIPT)
            .on_navigation(|u| matches!(u.scheme(), "http" | "https"))
            .build()
            .map_err(|e| WebError::Unavailable(e.to_string()))?;

        let inicio = Instant::now();
        let mut mostrada = false;
        let mut desafio_desde: Option<Instant> = None;
        let resultado = loop {
            if should_stop() {
                break Err(WebError::Cancelled);
            }
            if inicio.elapsed() >= deadline {
                let url = janela.url().map(|u| u.to_string()).unwrap_or_default();
                break Ok(WebPage::NeedsValidation {
                    url: url.split('#').next().unwrap_or("").to_string(),
                    http: None,
                    title: janela.title().ok(),
                    message: "O site pediu verificação e ela não foi concluída a tempo.".into(),
                });
            }
            // Usuário fechou a janela: recusa.
            if self.app.get_webview_window(LABEL).is_none() {
                break Err(WebError::Declined);
            }
            if let Ok(u) = janela.url() {
                if let Some(r) = read_fragment(&u) {
                    if r.c == 0 {
                        let mut limpa = u.clone();
                        limpa.set_fragment(None);
                        break Ok(WebPage::Ok {
                            url: limpa.to_string(),
                            http: None,
                            title: if r.title.is_empty() { None } else { Some(r.title) },
                            text: r.text,
                        });
                    }
                    let desde = *desafio_desde.get_or_insert_with(Instant::now);
                    if !mostrada && desde.elapsed() >= SHOW_AFTER {
                        let _ = janela.show();
                        let _ = janela.set_focus();
                        mostrada = true;
                    }
                }
            }
            std::thread::sleep(POLL);
        };
        self.close();
        resultado
    }
}

/// Perfil persistente (cookies da verificação) dentro da pasta de dados do app.
pub fn profile_dir(app: &AppHandle) -> PathBuf {
    app.path()
        .app_data_dir()
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("web-humano")
}
