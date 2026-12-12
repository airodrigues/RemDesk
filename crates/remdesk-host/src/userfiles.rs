//! Ler e gravar arquivos com a conta do dono que está na tela.
//!
//! No serviço (conta do sistema), cada operação com caminho se passa pela conta da sessão à
//! vista (`WTSQueryUserToken`) e volta logo depois: o RemDesk nunca lê nem grava com mais
//! direitos que o dono. No programa comum ele já é o dono e não troca de conta.

use std::fs::File;
use std::io::Write;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use remdesk_host_core::files::{unique_name, Entry};
use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{ImpersonateLoggedOnUser, RevertToSelf};
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVE_FILE_FLAGS};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::RemoteDesktop::{WTSGetActiveConsoleSessionId, WTSQueryUserToken};
use windows::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, KNOWN_FOLDER_FLAG};

/// A pasta dentro de Downloads onde os arquivos chegam.
pub const FOLDER: &str = "RemDesk";
/// O fim do nome enquanto o arquivo ainda está chegando.
pub const PART: &str = ".remdesk-parte";

const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

/// Uma parte mais velha que isto é de um envio que morreu (queda de energia, programa parado).
const STALE_PART: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// Apaga as partes esquecidas na pasta.
fn sweep_parts(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > STALE_PART);
        if old && e.file_name().to_string_lossy().ends_with(PART) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum FileError {
    /// Ninguém na conta do Windows (tela de login).
    NoUser,
    /// `Downloads\RemDesk` não é uma pasta comum (um atalho de pasta, por exemplo).
    NotFolder,
    /// O arquivo não existe mais.
    Gone,
    Io(String),
}

impl FileError {
    pub fn message(&self) -> &'static str {
        match self {
            FileError::NoUser => "Entre na conta do Windows para passar arquivos.",
            FileError::NotFolder => {
                "A pasta Downloads\\RemDesk do desktop não é uma pasta comum; nada foi gravado."
            }
            FileError::Gone => "O arquivo não existe mais no desktop.",
            FileError::Io(_) => "Não consegui ler ou gravar o arquivo no desktop.",
        }
    }
}

fn io(e: impl std::fmt::Display) -> FileError {
    FileError::Io(e.to_string())
}

pub trait UserFiles: Send + Sync {
    /// Prepara um arquivo novo em `Downloads\RemDesk` (nome já limpo).
    fn create_upload(&self, name: &str) -> Result<Box<dyn UploadSink>, FileError>;
    /// O que há em cada caminho (pula o que não dá para ler).
    fn stat(&self, paths: &[PathBuf]) -> Vec<Entry>;
    /// Abre para ler; devolve o arquivo e o tamanho.
    fn open_read(&self, path: &Path) -> Result<(File, u64), FileError>;
    /// Os arquivos copiados agora na área de transferência do dono; `None` se não há lista.
    fn copied_files(&self) -> Result<Option<Vec<PathBuf>>, FileError>;
}

pub trait UploadSink: Send {
    fn write(&mut self, buf: &[u8]) -> Result<(), FileError>;
    /// Fecha e dá o nome final (sem sobrescrever nada); devolve o caminho.
    fn finish(self: Box<Self>) -> Result<PathBuf, FileError>;
}

/// O token da conta da sessão à vista.
pub(crate) struct UserToken(pub(crate) HANDLE);

// SAFETY: o identificador do token pode ser usado de qualquer thread.
unsafe impl Send for UserToken {}
unsafe impl Sync for UserToken {}

impl Drop for UserToken {
    fn drop(&mut self) {
        // SAFETY: o identificador é nosso e fechado uma vez só.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub(crate) fn session_token() -> Result<UserToken, FileError> {
    // SAFETY: sem argumentos; e o token devolvido passa a ser nosso.
    unsafe {
        let s = WTSGetActiveConsoleSessionId();
        if s == u32::MAX {
            return Err(FileError::NoUser);
        }
        let mut h = HANDLE::default();
        WTSQueryUserToken(s, &mut h).map_err(|_| FileError::NoUser)?;
        Ok(UserToken(h))
    }
}

/// Volta a thread à conta do processo quando sai de escopo, mesmo num pânico. Se o Windows
/// não deixar voltar, o processo para: uma thread do pool nunca segue com a conta do dono.
struct Revert;

impl Drop for Revert {
    fn drop(&mut self) {
        // SAFETY: sem argumentos.
        if unsafe { RevertToSelf() }.is_err() {
            std::process::abort();
        }
    }
}

/// Roda `f` com a conta do token (nesta thread) e volta à do processo.
fn as_user<R>(tok: Option<&UserToken>, f: impl FnOnce() -> R) -> Result<R, FileError> {
    let Some(t) = tok else { return Ok(f()) };
    // SAFETY: o token é válido enquanto `t` existe; o `Revert` devolve a thread no fim.
    unsafe { ImpersonateLoggedOnUser(t.0) }.map_err(io)?;
    let _back = Revert;
    Ok(f())
}

fn downloads(tok: Option<&UserToken>) -> Result<PathBuf, FileError> {
    // SAFETY: o caminho devolvido é lido e liberado aqui.
    unsafe {
        let p: PWSTR =
            SHGetKnownFolderPath(&FOLDERID_Downloads, KNOWN_FOLDER_FLAG(0), tok.map(|t| t.0))
                .map_err(io)?;
        let s = p.to_string().map_err(io);
        CoTaskMemFree(Some(p.0 as _));
        Ok(PathBuf::from(s?))
    }
}

/// Renomeia sem sobrescrever (o `std::fs::rename` do Windows sobrescreve).
fn rename_new(from: &Path, to: &Path) -> std::io::Result<()> {
    // SAFETY: os dois caminhos vivem até o fim da chamada.
    unsafe {
        MoveFileExW(
            &HSTRING::from(from.as_os_str()),
            &HSTRING::from(to.as_os_str()),
            MOVE_FILE_FLAGS(0),
        )
    }
    .map_err(|e| std::io::Error::other(e.to_string()))
}

/// Arquivos do disco: no programa comum (sem troca de conta) ou no serviço (`session`).
pub struct DiskFiles {
    /// Só nos testes: no lugar da pasta Downloads.
    root: Option<PathBuf>,
    session: bool,
}

impl DiskFiles {
    /// O programa comum: já é o dono.
    pub fn plain() -> DiskFiles {
        DiskFiles {
            root: None,
            session: false,
        }
    }

    /// O serviço: se passa pela conta da sessão à vista.
    pub fn session_user() -> DiskFiles {
        DiskFiles {
            root: None,
            session: true,
        }
    }

    #[cfg(test)]
    pub fn with_root(root: PathBuf) -> DiskFiles {
        DiskFiles {
            root: Some(root),
            session: false,
        }
    }

    fn token(&self) -> Result<Option<Arc<UserToken>>, FileError> {
        Ok(if self.session {
            Some(Arc::new(session_token()?))
        } else {
            None
        })
    }

    fn folder(&self, tok: Option<&UserToken>) -> Result<PathBuf, FileError> {
        let base = match &self.root {
            Some(r) => r.clone(),
            None => downloads(tok)?,
        };
        let dir = base.join(FOLDER);
        std::fs::create_dir_all(&dir).map_err(io)?;
        let m = std::fs::symlink_metadata(&dir).map_err(io)?;
        if !m.is_dir() || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(FileError::NotFolder);
        }
        Ok(dir)
    }
}

fn taken(dir: &Path, n: &str) -> bool {
    dir.join(n).exists() || dir.join(format!("{n}{PART}")).exists()
}

impl UserFiles for DiskFiles {
    fn create_upload(&self, name: &str) -> Result<Box<dyn UploadSink>, FileError> {
        let tok = self.token()?;
        let (dir, name, part, file) = as_user(tok.as_deref(), || {
            let dir = self.folder(tok.as_deref())?;
            sweep_parts(&dir);
            let name = unique_name(name, |n| taken(&dir, n));
            let part = dir.join(format!("{name}{PART}"));
            let file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&part)
                .map_err(io)?;
            Ok::<_, FileError>((dir, name, part, file))
        })??;
        Ok(Box::new(DiskSink {
            file: Some(file),
            dir,
            name,
            part,
            tok,
            done: false,
        }))
    }

    fn stat(&self, paths: &[PathBuf]) -> Vec<Entry> {
        let Ok(tok) = self.token() else {
            return Vec::new();
        };
        as_user(tok.as_deref(), || {
            paths
                .iter()
                .filter_map(|p| {
                    let m = std::fs::metadata(p).ok()?;
                    Some(Entry {
                        path: p.clone(),
                        name: p.file_name()?.to_string_lossy().into_owned(),
                        size: if m.is_dir() { 0 } else { m.len() },
                        is_dir: m.is_dir(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
    }

    fn copied_files(&self) -> Result<Option<Vec<PathBuf>>, FileError> {
        if self.root.is_some() {
            // nos testes, nunca a área de transferência de verdade
            return Ok(None);
        }
        if self.session {
            let tok = session_token()?;
            return crate::clipreader::read_as_user(tok.0).map_err(io);
        }
        crate::clipboard::read_files_checked().map_err(io)
    }

    fn open_read(&self, path: &Path) -> Result<(File, u64), FileError> {
        let tok = self.token()?;
        as_user(tok.as_deref(), || {
            let f = File::open(path).map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => FileError::Gone,
                _ => io(e),
            })?;
            let m = f.metadata().map_err(io)?;
            if !m.is_file() {
                return Err(FileError::Gone);
            }
            Ok((f, m.len()))
        })?
    }
}

struct DiskSink {
    file: Option<File>,
    dir: PathBuf,
    name: String,
    part: PathBuf,
    tok: Option<Arc<UserToken>>,
    done: bool,
}

impl UploadSink for DiskSink {
    fn write(&mut self, buf: &[u8]) -> Result<(), FileError> {
        let f = self.file.as_mut().ok_or_else(|| io("arquivo fechado"))?;
        f.write_all(buf).map_err(io)
    }

    fn finish(mut self: Box<Self>) -> Result<PathBuf, FileError> {
        if let Some(f) = self.file.take() {
            f.sync_all().map_err(io)?;
        }
        let (dir, part, tok) = (self.dir.clone(), self.part.clone(), self.tok.clone());
        let name = self.name.clone();
        let path = as_user(tok.as_deref(), || {
            // outro arquivo com o mesmo nome pode ter aparecido enquanto este chegava
            let final_name = unique_name(&name, |n| dir.join(n).exists());
            let to = dir.join(final_name);
            rename_new(&part, &to).map(|_| to).map_err(io)
        })??;
        self.done = true;
        Ok(path)
    }
}

impl Drop for DiskSink {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        self.file.take();
        let part = self.part.clone();
        let _ = as_user(self.tok.as_deref(), || std::fs::remove_file(part));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("remdesk-files-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn grava_com_nome_provisorio_e_renomeia_no_fim() {
        let r = root("fim");
        let f = DiskFiles::with_root(r.clone());
        let mut s = f.create_upload("a.txt").unwrap();
        s.write(b"abc").unwrap();
        assert!(r.join(FOLDER).join(format!("a.txt{PART}")).exists());
        let p = s.finish().unwrap();
        assert_eq!(p, r.join(FOLDER).join("a.txt"));
        assert_eq!(std::fs::read(&p).unwrap(), b"abc");
        assert!(!r.join(FOLDER).join(format!("a.txt{PART}")).exists());
    }

    #[test]
    fn desistir_apaga_o_provisorio() {
        let r = root("desiste");
        let f = DiskFiles::with_root(r.clone());
        let mut s = f.create_upload("b.txt").unwrap();
        s.write(b"x").unwrap();
        drop(s);
        assert_eq!(std::fs::read_dir(r.join(FOLDER)).unwrap().count(), 0);
    }

    #[test]
    fn nunca_sobrescreve() {
        let r = root("sobre");
        let f = DiskFiles::with_root(r.clone());
        std::fs::create_dir_all(r.join(FOLDER)).unwrap();
        std::fs::write(r.join(FOLDER).join("c.txt"), b"velho").unwrap();
        let s = f.create_upload("c.txt").unwrap();
        let p = s.finish().unwrap();
        assert_eq!(p.file_name().unwrap(), "c (2).txt");
        assert_eq!(
            std::fs::read(r.join(FOLDER).join("c.txt")).unwrap(),
            b"velho"
        );
    }

    #[test]
    fn pasta_remdesk_que_e_atalho_e_recusada() {
        let r = root("juncao");
        let alvo = r.join("alvo");
        std::fs::create_dir_all(&alvo).unwrap();
        let ok = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(r.join(FOLDER))
            .arg(&alvo)
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "mklink /J falhou");
        let f = DiskFiles::with_root(r.clone());
        assert_eq!(f.create_upload("d.txt").err(), Some(FileError::NotFolder));
        assert_eq!(std::fs::read_dir(&alvo).unwrap().count(), 0);
    }

    #[test]
    fn partes_antigas_sao_varridas() {
        let r = root("varre");
        std::fs::create_dir_all(r.join(FOLDER)).unwrap();
        let velha = r.join(FOLDER).join(format!("velho.txt{PART}"));
        let nova = r.join(FOLDER).join(format!("novo.txt{PART}"));
        let f = std::fs::File::create(&velha).unwrap();
        f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(3600))
            .unwrap();
        drop(f);
        std::fs::File::create(&nova).unwrap();
        let s = DiskFiles::with_root(r.clone())
            .create_upload("x.txt")
            .unwrap();
        assert!(!velha.exists(), "a parte de uma hora atrás sai");
        assert!(
            nova.exists(),
            "a parte recente pode ser de um envio em curso"
        );
        drop(s);
    }

    #[test]
    fn stat_e_open_read() {
        let r = root("stat");
        std::fs::write(r.join("e.txt"), b"1234").unwrap();
        let f = DiskFiles::with_root(r.clone());
        let v = f.stat(&[r.join("e.txt"), r.clone(), r.join("nao-existe")]);
        assert_eq!(v.len(), 2);
        assert_eq!(
            (v[0].name.as_str(), v[0].size, v[0].is_dir),
            ("e.txt", 4, false)
        );
        assert!(v[1].is_dir);
        assert_eq!(f.open_read(&r.join("e.txt")).unwrap().1, 4);
        assert_eq!(
            f.open_read(&r.join("nao-existe")).err(),
            Some(FileError::Gone)
        );
    }
}
