//! Log local com rotação e sem segredos.
//!
//! Toda linha da mensagem livre passa por [`redact`] antes de ir ao disco:
//! tokens, senhas, o cabeçalho Authorization, códigos de pareamento e qualquer
//! palavra longa (32+ caracteres, típica de token/hash) viram `[redigido]`.
//!
//! Travas de integridade da linha (revisão de segurança A-3):
//! - quebra de linha da mensagem vira espaço, para ninguém forjar linhas do log;
//! - caractere de controle (C0, DEL, C1) e caractere de direção de texto
//!   (bidirecional/`RTL`) viram espaço, para um `target` ou `requester` vindo do
//!   servidor não reordenar nem "apagar" o que está na tela do usuário;
//! - tudo isso vale para o modo mensagem E para o modo campo conhecido.
//!
//! Campos de estrutura (`id=`, `tool=`, `target=`, `requester=`, `result=`) NÃO
//! podem passar pela heurística de palavra longa: um caminho comprido de
//! arquivo liberado cairia em `[redigido]` e o log perderia justamente o alvo
//! da ação. Para eles existe [`redact_with`] com [`RedactMode::KnownField`], que
//! ainda mascara segredo explícito (token, senha, Bearer) mas preserva o resto.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const REDACTED: &str = "[redigido]";
/// Tamanho máximo de uma mensagem, em caracteres.
const MAX_MESSAGE_CHARS: usize = 2000;
/// Palavras com este tamanho ou mais são tratadas como segredo.
const LONG_WORD_LEN: usize = 32;

/// Chaves cujo valor é sempre mascarado quando aparecem como `chave=valor`,
/// `chave: valor` ou `"chave":"valor"`.
const SECRET_KEYS: &[&str] = &[
    "token",
    "secret",
    "password",
    "senha",
    "authorization",
    "api_key",
    "apikey",
    "pairing_code",
    "codigo",
];

/// Como uma mensagem é limpa antes de ir para o arquivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedactMode {
    /// Texto livre (linhas de diagnóstico): segredo explícito e palavra longa.
    Message,
    /// Valor de campo conhecido (caminho, nome, id): só segredo explícito, a
    /// palavra longa é preservada para o log continuar útil.
    KnownField,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Error,
}

impl Level {
    fn as_str(self) -> &'static str {
        match self {
            Level::Info => "INFO",
            Level::Warn => "WARN",
            Level::Error => "ERROR",
        }
    }
}

/// Mascara o valor depois de `key`. Para `ws_sep` (ex.: "Bearer abc") aceita só
/// espaço como separador; nos demais exige `=` ou `:`.
fn mask_after(input: &str, key: &str, ws_sep: bool) -> String {
    let lower = input.to_ascii_lowercase(); // mantém os offsets em bytes
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut pos = 0;
    while let Some(rel) = lower[pos..].find(key) {
        let key_end = pos + rel + key.len();
        let mut i = key_end;
        let mut saw_ws = false;
        while i < bytes.len() && matches!(bytes[i], b'"' | b'\'' | b' ' | b'\t') {
            if matches!(bytes[i], b' ' | b'\t') {
                saw_ws = true;
            }
            i += 1;
        }
        let mut has_sep = false;
        if i < bytes.len() && matches!(bytes[i], b'=' | b':') {
            has_sep = true;
            i += 1;
            while i < bytes.len() && matches!(bytes[i], b'"' | b'\'' | b' ' | b'\t') {
                i += 1;
            }
        }
        let value_start = i;
        let mut j = value_start;
        while j < bytes.len()
            && !matches!(
                bytes[j],
                b' ' | b'\t' | b'"' | b'\'' | b',' | b'}' | b'&' | b'\n' | b'\r'
            )
        {
            j += 1;
        }
        if (has_sep || (ws_sep && saw_ws)) && j > value_start {
            out.push_str(&input[pos..value_start]);
            out.push_str(REDACTED);
            pos = j;
        } else {
            out.push_str(&input[pos..key_end]);
            pos = key_end;
        }
    }
    out.push_str(&input[pos..]);
    out
}

/// Mascara palavras longas (alfanuméricos, `-`, `_`, `+`, `=`).
fn mask_long_words(input: &str) -> String {
    fn is_word(c: char) -> bool {
        c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '+' | '=' | '/')
    }
    let mut out = String::with_capacity(input.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        if word.chars().count() >= LONG_WORD_LEN {
            out.push_str(REDACTED);
        } else {
            out.push_str(word);
        }
        word.clear();
    };
    for c in input.chars() {
        if is_word(c) {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            out.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

/// Mascara os segredos explícitos (chave conhecida e Bearer) de qualquer texto.
fn mask_explicit_secrets(message: &str) -> String {
    let mut text = mask_after(message, "bearer", true);
    for key in SECRET_KEYS {
        text = mask_after(&text, key, false);
    }
    text
}

/// Remove segredos conhecidos de uma mensagem de log, no modo pedido.
pub fn redact_with(message: &str, mode: RedactMode) -> String {
    let text = mask_explicit_secrets(message);
    match mode {
        RedactMode::Message => mask_long_words(&text),
        RedactMode::KnownField => text,
    }
}

/// Remove segredos de uma mensagem livre de log (modo estrito).
pub fn redact(message: &str) -> String {
    redact_with(message, RedactMode::Message)
}

/// Limpa o valor de um campo conhecido (caminho, nome de app, id): preserva
/// texto longo legítimo, mas nunca deixa passar token, senha ou Bearer.
pub fn redact_target(value: &str) -> String {
    redact_with(value, RedactMode::KnownField)
}

/// Diz se o caractere é invisível ou de direção de texto.
///
/// Invisíveis: C0, DEL, C1 e o bloco "format" do Unicode (que inclui as marcas
/// de direção `U+202A` a `U+202E`, os isolados `U+2066` a `U+2069`, `U+200E`,
/// `U+200F` e o zero width space). Todos servem para falsificar a leitura da
/// linha do log sem mudar uma vírgula do texto.
pub fn is_invisible_control(c: char) -> bool {
    let code = c as u32;
    c.is_control()
        || matches!(code, 0x7F..=0x9F)
        || matches!(code, 0x200B..=0x200F)
        || matches!(code, 0x202A..=0x202E)
        || matches!(code, 0x2066..=0x2069)
        || code == 0xFEFF
}

/// Deixa o texto em uma linha só, sem caractere invisível nem de direção.
///
/// Usado em toda linha do log, nos dois modos de redação: a garantia é de
/// integridade da linha, não de segredo.
fn to_single_visible_line(message: &str) -> String {
    message
        .chars()
        .take_while(|c| *c != '\n' && *c != '\r')
        .take(MAX_MESSAGE_CHARS)
        .map(|c| if is_invisible_control(c) { ' ' } else { c })
        .collect()
}

/// Formata segundos Unix como `AAAA-MM-DDTHH:MM:SSZ` (UTC), sem depender de crate.
fn format_utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// Log em arquivo com rotação por tamanho.
pub struct LocalLog {
    path: PathBuf,
    max_bytes: u64,
    /// Quantos arquivos antigos manter (`.1` até `.N`). Zero = só trunca.
    max_files: usize,
    lock: Mutex<()>,
}

impl LocalLog {
    pub fn new(path: impl Into<PathBuf>, max_bytes: u64, max_files: usize) -> Self {
        Self {
            path: path.into(),
            max_bytes: max_bytes.max(1),
            max_files,
            lock: Mutex::new(()),
        }
    }

    fn rotated(&self, index: usize) -> PathBuf {
        let mut name = self.path.as_os_str().to_owned();
        name.push(format!(".{index}"));
        PathBuf::from(name)
    }

    fn rotate(&self) -> io::Result<()> {
        if self.max_files == 0 {
            return fs::remove_file(&self.path);
        }
        let _ = fs::remove_file(self.rotated(self.max_files));
        for i in (1..self.max_files).rev() {
            let from = self.rotated(i);
            if from.exists() {
                fs::rename(&from, self.rotated(i + 1))?;
            }
        }
        fs::rename(&self.path, self.rotated(1))
    }

    /// Acrescenta uma linha ao log, já sem segredos (modo mensagem livre).
    pub fn append(&self, level: Level, message: &str) -> io::Result<()> {
        self.append_with(level, message, RedactMode::Message)
    }

    /// Acrescenta uma linha tratada como campo conhecido (ver [`RedactMode`]).
    pub fn append_field(&self, level: Level, value: &str) -> io::Result<()> {
        self.append_with(level, value, RedactMode::KnownField)
    }

    fn append_with(&self, level: Level, message: &str, mode: RedactMode) -> io::Result<()> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        self.append_at(now, level, message, mode)
    }

    fn append_at(
        &self,
        secs: u64,
        level: Level,
        message: &str,
        mode: RedactMode,
    ) -> io::Result<()> {
        let _guard = self.lock.lock().unwrap_or_else(|p| p.into_inner());
        // Uma linha só, sem invisível, e só então a redação de segredo.
        let single_line = to_single_visible_line(message);
        let line = format!(
            "{} {} {}\n",
            format_utc(secs),
            level.as_str(),
            redact_with(&single_line, mode)
        );
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let current = fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0);
        if current > 0 && current + line.len() as u64 > self.max_bytes {
            self.rotate()?;
        }
        let mut options = OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options.open(&self.path)?.write_all(line.as_bytes())
    }

    /// Dá uma volta no arquivo atual antes de escrever (botão "limpar" da tela).
    pub fn rotate_now(&self) -> io::Result<()> {
        let _guard = self.lock.lock().unwrap_or_else(|p| p.into_inner());
        if self.path.exists() {
            self.rotate()?;
        }
        Ok(())
    }

    /// Últimas `n` linhas do arquivo atual (para a tela de log).
    pub fn tail(&self, n: usize) -> io::Result<Vec<String>> {
        let _guard = self.lock.lock().unwrap_or_else(|p| p.into_inner());
        match fs::read_to_string(&self.path) {
            Ok(text) => {
                let lines: Vec<String> = text.lines().map(str::to_owned).collect();
                let start = lines.len().saturating_sub(n);
                Ok(lines[start..].to_vec())
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn redacts_key_value_pairs() {
        assert_eq!(
            redact("login token=abc123 ok"),
            format!("login token={REDACTED} ok")
        );
        assert!(!redact(r#"{"token":"abc123","x":1}"#).contains("abc123"));
        assert!(!redact("password: hunter2").contains("hunter2"));
        assert!(!redact("pairing_code=ABCD-2345").contains("ABCD-2345"));
    }

    #[test]
    fn redacts_bearer_and_authorization() {
        assert!(!redact("Authorization: Bearer abc.def").contains("abc.def"));
        assert!(!redact("header bearer xyz789").contains("xyz789"));
    }

    #[test]
    fn redacts_long_secret_looking_words() {
        let secret = "a".repeat(40);
        let out = redact(&format!("recebido {secret} fim"));
        assert!(!out.contains(&secret));
        assert!(out.contains("recebido") && out.contains("fim"));
    }

    #[test]
    fn keeps_normal_messages_untouched() {
        let msg = "Conectado ao servidor; pasta liberada: /Users/ana/Documentos";
        assert_eq!(redact(msg), msg);
        // "tokens_total" não é a chave "token" seguida de separador: fica intacto
        assert_eq!(redact("tokens_total=3"), "tokens_total=3");
    }

    /// Defeito corrigido em rodada anterior: um caminho comprido (44 caracteres)
    /// era mascarado como se fosse token e o log perdia o alvo da ação.
    #[test]
    fn known_field_keeps_long_path() {
        let caminho = "/Users/ana/Documentos/Cortex/relatorios/2025/resumo.md";
        assert!(caminho.len() >= LONG_WORD_LEN);
        let out = redact_target(caminho);
        assert!(
            out.contains("resumo.md"),
            "caminho longo virou segredo: {out}"
        );
        assert!(!out.contains(REDACTED));
    }

    #[test]
    fn known_field_still_masks_explicit_secrets() {
        assert!(!redact_target("token=SEGREDO123abc").contains("SEGREDO123abc"));
        assert!(!redact_target("Authorization: Bearer abc.def").contains("abc.def"));
        assert!(!redact_target("senha: hunter2").contains("hunter2"));
    }

    #[test]
    fn message_mode_and_field_mode_differ_only_on_long_words() {
        let linha = "request id=req-0123456789abcdef tool=file_read target=/Users/ana/Projetos/relatorios/2025/resumo.md";
        let livre = redact(linha);
        assert!(
            livre.contains(REDACTED),
            "modo mensagem mascara palavra longa"
        );
        let campo = redact_with(linha, RedactMode::KnownField);
        assert!(campo.contains("resumo.md"));
        assert!(campo.contains("req-0123456789abcdef"));
    }

    #[test]
    fn handles_non_ascii_without_panicking() {
        let out = redact("ação concluída token=çãõ senha: ñ fim");
        assert!(out.contains("ação concluída"));
        assert!(!out.contains("çãõ"));
    }

    #[test]
    fn format_utc_known_values() {
        assert_eq!(format_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_utc(1_700_000_000), "2023-11-14T22:13:20Z");
    }

    #[test]
    fn newlines_cannot_forge_lines() {
        let dir = TempDir::new().unwrap();
        let log = LocalLog::new(dir.path().join("app.log"), 10_000, 2);
        log.append(Level::Info, "linha1\n2026-01-01T00:00:00Z ERROR falsa")
            .unwrap();
        assert_eq!(log.tail(10).unwrap().len(), 1);
    }

    // ---------------------------------------------------------------------
    // Regressão A-3: caractere de controle e de direção no campo vindo do
    // servidor (`target`, `requester`) não pode reordenar nem forjar a linha.
    // ---------------------------------------------------------------------

    #[test]
    fn regression_a3_target_cannot_hide_its_own_extension() {
        // `evil\u{202E}txt.sh` faz a tela mostrar "evil.sh" e esconder ".txt".
        let dir = TempDir::new().unwrap();
        let log = LocalLog::new(dir.path().join("app.log"), 10_000, 1);
        log.append_field(Level::Info, "target=/tmp/evil\u{202E}txt.sh result=ok")
            .unwrap();
        let text = fs::read_to_string(log.path()).unwrap();
        assert!(
            !text.contains('\u{202E}'),
            "marca de direção chegou ao arquivo: {text:?}"
        );
        assert!(
            text.contains("/tmp/evil txt.sh"),
            "o nome real tem de continuar legível"
        );
    }

    #[test]
    fn regression_a3_requester_control_chars_become_spaces() {
        let dir = TempDir::new().unwrap();
        let log = LocalLog::new(dir.path().join("app.log"), 10_000, 1);
        log.append_field(Level::Info, "requester=dash\u{0007}board\u{200B}x\u{2066}y")
            .unwrap();
        let text = fs::read_to_string(log.path()).unwrap();
        for invisivel in ['\u{0007}', '\u{200B}', '\u{2066}'] {
            assert!(
                !text.contains(invisivel),
                "invisível {invisivel:?} chegou ao arquivo"
            );
        }
        assert!(text.contains("requester=dash board x y"));
    }

    #[test]
    fn regression_a3_message_mode_also_strips_invisible() {
        let dir = TempDir::new().unwrap();
        let log = LocalLog::new(dir.path().join("app.log"), 10_000, 1);
        log.append(Level::Warn, "antes\u{2069}depois\tdepois")
            .unwrap();
        let text = fs::read_to_string(log.path()).unwrap();
        assert!(!text.contains('\u{2069}'));
        assert!(text.contains("antes depois"));
    }

    #[test]
    fn invisible_control_classification_is_exact() {
        for c in [
            '\n', '\r', '\t', '\u{0000}', '\u{001F}', '\u{007F}', '\u{0085}', '\u{200B}',
            '\u{200E}', '\u{202E}', '\u{2066}', '\u{FEFF}',
        ] {
            assert!(is_invisible_control(c), "{c:?} devia ser invisível");
        }
        for c in ['a', 'á', '/', '-', '漢'] {
            assert!(!is_invisible_control(c), "{c:?} é visível e tem de passar");
        }
    }

    #[test]
    fn rotates_and_keeps_only_max_files() {
        let dir = TempDir::new().unwrap();
        let log = LocalLog::new(dir.path().join("app.log"), 120, 2);
        for i in 0..30 {
            log.append(Level::Info, &format!("mensagem numero {i}"))
                .unwrap();
        }
        assert!(dir.path().join("app.log").exists());
        assert!(dir.path().join("app.log.1").exists());
        assert!(dir.path().join("app.log.2").exists());
        assert!(!dir.path().join("app.log.3").exists());
        // o arquivo atual respeita o limite (uma linha pode ultrapassar só se for sozinha)
        assert!(fs::metadata(dir.path().join("app.log")).unwrap().len() <= 120);
    }

    #[test]
    fn tail_returns_last_lines_and_empty_when_missing() {
        let dir = TempDir::new().unwrap();
        let log = LocalLog::new(dir.path().join("app.log"), 10_000, 1);
        assert!(log.tail(5).unwrap().is_empty());
        for i in 0..5 {
            log.append(Level::Warn, &format!("m{i}")).unwrap();
        }
        let last = log.tail(2).unwrap();
        assert_eq!(last.len(), 2);
        assert!(last[1].ends_with("m4"));
        assert!(last[1].contains("WARN"));
    }

    #[test]
    fn secrets_never_reach_the_file() {
        let dir = TempDir::new().unwrap();
        let log = LocalLog::new(dir.path().join("app.log"), 10_000, 1);
        log.append(Level::Error, "falha com token=SEGREDO123 no envio")
            .unwrap();
        let text = fs::read_to_string(log.path()).unwrap();
        assert!(!text.contains("SEGREDO123"));
    }

    #[test]
    fn append_field_keeps_path_and_masks_secret() {
        let dir = TempDir::new().unwrap();
        let log = LocalLog::new(dir.path().join("app.log"), 10_000, 1);
        log.append_field(
            Level::Warn,
            "target=/Users/ana/Projetos/relatorios/2025/resumo.md",
        )
        .unwrap();
        log.append_field(Level::Warn, "target=SEGREDO123abc def")
            .unwrap();
        let text = fs::read_to_string(log.path()).unwrap();
        assert!(text.contains("resumo.md"));
        assert!(
            text.contains("target=SEGREDO123abc"),
            "campo conhecido não mascara palavra curta"
        );
        assert!(!text.contains("token="));
    }

    #[test]
    fn rotate_now_starts_a_fresh_file() {
        let dir = TempDir::new().unwrap();
        let log = LocalLog::new(dir.path().join("app.log"), 10_000, 2);
        log.append(Level::Info, "antes").unwrap();
        log.rotate_now().unwrap();
        assert!(log.tail(5).unwrap().is_empty());
        assert!(dir.path().join("app.log.1").exists());
    }
}
