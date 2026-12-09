//! Implementações de [`AppController`] por sistema operacional.
//!
//! As funções de leitura da saída dos comandos (`parse_ps_output`,
//! `parse_tasklist_csv`) são puras e testadas em Linux. O que chama o sistema de
//! verdade só compila no Mac (`MacApps`) e no Windows (`WindowsApps`) e precisa
//! de teste em máquina real.
//!
//! Regras de segurança desta camada:
//! - nunca passa texto do servidor por um shell: sempre `Command` com argumentos
//!   separados;
//! - nomes de app já chegam validados (`valid_app_name`) e liberados pelo usuário;
//! - encerrar usa o PID lido da lista de processos, nunca o nome digitado.

#[allow(unused_imports)]
use std::path::Path;
use std::sync::Arc;

use crate::apps::{normalize_app_name, AppController, AppError, RunningApp, MAX_APPS_LISTED};

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
use crate::apps::UnsupportedApps;

/// Controlador do sistema em que o app está rodando.
pub fn default_controller() -> Arc<dyn AppController> {
    #[cfg(target_os = "macos")]
    {
        Arc::new(MacApps)
    }
    #[cfg(target_os = "windows")]
    {
        Arc::new(WindowsApps)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Arc::new(UnsupportedApps)
    }
}

/// Lê a saída de `ps -axo pid=,comm=` e devolve só os apps de janela (`.app`).
///
/// Cada linha é `  123 /Applications/Safari.app/Contents/MacOS/Safari`. O caminho
/// pode ter espaços, então só o primeiro campo (PID) é separado por espaço.
pub fn parse_ps_output(output: &str) -> Vec<RunningApp> {
    const MARKER: &str = ".app/Contents/MacOS/";
    let mut apps: Vec<RunningApp> = Vec::new();
    for line in output.lines() {
        let line = line.trim_start();
        let Some((pid_text, rest)) = line.split_once(char::is_whitespace) else {
            continue;
        };
        let Ok(pid) = pid_text.parse::<u32>() else {
            continue;
        };
        let rest = rest.trim_start();
        let Some(end) = rest.find(MARKER) else {
            continue;
        };
        let bundle_path = &rest[..end];
        // Ajudantes aninhados (`X.app/Contents/.../Y.app`) não são apps do usuário.
        if bundle_path.contains(".app/") {
            continue;
        }
        let name = bundle_path.rsplit('/').next().unwrap_or("").trim();
        if name.is_empty() {
            continue;
        }
        let key = normalize_app_name(name);
        if apps.iter().any(|a| normalize_app_name(&a.name) == key) {
            continue;
        }
        apps.push(RunningApp {
            name: name.to_owned(),
            pid: Some(pid),
        });
        if apps.len() >= MAX_APPS_LISTED {
            break;
        }
    }
    apps
}

/// Lê a saída de `tasklist /FO CSV /NH`: `"chrome.exe","1234","Console","1","90 K"`.
pub fn parse_tasklist_csv(output: &str) -> Vec<RunningApp> {
    let mut apps: Vec<RunningApp> = Vec::new();
    for line in output.lines() {
        let line = line.trim();
        if !line.starts_with('"') || !line.ends_with('"') || line.len() < 2 {
            continue;
        }
        let inner = &line[1..line.len() - 1];
        let mut fields = inner.split("\",\"");
        let (Some(image), Some(pid_text)) = (fields.next(), fields.next()) else {
            continue;
        };
        let Ok(pid) = pid_text.trim().parse::<u32>() else {
            continue;
        };
        let name = normalize_display(image);
        if name.is_empty() {
            continue;
        }
        let key = normalize_app_name(&name);
        if apps.iter().any(|a| normalize_app_name(&a.name) == key) {
            continue;
        }
        apps.push(RunningApp {
            name,
            pid: Some(pid),
        });
        if apps.len() >= MAX_APPS_LISTED {
            break;
        }
    }
    apps
}

/// Nome para mostrar: remove `.exe` e `.app` do fim, preservando a caixa.
fn normalize_display(name: &str) -> String {
    let trimmed = name.trim();
    let lower = trimmed.to_lowercase();
    for suffix in [".exe", ".app"] {
        if lower.ends_with(suffix) {
            return trimmed[..trimmed.len() - suffix.len()].trim().to_owned();
        }
    }
    trimmed.to_owned()
}

/// PIDs dos processos em execução cujo nome normalizado bate com `name`.
#[allow(dead_code)]
fn pids_for(running: &[RunningApp], name: &str) -> Vec<u32> {
    let key = normalize_app_name(name);
    running
        .iter()
        .filter(|r| normalize_app_name(&r.name) == key)
        .filter_map(|r| r.pid)
        .collect()
}

/// Roda um comando sem shell e devolve a saída padrão.
#[allow(dead_code)]
fn run_command(program: &str, args: &[&str]) -> Result<String, AppError> {
    use std::process::{Command, Stdio};
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| AppError::Failed(format!("{program}: {e}")))?;
    if !output.status.success() {
        return Err(AppError::Failed(format!(
            "{program} terminou com {}",
            output.status
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(target_os = "macos")]
pub struct MacApps;

#[cfg(target_os = "macos")]
impl AppController for MacApps {
    fn list_installed(&self) -> Result<Vec<String>, AppError> {
        let mut dirs: Vec<std::path::PathBuf> = vec![
            "/Applications".into(),
            "/Applications/Utilities".into(),
            "/System/Applications".into(),
            "/System/Applications/Utilities".into(),
        ];
        if let Some(home) = std::env::var_os("HOME") {
            dirs.push(std::path::PathBuf::from(home).join("Applications"));
        }
        let mut names: Vec<String> = Vec::new();
        for dir in dirs {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let file_name = entry.file_name().to_string_lossy().into_owned();
                if let Some(stem) = file_name.strip_suffix(".app") {
                    if !names.iter().any(|n| n == stem) {
                        names.push(stem.to_owned());
                    }
                }
            }
        }
        names.sort_by_key(|n| n.to_lowercase());
        names.truncate(MAX_APPS_LISTED);
        Ok(names)
    }

    fn list_running(&self) -> Result<Vec<RunningApp>, AppError> {
        Ok(parse_ps_output(&run_command(
            "ps",
            &["-axo", "pid=,comm="],
        )?))
    }

    fn open_app(&self, name: &str) -> Result<(), AppError> {
        let key = normalize_app_name(name);
        let installed = self.list_installed()?;
        let found = installed.iter().find(|n| normalize_app_name(n) == key);
        let Some(real_name) = found else {
            return Err(AppError::NotFound);
        };
        run_command("open", &["-a", real_name.as_str()]).map(|_| ())
    }

    fn open_url(&self, url: &str) -> Result<(), AppError> {
        run_command("open", &[url]).map(|_| ())
    }

    fn open_path(&self, path: &Path) -> Result<(), AppError> {
        let text = path.to_string_lossy().into_owned();
        run_command("open", &[text.as_str()]).map(|_| ())
    }

    fn close_app(&self, name: &str, force: bool) -> Result<(), AppError> {
        let pids = pids_for(&self.list_running()?, name);
        if pids.is_empty() {
            return Err(AppError::NotFound);
        }
        if force {
            for pid in pids {
                run_command("kill", &["-KILL", pid.to_string().as_str()])?;
            }
            return Ok(());
        }
        // O nome vai como argumento do script (item 1 of argv), nunca dentro do texto dele.
        let real_name = self
            .list_running()?
            .into_iter()
            .find(|r| normalize_app_name(&r.name) == normalize_app_name(name))
            .map(|r| r.name)
            .ok_or(AppError::NotFound)?;
        run_command(
            "osascript",
            &[
                "-e",
                "on run argv",
                "-e",
                "tell application (item 1 of argv) to quit",
                "-e",
                "end run",
                real_name.as_str(),
            ],
        )
        .map(|_| ())
    }
}

#[cfg(target_os = "windows")]
pub struct WindowsApps;

#[cfg(target_os = "windows")]
impl WindowsApps {
    /// Atalhos do Menu Iniciar: (nome, caminho do .lnk).
    fn start_menu_shortcuts() -> Vec<(String, std::path::PathBuf)> {
        let mut roots: Vec<std::path::PathBuf> = Vec::new();
        for var in ["PROGRAMDATA", "APPDATA"] {
            if let Some(base) = std::env::var_os(var) {
                roots.push(
                    std::path::PathBuf::from(base)
                        .join("Microsoft")
                        .join("Windows")
                        .join("Start Menu")
                        .join("Programs"),
                );
            }
        }
        let mut found: Vec<(String, std::path::PathBuf)> = Vec::new();
        for root in roots {
            Self::collect_shortcuts(&root, 0, &mut found);
        }
        found
    }

    fn collect_shortcuts(dir: &Path, depth: usize, out: &mut Vec<(String, std::path::PathBuf)>) {
        if depth > 3 || out.len() >= MAX_APPS_LISTED {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                Self::collect_shortcuts(&path, depth + 1, out);
            } else if path
                .extension()
                .map(|e| e.eq_ignore_ascii_case("lnk"))
                .unwrap_or(false)
            {
                if let Some(stem) = path.file_stem() {
                    out.push((stem.to_string_lossy().into_owned(), path.clone()));
                }
            }
        }
    }

    fn command(program: &str) -> std::process::Command {
        use std::os::windows::process::CommandExt;
        let mut cmd = std::process::Command::new(program);
        // CREATE_NO_WINDOW: não piscar janela de console.
        cmd.creation_flags(0x0800_0000);
        cmd
    }
}

#[cfg(target_os = "windows")]
impl AppController for WindowsApps {
    fn list_installed(&self) -> Result<Vec<String>, AppError> {
        let mut names: Vec<String> = Vec::new();
        for (name, _) in Self::start_menu_shortcuts() {
            if !names.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
                names.push(name);
            }
        }
        names.sort_by_key(|n| n.to_lowercase());
        names.truncate(MAX_APPS_LISTED);
        Ok(names)
    }

    fn list_running(&self) -> Result<Vec<RunningApp>, AppError> {
        let output = Self::command("tasklist")
            .args(["/FO", "CSV", "/NH"])
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| AppError::Failed(format!("tasklist: {e}")))?;
        Ok(parse_tasklist_csv(&String::from_utf8_lossy(&output.stdout)))
    }

    fn open_app(&self, name: &str) -> Result<(), AppError> {
        let key = normalize_app_name(name);
        let shortcut = Self::start_menu_shortcuts()
            .into_iter()
            .find(|(n, _)| normalize_app_name(n) == key);
        let Some((_, path)) = shortcut else {
            return Err(AppError::NotFound);
        };
        // `explorer.exe` devolve código 1 mesmo com sucesso: só confere se iniciou.
        Self::command("explorer.exe")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| AppError::Failed(format!("explorer: {e}")))
    }

    fn open_url(&self, url: &str) -> Result<(), AppError> {
        Self::command("explorer.exe")
            .arg(url)
            .spawn()
            .map(|_| ())
            .map_err(|e| AppError::Failed(format!("explorer: {e}")))
    }

    fn open_path(&self, path: &Path) -> Result<(), AppError> {
        Self::command("explorer.exe")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| AppError::Failed(format!("explorer: {e}")))
    }

    fn close_app(&self, name: &str, force: bool) -> Result<(), AppError> {
        let pids = pids_for(&self.list_running()?, name);
        if pids.is_empty() {
            return Err(AppError::NotFound);
        }
        for pid in pids {
            let mut cmd = Self::command("taskkill");
            if force {
                cmd.arg("/F");
            }
            cmd.arg("/PID").arg(pid.to_string());
            let status = cmd
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .map_err(|e| AppError::Failed(format!("taskkill: {e}")))?;
            if !status.success() && force {
                return Err(AppError::Failed("taskkill falhou".into()));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ps_output_with_spaces_and_dedup() {
        let output = "\
    1 /sbin/launchd
  501 /Applications/Safari.app/Contents/MacOS/Safari
  502 /Applications/Visual Studio Code.app/Contents/MacOS/Electron
  503 /Applications/Safari.app/Contents/Frameworks/Helper.app/Contents/MacOS/Helper
  504 /Applications/Safari.app/Contents/MacOS/Safari
lixo sem pid
";
        let apps = parse_ps_output(output);
        let names: Vec<&str> = apps.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, vec!["Safari", "Visual Studio Code"]);
        assert_eq!(apps[0].pid, Some(501));
        assert_eq!(apps[1].pid, Some(502));
    }

    #[test]
    fn parses_tasklist_csv() {
        let output = "\
\"System Idle Process\",\"0\",\"Services\",\"0\",\"8 K\"\r
\"chrome.exe\",\"1234\",\"Console\",\"1\",\"123,456 K\"\r
\"Chrome.exe\",\"1300\",\"Console\",\"1\",\"50 K\"\r
\"notepad.exe\",\"77\",\"Console\",\"1\",\"9 K\"\r
linha quebrada
";
        let apps = parse_tasklist_csv(output);
        let names: Vec<&str> = apps.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, vec!["System Idle Process", "chrome", "notepad"]);
        assert_eq!(apps[1].pid, Some(1234));
    }

    #[test]
    fn pids_match_by_normalized_name() {
        let running = vec![
            RunningApp {
                name: "Safari".into(),
                pid: Some(5),
            },
            RunningApp {
                name: "Notes".into(),
                pid: Some(6),
            },
        ];
        assert_eq!(pids_for(&running, "safari.app"), vec![5]);
        assert!(pids_for(&running, "Terminal").is_empty());
    }

    #[test]
    fn display_name_keeps_case() {
        assert_eq!(normalize_display("Code.EXE"), "Code");
        assert_eq!(normalize_display("Safari"), "Safari");
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    #[test]
    fn linux_controller_is_unsupported() {
        let controller = default_controller();
        assert_eq!(controller.list_installed(), Err(AppError::Unsupported));
    }
}
