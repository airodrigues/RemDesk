//! `remdesk install` e `remdesk uninstall`: o serviço do Windows (rodados como administrador).
//!
//! Instalar copia o programa para `C:\Program Files\RemDesk\` (pasta em que só administradores
//! escrevem: o serviço roda com a conta do sistema e nunca pode executar um arquivo que outra
//! conta consiga trocar), cria `C:\ProgramData\RemDesk\` legível só pelo sistema e pelos
//! administradores, grava a configuração com o nome e o login lidos do Tailscale (mostrados
//! para o dono confirmar), copia o resumo da senha do programa comum se ele existir, e cria o
//! serviço com início automático e reinício se cair. Sem regra de firewall (ajuste 6 do G9.3).
//! Reinstalar troca só o programa e mantém a configuração, a senha e o certificado.
//!
//! Seção 10: o serviço não pode virar caminho para outra conta do Windows. Por isso o programa
//! só é copiado se nenhuma outra conta puder ter trocado o arquivo de origem (dono e lista de
//! permissões conferidos no próprio arquivo aberto, e o conteúdo lido por esse mesmo acesso), e
//! a pasta de dados nasce já trancada, numa chamada só, e é conferida antes de ser usada.

use std::ffi::{c_void, OsString};
use std::io::{Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::FromRawHandle;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use remdesk_host_core::config::HostConfig;
use windows_service::service::{
    ServiceAccess, ServiceAction, ServiceActionType, ServiceErrorControl, ServiceFailureActions,
    ServiceFailureResetPeriod, ServiceInfo, ServiceStartType, ServiceState, ServiceType,
};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, LocalFree, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, HANDLE, HLOCAL,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, GetSecurityInfo, SE_FILE_OBJECT,
};
use windows::Win32::Security::{
    GetAce, ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION,
    OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
};
use windows::Win32::Storage::FileSystem::{
    CreateDirectoryW, CreateFileW, MoveFileExW, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_GENERIC_READ, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    MOVEFILE_DELAY_UNTIL_REBOOT, OPEN_EXISTING,
};

use crate::service::{current_user_sid, Security, SERVICE_NAME};

const PASSWORD_FILE: &str = "senha.txt";

/// O nome da máquina e o login do dono, lidos do `tailscale status --json`.
pub fn identity_from_status(json: &str) -> Result<(String, String), String> {
    let v: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("resposta do Tailscale ilegível: {e}"))?;
    if v["BackendState"].as_str() != Some("Running") {
        return Err("o Tailscale deste desktop não está conectado".into());
    }
    let name = v["Self"]["DNSName"]
        .as_str()
        .map(|s| s.trim_end_matches('.').to_string())
        .filter(|s| !s.is_empty())
        .ok_or("o Tailscale não informou o nome desta máquina")?;
    let uid = v["Self"]["UserID"]
        .as_u64()
        .ok_or("o Tailscale não informou o dono desta máquina")?;
    let login = v["User"][uid.to_string()]["LoginName"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("o Tailscale não informou o login do dono")?
        .to_string();
    Ok((name, login))
}

/// O texto da configuração do serviço.
pub fn config_json(name: &str, login: &str) -> Result<String, String> {
    let text = serde_json::json!({ "name": name, "owner_login": login }).to_string();
    // a mesma conferência que o serviço faz ao ler
    HostConfig::from_json(&text).map_err(|e| format!("configuração inválida: {e:?}"))?;
    Ok(text)
}

/// Uma entrada da lista de permissões de um arquivo ou pasta.
#[derive(Clone, Debug)]
pub struct Ace {
    pub sid: String,
    pub allow: bool,
    pub inherit_only: bool,
    pub mask: u32,
}

/// Quem, fora das contas confiáveis, pode trocar o arquivo (ou o que há na pasta): o dono e cada
/// permissão de escrita. `dacl` vazio (`None`) quer dizer "sem lista": todos podem tudo.
pub fn untrusted_writers(owner: &str, dacl: Option<&[Ace]>, trusted: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    if !trusted.contains(&owner) {
        out.push(format!("o dono é {}", who(owner)));
    }
    match dacl {
        None => out.push("não há lista de permissões: todos podem tudo".into()),
        Some(aces) => {
            for a in aces {
                if a.allow
                    && !a.inherit_only
                    && a.mask & WRITE_BITS != 0
                    && !trusted.contains(&a.sid.as_str())
                {
                    out.push(format!("{} pode alterar", who(&a.sid)));
                }
            }
        }
    }
    out
}

/// Escrever, acrescentar, criar dentro (pasta), apagar, trocar permissões ou dono, e os
/// genéricos de escrita e de tudo.
const WRITE_BITS: u32 =
    0x2 | 0x4 | 0x40 | 0x1_0000 | 0x4_0000 | 0x8_0000 | 0x1000_0000 | 0x4000_0000;

const SYSTEM: &str = "S-1-5-18";
const ADMINISTRATORS: &str = "S-1-5-32-544";
const TRUSTED_INSTALLER: &str = "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";

fn who(sid: &str) -> String {
    match sid {
        "S-1-5-11" => "Usuários autenticados".into(),
        "S-1-1-0" => "Todos".into(),
        "S-1-5-32-545" => "Usuários".into(),
        "S-1-5-4" => "Interativo".into(),
        _ => sid.into(),
    }
}

/// As contas que podem mexer no programa e na pasta de dados: o sistema, os administradores, o
/// instalador do Windows e quem está instalando (um administrador).
fn trusted_sids() -> Result<Vec<String>, String> {
    Ok(vec![
        SYSTEM.into(),
        ADMINISTRATORS.into(),
        TRUSTED_INSTALLER.into(),
        current_user_sid()?,
    ])
}

fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain([0]).collect()
}

struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: identificador aberto por nós, fechado uma vez só.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn sid_string(sid: PSID) -> Result<String, String> {
    // SAFETY: SID válido enquanto o descritor de quem chama existir; o texto é liberado aqui.
    unsafe {
        let mut s = PWSTR::null();
        ConvertSidToStringSidW(sid, &mut s).map_err(|e| e.to_string())?;
        let out = s.to_string().map_err(|e| e.to_string());
        let _ = LocalFree(Some(HLOCAL(s.0 as *mut c_void)));
        out
    }
}

/// O dono e a lista de permissões do arquivo ou pasta aberto.
fn security_of(h: HANDLE) -> Result<(String, Option<Vec<Ace>>), String> {
    // SAFETY: o Windows aloca o descritor; dono e lista apontam para dentro dele, que só é
    // liberado depois de tudo lido.
    unsafe {
        let mut owner = PSID::default();
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut sd = PSECURITY_DESCRIPTOR::default();
        let r = GetSecurityInfo(
            h,
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            Some(&mut owner),
            None,
            Some(&mut dacl),
            None,
            Some(&mut sd),
        );
        if r != ERROR_SUCCESS {
            return Err(format!("não consegui ler as permissões (erro {})", r.0));
        }
        let read = || -> Result<(String, Option<Vec<Ace>>), String> {
            let owner = sid_string(owner)?;
            if dacl.is_null() {
                return Ok((owner, None));
            }
            let mut aces = Vec::new();
            for i in 0..(*dacl).AceCount as u32 {
                let mut p: *mut c_void = std::ptr::null_mut();
                GetAce(dacl, i, &mut p).map_err(|e| e.to_string())?;
                let hdr = &*(p as *const ACE_HEADER);
                let allow = match hdr.AceType {
                    // permitido e permitido com condição: o mesmo formato
                    0 | 9 => true,
                    // negações
                    1 | 6 | 0xA | 0xC => false,
                    // permitidos de outro formato não aparecem em arquivos; na dúvida, recusa
                    4 | 5 | 0xB => {
                        return Err(format!("permissão de tipo inesperado ({})", hdr.AceType))
                    }
                    // auditoria, rótulos e afins não dão acesso
                    _ => continue,
                };
                let a = &*(p as *const ACCESS_ALLOWED_ACE);
                let sid = PSID(&a.SidStart as *const u32 as *mut c_void);
                aces.push(Ace {
                    sid: sid_string(sid)?,
                    allow,
                    inherit_only: hdr.AceFlags & 0x08 != 0,
                    mask: a.Mask,
                });
            }
            Ok((owner, Some(aces)))
        };
        let out = read();
        let _ = LocalFree(Some(HLOCAL(sd.0)));
        out
    }
}

/// Lê o programa a instalar, mas só se nenhuma outra conta do Windows puder tê-lo trocado. O
/// arquivo fica aberto sem deixar ninguém escrever, e o conteúdo é lido por esse mesmo acesso:
/// o que foi conferido é o que vai para o serviço.
fn read_trusted_exe(path: &Path) -> Result<Vec<u8>, String> {
    let trusted = trusted_sids()?;
    let trusted: Vec<&str> = trusted.iter().map(String::as_str).collect();
    let w = wide(path);
    // SAFETY: caminho terminado em zero; o identificador é fechado pelo File (ou pelo Owned).
    let h = unsafe {
        CreateFileW(
            PCWSTR(w.as_ptr()),
            FILE_GENERIC_READ.0,
            FILE_SHARE_READ,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    }
    .map_err(|e| format!("não consegui abrir {}: {e}", path.display()))?;
    let h = Owned(h);
    let (owner, dacl) = security_of(h.0)?;
    let bad = untrusted_writers(&owner, dacl.as_deref(), &trusted);
    if !bad.is_empty() {
        return Err(format!(
            "o programa {} pode ter sido trocado por outra conta deste Windows ({}). \
             Nada foi mudado. Compile e instale a partir de uma pasta em que só os \
             administradores e você escrevem.",
            path.display(),
            bad.join("; ")
        ));
    }
    // SAFETY: o File passa a ser o dono do identificador; o Owned não o fecha mais.
    let mut f = unsafe { std::fs::File::from_raw_handle(h.0 .0) };
    std::mem::forget(h);
    let mut bytes = Vec::new();
    f.read_to_end(&mut bytes)
        .map_err(|e| format!("não consegui ler {}: {e}", path.display()))?;
    Ok(bytes)
}

/// Confere que só as contas confiáveis podem mexer na pasta.
fn check_dir(dir: &Path, trusted: &[&str]) -> Result<(), String> {
    let w = wide(dir);
    // SAFETY: caminho terminado em zero; abrir uma pasta pede FILE_FLAG_BACKUP_SEMANTICS.
    let h = unsafe {
        CreateFileW(
            PCWSTR(w.as_ptr()),
            0x2_0000, // READ_CONTROL: só as permissões
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        )
    }
    .map_err(|e| format!("não consegui abrir {}: {e}", dir.display()))?;
    let h = Owned(h);
    let (owner, dacl) = security_of(h.0)?;
    let bad = untrusted_writers(&owner, dacl.as_deref(), trusted);
    if bad.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "a pasta {} pode ser mexida por outra conta deste Windows ({}). Nada foi mudado.",
            dir.display(),
            bad.join("; ")
        ))
    }
}

/// Cria a pasta já trancada (dono: administradores; acesso: só o sistema e os administradores,
/// sem herdar nada), numa chamada só. Se outra conta criou a pasta no meio do caminho, recusa.
fn create_locked_dir(dir: &Path) -> Result<(), String> {
    let sec = Security::new("O:BAG:SYD:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)")?;
    let w = wide(dir);
    // SAFETY: caminho terminado em zero; o descritor vive mais que a chamada.
    let r = unsafe { CreateDirectoryW(PCWSTR(w.as_ptr()), Some(&sec.attrs)) };
    match r {
        Ok(()) => check_dir(dir, &[SYSTEM, ADMINISTRATORS]),
        Err(e) if e.code() == ERROR_ALREADY_EXISTS.to_hresult() => Err(format!(
            "outra conta criou {} enquanto a instalação rodava; nada foi gravado nela",
            dir.display()
        )),
        Err(e) => Err(format!("não consegui criar {}: {e}", dir.display())),
    }
}

fn program_files() -> PathBuf {
    PathBuf::from(std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into()))
        .join("RemDesk")
}

pub fn program_data() -> PathBuf {
    PathBuf::from(std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".into()))
        .join("RemDesk")
}

pub fn is_admin() -> bool {
    use windows::Win32::UI::Shell::IsUserAnAdmin;
    // SAFETY: sem argumentos; só consulta o token deste processo.
    unsafe { IsUserAnAdmin() }.as_bool()
}

/// O serviço RemDesk existe neste Windows (a consulta não pede administrador).
pub fn service_installed() -> bool {
    ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .and_then(|m| m.open_service(SERVICE_NAME, ServiceAccess::QUERY_STATUS))
        .is_ok()
}

fn ask_yes(question: &str) -> bool {
    // linha inteira: a pergunta aparece mesmo com a saída passando por outro programa
    println!("{question} Digite s e Enter para sim, n para não:");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).is_ok()
        && matches!(line.trim().to_lowercase().as_str(), "s" | "sim")
}

fn manager() -> Result<ServiceManager, String> {
    ServiceManager::local_computer(
        None::<&str>,
        ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
    )
    .map_err(|e| format!("não consegui abrir o gerenciador de serviços: {e}"))
}

/// Para o serviço, se existir e estiver rodando, e espera até 30 s.
fn stop_if_running(m: &ServiceManager) -> Result<bool, String> {
    let Ok(s) = m.open_service(
        SERVICE_NAME,
        ServiceAccess::QUERY_STATUS | ServiceAccess::STOP,
    ) else {
        return Ok(false);
    };
    let st = s.query_status().map_err(|e| e.to_string())?;
    if st.current_state != ServiceState::Stopped {
        println!("Parando o serviço…");
        let _ = s.stop();
        let t0 = Instant::now();
        while s.query_status().map_err(|e| e.to_string())?.current_state != ServiceState::Stopped {
            if t0.elapsed() > Duration::from_secs(30) {
                return Err("o serviço não parou em 30 s".into());
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }
    Ok(true)
}

/// Grava o programa em Program Files. Logo depois de o serviço parar, o Windows ainda pode
/// segurar o arquivo por um instante (o ajudante saindo): tenta por até 30 s.
fn write_program(exe: &Path, program: &[u8]) -> Result<(), String> {
    let t0 = Instant::now();
    loop {
        match std::fs::write(exe, program) {
            Ok(()) => return Ok(()),
            Err(e) if t0.elapsed() > Duration::from_secs(30) => {
                return Err(format!("não consegui copiar o programa: {e}"))
            }
            Err(_) => std::thread::sleep(Duration::from_millis(500)),
        }
    }
}

fn restart_old(m: &ServiceManager) {
    if let Ok(s) = m.open_service(SERVICE_NAME, ServiceAccess::START) {
        match s.start::<&str>(&[]) {
            Ok(()) => println!("O serviço anterior foi iniciado de novo."),
            Err(e) => println!("Não consegui iniciar de novo o serviço anterior: {e}"),
        }
    }
}

pub fn install() -> Result<(), String> {
    if !is_admin() {
        return Err("rode como administrador".into());
    }
    let status = std::process::Command::new(crate::tailscale::TAILSCALE_EXE)
        .args(["status", "--json"])
        .output()
        .map_err(|e| format!("não consegui rodar o Tailscale: {e}"))?;
    let (name, login) = identity_from_status(&String::from_utf8_lossy(&status.stdout))?;

    // o programa que vai rodar com a conta do sistema: conferido antes de qualquer mudança
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let program = read_trusted_exe(&me)?;

    let m = manager()?;
    let existed = m
        .open_service(SERVICE_NAME, ServiceAccess::QUERY_STATUS)
        .is_ok();
    let data = program_data();
    let cfg = data.join("config.json");
    // a pergunta vem antes de qualquer mudança
    let new_config = if existed && cfg.exists() {
        None
    } else {
        println!("Máquina: {name}");
        println!("Dono (login do Tailscale): {login}");
        if !ask_yes("Confirma esse dono?") {
            return Err("instalação cancelada; nada foi mudado".into());
        }
        Some(config_json(&name, &login)?)
    };
    stop_if_running(&m)?;

    // o programa
    let bin_dir = program_files();
    std::fs::create_dir_all(&bin_dir)
        .map_err(|e| format!("não consegui criar {}: {e}", bin_dir.display()))?;
    let exe = bin_dir.join("remdesk.exe");
    if let Err(e) = write_program(&exe, &program) {
        if existed {
            // o serviço antigo volta, para o dono não ficar sem acesso
            restart_old(&m);
        }
        return Err(e);
    }
    println!("Programa copiado para {}", exe.display());

    // os dados. Numa instalação nova a pasta é recriada do zero: qualquer conta do Windows pode
    // criar uma pasta em C:\ProgramData, deixar nela uma configuração ou uma senha e continuar
    // dona dela (seção 10). Só a reinstalação, com o serviço já instalado, mantém o que há.
    if !existed && data.exists() {
        std::fs::remove_dir_all(&data)
            .map_err(|e| format!("não consegui apagar a pasta antiga {}: {e}", data.display()))?;
        println!("Pasta antiga apagada: {}", data.display());
    }
    if data.exists() {
        // reinstalação: a pasta que já existe só é usada se continua trancada
        let trusted = trusted_sids()?;
        let trusted: Vec<&str> = trusted.iter().map(String::as_str).collect();
        check_dir(&data, &trusted)?;
    } else {
        create_locked_dir(&data)?;
    }
    match new_config {
        Some(text) => std::fs::write(&cfg, text)
            .map_err(|e| format!("não consegui gravar {}: {e}", cfg.display()))?,
        None => println!("Configuração mantida ({}).", cfg.display()),
    }
    let pw = data.join(PASSWORD_FILE);
    if pw.exists() {
        println!("Senha mantida.");
    } else {
        let user_pw = std::env::var("LOCALAPPDATA")
            .map(|d| PathBuf::from(d).join("RemDesk").join(PASSWORD_FILE))
            .ok()
            .filter(|p| p.exists());
        match user_pw {
            Some(p) => {
                std::fs::copy(&p, &pw).map_err(|e| format!("não consegui copiar a senha: {e}"))?;
                println!("A mesma senha do programa comum vale para o serviço.");
            }
            None => println!(
                "Falta a senha: rode como administrador `\"{}\" set-password --data-dir \"{}\"`.",
                exe.display(),
                data.display()
            ),
        }
    }

    // o serviço
    let info = ServiceInfo {
        name: OsString::from(SERVICE_NAME),
        display_name: OsString::from("RemDesk"),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        executable_path: exe.clone(),
        launch_arguments: vec![OsString::from("service")],
        dependencies: vec![],
        account_name: None, // LocalSystem
        account_password: None,
    };
    let access = ServiceAccess::QUERY_STATUS
        | ServiceAccess::START
        | ServiceAccess::CHANGE_CONFIG
        | ServiceAccess::QUERY_CONFIG;
    let svc = if existed {
        let s = m
            .open_service(SERVICE_NAME, access)
            .map_err(|e| format!("não consegui abrir o serviço: {e}"))?;
        s.change_config(&info)
            .map_err(|e| format!("não consegui atualizar o serviço: {e}"))?;
        s
    } else {
        m.create_service(&info, access)
            .map_err(|e| format!("não consegui criar o serviço: {e}"))?
    };
    let _ = svc.set_description("Acesso remoto RemDesk (tela, mouse e teclado pelo Tailscale)");
    let restart = |secs| ServiceAction {
        action_type: ServiceActionType::Restart,
        delay: Duration::from_secs(secs),
    };
    svc.update_failure_actions(ServiceFailureActions {
        reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(86_400)),
        reboot_msg: None,
        command: None,
        actions: Some(vec![restart(5), restart(10), restart(60)]),
    })
    .map_err(|e| format!("não consegui pôr o reinício automático: {e}"))?;
    // o serviço que para com erro (e não só o que trava) também volta
    svc.set_failure_actions_on_non_crash_failures(true)
        .map_err(|e| format!("não consegui pôr o reinício depois de erro: {e}"))?;
    let conf = svc.query_config().map_err(|e| e.to_string())?;
    println!(
        "Serviço {}: {}",
        if existed { "atualizado" } else { "criado" },
        conf.executable_path.display()
    );
    svc.start::<&str>(&[])
        .map_err(|e| format!("não consegui iniciar o serviço: {e}"))?;
    println!(
        "Serviço iniciado. Registro: {}",
        data.join("remdesk.log").display()
    );
    Ok(())
}

pub fn uninstall() -> Result<(), String> {
    if !is_admin() {
        return Err("rode como administrador".into());
    }
    let m = manager()?;
    if stop_if_running(&m)? {
        let s = m
            .open_service(SERVICE_NAME, ServiceAccess::DELETE)
            .map_err(|e| format!("não consegui abrir o serviço: {e}"))?;
        s.delete()
            .map_err(|e| format!("não consegui apagar o serviço: {e}"))?;
        drop(s);
        println!("Serviço apagado.");
    } else {
        println!("O serviço não existia.");
    }
    // primeiro os dados (senha, certificado, registros): nunca ficam para trás
    let data = program_data();
    remove_with_retry(&data)?;
    println!("Pasta apagada: {}", data.display());
    // o programa: quem roda este comando pode ser o próprio C:\Program Files\RemDesk\remdesk.exe,
    // que não se apaga enquanto roda; o que sobrar sai no próximo reinício do Windows
    let bin = program_files();
    if remove_with_retry(&bin).is_ok() {
        println!("Pasta apagada: {}", bin.display());
    } else {
        delete_at_reboot(&bin)?;
        println!(
            "A pasta {} sai no próximo reinício do Windows (o programa que está rodando agora não se apaga sozinho).",
            bin.display()
        );
    }
    Ok(())
}

/// Apaga a pasta; o Windows libera os arquivos um instante depois de os processos saírem.
fn remove_with_retry(dir: &Path) -> Result<(), String> {
    let mut tries = 0;
    while dir.exists() {
        match std::fs::remove_dir_all(dir) {
            Ok(()) => break,
            Err(_) if tries < 20 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(500));
            }
            Err(e) => return Err(format!("não consegui apagar {}: {e}", dir.display())),
        }
    }
    Ok(())
}

/// Marca para apagar no próximo reinício o que sobrou na pasta, e depois a pasta.
fn delete_at_reboot(dir: &Path) -> Result<(), String> {
    let mark = |p: &Path| -> Result<(), String> {
        let w = wide(p);
        // SAFETY: caminho terminado em zero; destino nulo quer dizer "apagar".
        unsafe {
            MoveFileExW(
                PCWSTR(w.as_ptr()),
                PCWSTR::null(),
                MOVEFILE_DELAY_UNTIL_REBOOT,
            )
        }
        .map_err(|e| format!("não consegui marcar {} para apagar: {e}", p.display()))
    };
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            mark(&e.path())?;
        }
    }
    mark(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATUS: &str = r#"{"BackendState":"Running",
        "Self":{"DNSName":"pc.example.ts.net.","UserID":42},
        "User":{"42":{"LoginName":"dono@example.com"},"7":{"LoginName":"outro@example.com"}}}"#;

    const SY: &str = "S-1-5-18";
    const BA: &str = "S-1-5-32-544";
    const AU: &str = "S-1-5-11";

    fn ace(sid: &str, mask: u32) -> Ace {
        Ace {
            sid: sid.into(),
            allow: true,
            inherit_only: false,
            mask,
        }
    }

    #[test]
    fn programa_so_dos_administradores_e_confiavel() {
        let dacl = [ace(SY, 0x1F01FF), ace(BA, 0x1F01FF), ace(AU, 0x1200A9)];
        assert!(untrusted_writers(BA, Some(&dacl), &[SY, BA]).is_empty());
    }

    #[test]
    fn outra_conta_que_escreve_no_programa_e_recusada() {
        // "Usuários autenticados: Modificar", como a pasta D:\ deste desktop dá por herança
        let dacl = [ace(SY, 0x1F01FF), ace(BA, 0x1F01FF), ace(AU, 0x1301BF)];
        assert_eq!(untrusted_writers(BA, Some(&dacl), &[SY, BA]).len(), 1);
    }

    #[test]
    fn dono_que_nao_e_confiavel_e_recusado() {
        // quem é dono muda as permissões quando quiser
        let dacl = [ace(SY, 0x1F01FF), ace(BA, 0x1F01FF)];
        assert_eq!(untrusted_writers(AU, Some(&dacl), &[SY, BA]).len(), 1);
    }

    #[test]
    fn sem_lista_de_permissoes_todos_podem_tudo() {
        assert_eq!(untrusted_writers(BA, None, &[SY, BA]).len(), 1);
    }

    #[test]
    fn permissao_que_so_vale_para_os_filhos_e_negacao_nao_contam() {
        let so_filhos = Ace {
            inherit_only: true,
            ..ace(AU, 0x10000000)
        };
        let negada = Ace {
            allow: false,
            ..ace(AU, 0x1F01FF)
        };
        assert!(untrusted_writers(BA, Some(&[so_filhos, negada]), &[SY, BA]).is_empty());
    }

    #[test]
    fn apagar_trocar_dono_ou_permissoes_tambem_e_escrever() {
        for mask in [
            0x2, 0x4, 0x40, 0x10000, 0x40000, 0x80000, 0x40000000, 0x10000000,
        ] {
            assert_eq!(
                untrusted_writers(BA, Some(&[ace(AU, mask)]), &[SY, BA]).len(),
                1,
                "{mask:#x}"
            );
        }
    }

    /// Uma pasta de teste com a lista de permissões dada (sem herdar nada), apagada no fim.
    struct TestDir(PathBuf);

    impl TestDir {
        fn new(extra: &str) -> TestDir {
            let me = current_user_sid().unwrap();
            let dir = std::env::temp_dir().join(format!(
                "remdesk-teste-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            let sec = Security::new(&format!(
                "D:PAI(A;OICI;FA;;;{me})(A;OICI;FA;;;SY)(A;OICI;FA;;;BA){extra}"
            ))
            .unwrap();
            let w = wide(&dir);
            unsafe { CreateDirectoryW(PCWSTR(w.as_ptr()), Some(&sec.attrs)) }.unwrap();
            TestDir(dir)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn programa_numa_pasta_trancada_e_lido_inteiro() {
        let d = TestDir::new("");
        let f = d.0.join("remdesk.exe");
        std::fs::write(&f, b"conteudo do programa").unwrap();
        assert_eq!(read_trusted_exe(&f).unwrap(), b"conteudo do programa");
        let me = current_user_sid().unwrap();
        assert!(check_dir(&d.0, &[me.as_str(), SYSTEM, ADMINISTRATORS]).is_ok());
    }

    #[test]
    fn programa_que_outra_conta_pode_trocar_e_recusado() {
        // "Usuários autenticados: Modificar", como D:\ dá por herança neste desktop
        let d = TestDir::new("(A;OICI;0x1301BF;;;AU)");
        let f = d.0.join("remdesk.exe");
        std::fs::write(&f, b"x").unwrap();
        let e = read_trusted_exe(&f).unwrap_err();
        assert!(e.contains("Usuários autenticados"), "{e}");
        let me = current_user_sid().unwrap();
        assert!(check_dir(&d.0, &[me.as_str(), SYSTEM, ADMINISTRATORS]).is_err());
    }

    #[test]
    fn nome_e_dono_vem_do_tailscale() {
        assert_eq!(
            identity_from_status(STATUS).unwrap(),
            (
                "pc.example.ts.net".to_string(),
                "dono@example.com".to_string()
            )
        );
    }

    #[test]
    fn tailscale_desligado_ou_sem_dono_nao_instala() {
        let parado = STATUS.replace("\"Running\"", "\"Stopped\"");
        assert!(identity_from_status(&parado).is_err());
        let sem_dono = STATUS.replace("\"UserID\":42", "\"UserID\":99");
        assert!(identity_from_status(&sem_dono).is_err());
        assert!(identity_from_status("lixo").is_err());
    }

    #[test]
    fn configuracao_gravada_e_aceita_pelo_servico() {
        let text = config_json("pc.example.ts.net", "dono@example.com").unwrap();
        let c = HostConfig::from_json(&text).unwrap();
        assert_eq!(c.name, "pc.example.ts.net");
        assert_eq!(c.owner_login, "dono@example.com");
        assert!(!c.dev_loopback);
        assert!(config_json("", "dono@example.com").is_err());
    }
}
