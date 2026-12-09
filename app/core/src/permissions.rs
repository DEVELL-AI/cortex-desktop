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
//! Limite conhecido: entre `resolve` e a abertura do arquivo o alvo pode ser
//! trocado (TOCTOU). Quem abre o arquivo deve conferir de novo, depois do
//! `open`, que o caminho real ainda está dentro da pasta liberada.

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
const SENSITIVE_DIRS: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".aws",
    ".kube",
    ".azure",
    ".docker",
    ".password-store",
    "keychains",
];

/// Nomes de arquivo sempre negados (só o último componente do caminho).
const SENSITIVE_FILES: &[&str] = &["id_rsa", "id_ed25519", "id_ecdsa", ".netrc"];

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
        if SENSITIVE_DIRS.contains(&name.as_str()) {
            return Err(PermissionError::Sensitive);
        }
        if i + 1 == names.len()
            && (SENSITIVE_FILES.contains(&name.as_str())
                || name == ".env"
                || name.starts_with(".env."))
        {
            return Err(PermissionError::Sensitive);
        }
    }
    Ok(())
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
        let got = perms.resolve(&root.join("novo.txt"), Access::Write).unwrap();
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
        fs::write(root.join("id_rsa"), "k").unwrap();
        assert_eq!(
            perms.resolve(&root.join(".env"), Access::Read),
            Err(PermissionError::Sensitive)
        );
        assert_eq!(
            perms.resolve(&root.join("id_rsa"), Access::Read),
            Err(PermissionError::Sensitive)
        );
    }

    #[test]
    fn add_folder_rejects_filesystem_root_and_files() {
        let mut perms = FolderPermissions::new();
        let root = if cfg!(windows) { Path::new("C:\\") } else { Path::new("/") };
        assert_eq!(perms.add_folder(root), Err(PermissionError::InvalidFolder));
        let dir = TempDir::new().unwrap();
        let file = dir.path().join("f.txt");
        fs::write(&file, "x").unwrap();
        assert_eq!(perms.add_folder(&file), Err(PermissionError::InvalidFolder));
        assert!(perms.folders().is_empty());
    }

    #[test]
    fn add_folder_is_idempotent_and_remove_works() {
        let dir = TempDir::new().unwrap();
        let mut perms = FolderPermissions::new();
        perms.add_folder(dir.path()).unwrap();
        perms.add_folder(dir.path()).unwrap();
        assert_eq!(perms.folders().len(), 1);
        assert!(perms.remove_folder(dir.path()));
        assert!(perms.folders().is_empty());
        assert!(!perms.remove_folder(dir.path()));
    }

    #[test]
    fn from_saved_drops_vanished_folders() {
        let dir = TempDir::new().unwrap();
        let keep = dir.path().to_path_buf();
        let gone = dir.path().join("sumiu");
        let perms = FolderPermissions::from_saved(vec![keep, gone]);
        assert_eq!(perms.folders().len(), 1);
    }

    #[cfg(unix)]
    mod unix_only {
        use super::*;
        use std::os::unix::fs::symlink;

        #[test]
        fn symlink_pointing_outside_is_denied() {
            let (perms, root, _g) = setup();
            let outside = TempDir::new().unwrap();
            fs::write(outside.path().join("segredo.txt"), "s").unwrap();
            symlink(outside.path(), root.join("atalho")).unwrap();
            let via_link = root.join("atalho").join("segredo.txt");
            assert_eq!(
                perms.resolve(&via_link, Access::Read),
                Err(PermissionError::OutsideAllowed)
            );
        }

        #[test]
        fn file_symlink_pointing_outside_is_denied() {
            let (perms, root, _g) = setup();
            let outside = TempDir::new().unwrap();
            let target = outside.path().join("segredo.txt");
            fs::write(&target, "s").unwrap();
            symlink(&target, root.join("link.txt")).unwrap();
            assert_eq!(
                perms.resolve(&root.join("link.txt"), Access::Read),
                Err(PermissionError::OutsideAllowed)
            );
        }

        #[test]
        fn dangling_symlink_is_denied() {
            let (perms, root, _g) = setup();
            symlink(root.join("nao-existe"), root.join("pendente")).unwrap();
            assert_eq!(
                perms.resolve(&root.join("pendente"), Access::Write),
                Err(PermissionError::Symlink)
            );
        }

        #[test]
        fn symlink_inside_folder_is_readable_but_never_writable() {
            let (perms, root, _g) = setup();
            fs::write(root.join("real.txt"), "r").unwrap();
            symlink(root.join("real.txt"), root.join("alias.txt")).unwrap();
            // leitura: segue o link e cai no arquivo real dentro da pasta
            assert_eq!(
                perms.resolve(&root.join("alias.txt"), Access::Read).unwrap(),
                root.join("real.txt")
            );
            // escrita: nunca atravessa symlink
            assert_eq!(
                perms.resolve(&root.join("alias.txt"), Access::Write),
                Err(PermissionError::Symlink)
            );
        }
    }
}
