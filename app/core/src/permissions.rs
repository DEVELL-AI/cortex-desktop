//! Pastas liberadas pelo usuário e resolução segura de caminhos.
//!
//! Regra de ouro: o app só toca em arquivos dentro de pastas que o usuário
//! liberou de forma explícita. Todo caminho vindo do servidor passa por
//! [`FolderPermissions::resolve`], que:
//!
//! 1. exige caminho absoluto e recusa qualquer componente `..` (checagem léxica,
//!    antes de tocar no disco);
//! 2. resolve symlinks (canonicaliza o ancestral existente mais profundo) e
//!    confere se o resultado está DENTRO de uma pasta liberada, comparando
//!    componente a componente (`/a/b` não casa com `/a/bc`);
//! 3. recusa symlink pendente e symlink que aponta para fora da pasta;
//! 4. recusa pastas e arquivos sensíveis mesmo dentro de pasta liberada;
//! 5. na escrita, nunca atravessa symlink no alvo final e só aceita criar um
//!    arquivo novo cuja pasta-mãe já existe.
//!
//! A permissão é verificada ANTES da existência: um caminho fora das pastas
//! liberadas devolve sempre [`PermissionError::OutsideAllowed`], nunca
//! "não encontrado", para não revelar o que existe fora das pastas liberadas.
//!
//! Lista de negação (revisão de segurança A-2). Ela é por PADRÃO e não por nome
//! exato, porque a revisão achou que `chave.pem`, `credentials.json`,
//! `.pgpass` e `~/Library/Keychains` passavam:
//! - pasta sensível: nome conhecido (`.ssh`, `.aws`, `.gnupg`, keychains...);
//! - arquivo sensível: nome exato conhecido, prefixo (`chave.pem`), sufixo
//!   (`.pem`, `.key`, `.p12`, `.kdbx`), ou par contendo `.env`;
//! - o que parece segredo mas NÃO é negado continua listado em
//!   [`is_allowed_despite_looking_sensitive`]: o usuário costuma liberar a pasta
//!   de Documents, e negar `chaves-do-imovel.docx` ali só atrapalharia.
//!
//! Limite conhecido: entre `resolve` e a abertura do arquivo o alvo pode ser
//! trocado (TOCTOU). O despachante reduz a janela conferindo o caminho de novo
//! DEPOIS de abrir o arquivo e antes de usar o descritor (`recheck`), e a
//! escrita recusa trocar pasta-mãe por symlink no meio do caminho.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use thiserror::Error;

/// Tipo de acesso pedido.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Read,
    Write,
}

/// Motivos de recusa. O shell traduz cada um para um código do protocolo
/// (`permission_denied`, `not_found`, `invalid_params`, `internal`).
#[derive(Debug, Error, PartialEq, Eq)]
pub enum PermissionError {
    #[error("o caminho precisa ser absoluto")]
    NotAbsolute,
    #[error("caminhos com '..' são recusados")]
    ParentComponent,
    #[error("caminho fora das pastas liberadas")]
    OutsideAllowed,
    #[error("pasta ou arquivo sensível não pode ser acessado")]
    Sensitive,
    #[error("symlink não permitido neste caminho")]
    Symlink,
    #[error("caminho não encontrado")]
    NotFound,
    #[error("pasta inválida para liberar")]
    InvalidFolder,
    #[error("erro de E/S: {0}")]
    Io(String),
}

/// Nomes de pasta sempre negados (comparação sem diferenciar maiúsculas).
///
/// `keychains` pega `~/Library/Keychains` no macOS; `.local/share/keyrings`
/// pega o chaveiro do Linux; `.secrets` e `secrets` cobrem o hábito de guardar
/// credencial em pasta com esse nome.
const SENSITIVE_DIRS: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".aws",
    ".kube",
    ".azure",
    ".docker",
    ".password-store",
    ".local/share/keyrings",
    "keychains",
    "keys",
    ".secrets",
    "secrets",
];

/// Extensões de arquivo que guardam chave privada ou credencial. Comparadas no
/// fim do nome, sem diferenciar maiúsculas.
const SENSITIVE_EXTENSIONS: &[&str] = &[
    "pem", "key", "p8", "p12", "pfx", "jks", "keystore", "kdbx", "ppk", "asc", "gpg", "ovpn",
    "kwallet", "keychain", "keyring", "tc",
];

/// Nomes exatos sempre negados (último componente do caminho).
const SENSITIVE_FILES: &[&str] = &[
    "id_rsa",
    "id_dsa",
    "id_ecdsa",
    "id_ed25519",
    ".netrc",
    "_netrc",
    ".git-credentials",
    ".pgpass",
    "credentials",
    "credentials.json",
    "service-account.json",
    "secrets.json",
    "secrets.yaml",
    "secrets.yml",
    ".htpasswd",
    "shadow",
];

/// Nomes exatos que parecem sensíveis mas são conteúdo normal do usuário.
///
/// Documento sobre chaves, imagem com extensão de chave: negar isso dentro de
/// uma pasta liberada só faria o produto parecer quebrado.
const SUPERSEDED_SENSITIVE_NAMES: &[&str] = &[
    "keynote",
    "keys",
    "keyhouse",
    "secretsanta",
    "credentials.md",
    "chaves.md",
    "chaves.docx",
    "chaves.pdf",
    "keys.txt",
    "keys.md",
    "keyboard.txt",
    "key-notes.md",
    "password.txt",
];

/// Diz se o nome (sem diferenciar maiúsculas) é de arquivo/pasta sensível.
///
/// Usada também pelo despachante para recusar `app_open` em caminho que parece
/// segredo, então a regra fica num lugar só.
pub fn is_sensitive_name(raw_name: &str) -> bool {
    let name = raw_name.to_lowercase();
    if name.is_empty() || name == "." || name == ".." {
        return false;
    }
    if SUPERSEDED_SENSITIVE_NAMES.contains(&name.as_str()) {
        return false;
    }
    if SENSITIVE_DIRS.contains(&name.as_str()) || SENSITIVE_FILES.contains(&name.as_str()) {
        return true;
    }
    // Arquivos de apresentação do Keynote podem terminar em `.key` sem serem
    // credenciais, por exemplo `keynote-abril.key`.
    if name.starts_with("keynote") && name.ends_with(".key") {
        return false;
    }
    // Segredo de ambiente: `.env`, `.env.local`, `app.env`, `prod.env`.
    if name == ".env" || name.starts_with(".env.") || name.ends_with(".env") {
        return true;
    }
    // `chave.pem`, `Chave.PEM`, `.db.key`.
    if let Some(ext) = Path::new(&name).extension().and_then(|e| e.to_str()) {
        if SENSITIVE_EXTENSIONS.contains(&ext) {
            return true;
        }
    }
    // Nome que só esconde o segredo por prefixo: `credentials-prod.json`.
    if name.starts_with("credentials")
        || name.starts_with("secrets.")
        || name.starts_with(".pgpass")
    {
        return true;
    }
    false
}

/// Conjunto de pastas liberadas. Guarda só caminhos já canonicalizados.
#[derive(Debug, Clone, Default)]
pub struct FolderPermissions {
    roots: Vec<PathBuf>,
}

impl FolderPermissions {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reconstrói a lista a partir do que está salvo na configuração.
    /// Pastas que não existem mais ou viraram inválidas são descartadas em
    /// silêncio (o usuário pode liberá-las de novo).
    pub fn from_saved<I: IntoIterator<Item = PathBuf>>(saved: I) -> Self {
        let mut perms = Self::new();
        for path in saved {
            let _ = perms.add_folder(&path);
        }
        perms
    }

    /// Pastas liberadas (canônicas), para a UI listar.
    pub fn folders(&self) -> &[PathBuf] {
        &self.roots
    }

    /// Libera uma pasta. Recusa raiz do sistema, não-pasta e pasta sensível.
    pub fn add_folder(&mut self, path: &Path) -> Result<PathBuf, PermissionError> {
        lexical_check(path)?;
        let canonical = fs::canonicalize(path).map_err(|_| PermissionError::InvalidFolder)?;
        if !canonical.is_dir() || canonical.parent().is_none() {
            return Err(PermissionError::InvalidFolder);
        }
        check_sensitive(&canonical)?;
        if !self.roots.contains(&canonical) {
            self.roots.push(canonical.clone());
        }
        Ok(canonical)
    }

    /// Remove uma pasta liberada. Devolve `true` se ela estava na lista.
    pub fn remove_folder(&mut self, path: &Path) -> bool {
        let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let before = self.roots.len();
        self.roots.retain(|r| r != &canonical && r != path);
        self.roots.len() != before
    }

    /// Resolve e autoriza um caminho pedido pelo servidor.
    ///
    /// Devolve o caminho real (canônico) que deve ser usado na operação.
    pub fn resolve(&self, requested: &Path, access: Access) -> Result<PathBuf, PermissionError> {
        lexical_check(requested)?;
        let (base, missing, final_is_symlink) = locate(requested)?;

        // Reconstrói o caminho completo: ancestral canônico + partes que ainda não existem.
        let mut full = base;
        for name in missing.iter().rev() {
            full.push(name);
        }

        // Permissão primeiro (antes de qualquer resposta sobre existência).
        let root = self
            .roots
            .iter()
            .find(|root| full.starts_with(root))
            .ok_or(PermissionError::OutsideAllowed)?;
        let relative = full
            .strip_prefix(root)
            .map_err(|_| PermissionError::OutsideAllowed)?;
        check_sensitive(relative)?;

        match access {
            Access::Read => {
                if !missing.is_empty() {
                    return Err(PermissionError::NotFound);
                }
            }
            Access::Write => {
                if final_is_symlink {
                    return Err(PermissionError::Symlink);
                }
                // Só cria arquivo novo se a pasta-mãe existe (no máximo 1 parte faltando).
                if missing.len() > 1 {
                    return Err(PermissionError::NotFound);
                }
            }
        }
        Ok(full)
    }
}

/// Checagem léxica: absoluto e sem `..`. Roda antes de tocar no disco.
fn lexical_check(path: &Path) -> Result<(), PermissionError> {
    if !path.is_absolute() {
        return Err(PermissionError::NotAbsolute);
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(PermissionError::ParentComponent);
    }
    Ok(())
}

/// Procura o ancestral existente mais profundo e o canonicaliza.
///
/// Devolve (caminho canônico do ancestral, partes faltantes em ordem inversa,
/// se o alvo final é um symlink).
fn locate(path: &Path) -> Result<(PathBuf, Vec<OsString>, bool), PermissionError> {
    let mut current = path.to_path_buf();
    let mut missing: Vec<OsString> = Vec::new();
    let mut final_is_symlink = false;
    loop {
        match fs::symlink_metadata(&current) {
            Ok(meta) => {
                let is_symlink = meta.file_type().is_symlink();
                if missing.is_empty() {
                    final_is_symlink = is_symlink;
                }
                return match fs::canonicalize(&current) {
                    Ok(canonical) => Ok((canonical, missing, final_is_symlink)),
                    // symlink pendente ou em laço
                    Err(_) if is_symlink => Err(PermissionError::Symlink),
                    Err(e) => Err(PermissionError::Io(e.to_string())),
                };
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let name = current
                    .file_name()
                    .ok_or(PermissionError::NotFound)?
                    .to_os_string();
                missing.push(name);
                if !current.pop() {
                    return Err(PermissionError::NotFound);
                }
            }
            Err(e) => return Err(PermissionError::Io(e.to_string())),
        }
    }
}

/// Nomes de segredo que valem mesmo como parte de um nome composto:
/// `.pgpass-prod`, `credentials-prod.json`, `secrets.yaml`.
fn is_sensitive_component(name: &str) -> bool {
    let lower = name.to_lowercase();
    // Pasta chamada `keys`/`secrets` é sensível mesmo com o nome na lista de
    // exceções, que existe para ARQUIVO (`keys.txt`, `keys.md`).
    if SENSITIVE_DIRS.contains(&lower.as_str()) {
        return true;
    }
    if is_sensitive_name(name) {
        return true;
    }
    matches!(
        lower.as_str(),
        "keychains" | "keyring" | "keyrings" | ".password-store" | "shadow" | "gshadow"
    )
}

/// Recusa componentes sensíveis (pastas em qualquer nível, arquivos no último).
fn check_sensitive(path: &Path) -> Result<(), PermissionError> {
    let names: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(n) => Some(n.to_string_lossy().to_lowercase()),
            _ => None,
        })
        .collect();
    for (i, name) in names.iter().enumerate() {
        // Dentro de uma pasta liberada, todo componente intermediário que parece
        // segredo é recusado (ex.: `secrets/planilha.csv`).
        if is_sensitive_component(name) && i + 1 < names.len() {
            return Err(PermissionError::Sensitive);
        }
        if i + 1 == names.len() && is_sensitive_name(name) {
            return Err(PermissionError::Sensitive);
        }
    }
    Ok(())
}

/// Diz se o caminho completo (não só o nome) tem cara de segredo.
///
/// Usada na confirmação de `app_open kind=path`: abrir `chave.pem` ou
/// `credentials.json` no app padrão expõe o conteúdo, então pede confirmação.
pub fn path_looks_sensitive(path: &Path) -> bool {
    let names: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(n) => Some(n.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    let Some((last, pastas)) = names.split_last() else {
        return false;
    };
    // Pasta no meio do caminho segue a regra de pasta; o último nome, a de arquivo.
    pastas.iter().any(|name| is_sensitive_component(name)) || is_sensitive_name(last)
}

/// Nomes que o usuário pode liberar apesar de parecerem sensíveis.
///
/// Existe para a interface explicar a recusa em vez de só mostrar erro seco.
pub fn is_allowed_despite_looking_sensitive(name: &str) -> bool {
    SUPERSEDED_SENSITIVE_NAMES.contains(&name.to_lowercase().as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    /// Cria uma pasta temporária liberada e devolve (permissões, raiz canônica, guarda).
    fn setup() -> (FolderPermissions, PathBuf, TempDir) {
        let dir = TempDir::new().unwrap();
        let mut perms = FolderPermissions::new();
        let root = perms.add_folder(dir.path()).unwrap();
        (perms, root, dir)
    }

    #[test]
    fn allows_existing_file_inside_folder() {
        let (perms, root, _g) = setup();
        fs::write(root.join("a.txt"), "oi").unwrap();
        let got = perms.resolve(&root.join("a.txt"), Access::Read).unwrap();
        assert_eq!(got, root.join("a.txt"));
    }

    #[test]
    fn rejects_relative_path() {
        let (perms, _root, _g) = setup();
        assert_eq!(
            perms.resolve(Path::new("a.txt"), Access::Read),
            Err(PermissionError::NotAbsolute)
        );
    }

    #[test]
    fn rejects_parent_component_even_if_it_stays_inside() {
        let (perms, root, _g) = setup();
        fs::create_dir(root.join("sub")).unwrap();
        let sneaky = root.join("sub").join("..").join("a.txt");
        assert_eq!(
            perms.resolve(&sneaky, Access::Read),
            Err(PermissionError::ParentComponent)
        );
    }

    #[test]
    fn rejects_path_outside_folders() {
        let (perms, _root, _g) = setup();
        let other = TempDir::new().unwrap();
        let file = other.path().join("x.txt");
        fs::write(&file, "x").unwrap();
        assert_eq!(
            perms.resolve(&file, Access::Read),
            Err(PermissionError::OutsideAllowed)
        );
    }

    #[test]
    fn outside_path_that_does_not_exist_is_denied_not_not_found() {
        let (perms, _root, _g) = setup();
        let other = TempDir::new().unwrap();
        let ghost = other.path().join("nao-existe.txt");
        assert_eq!(
            perms.resolve(&ghost, Access::Read),
            Err(PermissionError::OutsideAllowed)
        );
    }

    #[test]
    fn sibling_with_same_prefix_is_not_inside() {
        // /tmp/x/pasta liberada; /tmp/x/pasta-irma NÃO pode casar por prefixo de texto.
        let base = TempDir::new().unwrap();
        let allowed = base.path().join("pasta");
        let sibling = base.path().join("pasta-irma");
        fs::create_dir(&allowed).unwrap();
        fs::create_dir(&sibling).unwrap();
        fs::write(sibling.join("s.txt"), "s").unwrap();
        let mut perms = FolderPermissions::new();
        perms.add_folder(&allowed).unwrap();
        assert_eq!(
            perms.resolve(&sibling.join("s.txt"), Access::Read),
            Err(PermissionError::OutsideAllowed)
        );
    }

    #[test]
    fn read_missing_file_inside_is_not_found() {
        let (perms, root, _g) = setup();
        assert_eq!(
            perms.resolve(&root.join("nada.txt"), Access::Read),
            Err(PermissionError::NotFound)
        );
    }

    #[test]
    fn write_new_file_in_existing_folder_is_allowed() {
        let (perms, root, _g) = setup();
        let got = perms
            .resolve(&root.join("novo.txt"), Access::Write)
            .unwrap();
        assert_eq!(got, root.join("novo.txt"));
    }

    #[test]
    fn write_new_file_in_missing_subfolder_is_not_found() {
        let (perms, root, _g) = setup();
        let target = root.join("falta").join("novo.txt");
        assert_eq!(
            perms.resolve(&target, Access::Write),
            Err(PermissionError::NotFound)
        );
    }

    #[test]
    fn sensitive_folder_denied_even_inside_allowed_folder() {
        let (perms, root, _g) = setup();
        fs::create_dir(root.join(".ssh")).unwrap();
        fs::write(root.join(".ssh").join("config"), "x").unwrap();
        assert_eq!(
            perms.resolve(&root.join(".ssh").join("config"), Access::Read),
            Err(PermissionError::Sensitive)
        );
    }

    #[test]
    fn sensitive_files_denied() {
        let (perms, root, _g) = setup();
        fs::write(root.join(".env"), "SEGREDO=1").unwrap();
        fs::write(root.join("id_rsa"), "chave").unwrap();
        assert_eq!(
            perms.resolve(&root.join(".env"), Access::Read),
            Err(PermissionError::Sensitive)
        );
        assert_eq!(
            perms.resolve(&root.join("id_rsa"), Access::Read),
            Err(PermissionError::Sensitive)
        );
    }

    // -----------------------------------------------------------------
    // Regressão A-2: nomes que a revisão achou passando pela lista antiga.
    // -----------------------------------------------------------------

    #[test]
    fn regression_a2_private_key_by_extension_is_denied() {
        let (perms, root, _g) = setup();
        for nome in [
            "chave.pem",
            "server.KEY",
            "cert.p12",
            "store.pfx",
            "segredo.kdbx",
        ] {
            fs::write(root.join(nome), "x").unwrap();
            assert_eq!(
                perms.resolve(&root.join(nome), Access::Read),
                Err(PermissionError::Sensitive),
                "{nome} devia ser recusado"
            );
        }
    }

    #[test]
    fn regression_a2_credentials_json_and_pgpass_are_denied() {
        let (perms, root, _g) = setup();
        for nome in [
            "credentials.json",
            ".pgpass",
            ".git-credentials",
            "service-account.json",
        ] {
            fs::write(root.join(nome), "x").unwrap();
            assert_eq!(
                perms.resolve(&root.join(nome), Access::Read),
                Err(PermissionError::Sensitive),
                "{nome} devia ser recusado"
            );
        }
    }

    #[test]
    fn regression_a2_keychains_folder_inside_released_folder_is_denied() {
        let (perms, root, _g) = setup();
        // Caso do macOS: ~/Library/Keychains dentro de uma pasta liberada em ~/Library.
        let keychains = root.join("Keychains");
        fs::create_dir_all(&keychains).unwrap();
        fs::write(keychains.join("login.keychain-db"), "x").unwrap();
        assert_eq!(
            perms.resolve(&keychains.join("login.keychain-db"), Access::Read),
            Err(PermissionError::Sensitive)
        );
        // E a pasta em si também não pode ser liberada.
        let mut novo = FolderPermissions::new();
        assert_eq!(novo.add_folder(&keychains), Err(PermissionError::Sensitive));
    }

    #[test]
    fn regression_a2_sensitive_extension_also_blocks_write() {
        let (perms, root, _g) = setup();
        assert_eq!(
            perms.resolve(&root.join("chave.pem"), Access::Write),
            Err(PermissionError::Sensitive)
        );
    }

    #[test]
    fn normal_documents_are_not_denied_by_the_deny_list() {
        let (perms, root, _g) = setup();
        for nome in [
            "chaves-do-imovel.docx",
            "keynote-abril.key",
            "keys.txt",
            "checklist.md",
            "planilha.xlsx",
            "secretsanta.docx",
        ] {
            fs::write(root.join(nome), "x").unwrap();
            let got = perms.resolve(&root.join(nome), Access::Read);
            assert!(got.is_ok(), "{nome} devia passar, deu {got:?}");
        }
    }

    #[test]
    fn sensitive_name_helper_matches_the_rules() {
        for nome in [
            ".ssh",
            "chave.pem",
            ".env.local",
            "credentials-prod.json",
            "secrets.yaml",
        ] {
            assert!(is_sensitive_name(nome), "{nome} devia ser sensível");
        }
        for nome in ["notas.md", "foto.png", "chaves-do-imovel.docx", "keys.txt"] {
            assert!(!is_sensitive_name(nome), "{nome} não devia ser sensível");
        }
        assert!(is_allowed_despite_looking_sensitive("keys.txt"));
        assert!(!is_allowed_despite_looking_sensitive("secrets.yaml"));
    }

    #[test]
    fn path_looks_sensitive_sees_every_component() {
        assert!(path_looks_sensitive(Path::new(
            "/Users/ana/projeto/keys/planilha.csv"
        )));
        assert!(path_looks_sensitive(Path::new("/Users/ana/chave.pem")));
        assert!(!path_looks_sensitive(Path::new(
            "/Users/ana/Documentos/notas.md"
        )));
    }
}
