//! O serviço do Windows (etapa 2): o canal com o ajudante (um named pipe que só a conta certa
//! abre), o vigia que mantém um ajudante ligado na sessão que está na tela, e a entrada do
//! serviço para o Windows.
//!
//! O modo "dividido" (`remdesk run --split`) usa as mesmas peças sem serviço: o ajudante é um
//! processo comum, da mesma conta, e o canal só aceita essa conta. A permissão do canal vem do
//! modo, nunca de uma opção: só a entrada do serviço cria o canal da conta do sistema.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeServer, ServerOptions};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, HLOCAL, WAIT_TIMEOUT};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    GetTokenInformation, TokenUser, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY,
    TOKEN_USER,
};
use windows::Win32::System::Pipes::{GetNamedPipeClientProcessId, GetNamedPipeServerProcessId};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcessToken, TerminateProcess, WaitForSingleObject,
};

use crate::ipc::Hub;

pub const SERVICE_NAME: &str = "RemDesk";

/// Quem pode abrir o canal com o ajudante.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// Serviço instalado: só a conta do sistema; o ajudante vai para a sessão da tela.
    Service,
    /// `run --split`: só a conta de quem rodou; o ajudante é um processo comum.
    Split,
}

/// O descritor de segurança do canal: só uma conta, e mais ninguém.
pub fn pipe_sddl(mode: Mode) -> Result<String, String> {
    Ok(match mode {
        Mode::Service => "D:P(A;;GA;;;SY)".to_string(),
        Mode::Split => format!("D:P(A;;GA;;;{})", current_user_sid()?),
    })
}

pub(crate) fn current_user_sid() -> Result<String, String> {
    // SAFETY: o token do próprio processo é aberto e fechado aqui.
    unsafe {
        let mut tok = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok).map_err(|e| e.to_string())?;
        let r = token_sid(tok);
        let _ = CloseHandle(tok);
        r
    }
}

/// A conta (SID em texto) de um token aberto com `TOKEN_QUERY`.
pub(crate) fn token_sid(tok: HANDLE) -> Result<String, String> {
    // SAFETY: lê o token num buffer do tamanho que o Windows pediu.
    unsafe {
        let mut len = 0u32;
        let _ = GetTokenInformation(tok, TokenUser, None, 0, &mut len);
        let mut buf = vec![0u8; len as usize];
        GetTokenInformation(
            tok,
            TokenUser,
            Some(buf.as_mut_ptr() as *mut c_void),
            len,
            &mut len,
        )
        .map_err(|e| e.to_string())?;
        let user = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut s = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut s).map_err(|e| e.to_string())?;
        let out = s.to_string().map_err(|e| e.to_string());
        let _ = LocalFree(Some(HLOCAL(s.0 as *mut c_void)));
        out
    }
}

/// Quantos poderes especiais (privilégios) o token deste processo tem: o ajudante anota no
/// registro, para conferir que ele roda sem os que não usa.
pub fn own_privileges() -> String {
    use windows::Win32::Security::{TokenPrivileges, TOKEN_PRIVILEGES};
    // SAFETY: lê o token do próprio processo num buffer do tamanho que o Windows pediu.
    unsafe {
        let mut tok = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok).is_err() {
            return "?".into();
        }
        let mut len = 0u32;
        let _ = GetTokenInformation(tok, TokenPrivileges, None, 0, &mut len);
        let mut buf = vec![0u8; len as usize];
        let r = GetTokenInformation(
            tok,
            TokenPrivileges,
            Some(buf.as_mut_ptr() as *mut c_void),
            len,
            &mut len,
        );
        let _ = CloseHandle(tok);
        if r.is_err() {
            return "?".into();
        }
        (*(buf.as_ptr() as *const TOKEN_PRIVILEGES))
            .PrivilegeCount
            .to_string()
    }
}

/// Atributos de segurança montados de um texto SDDL; liberados ao sair de cena.
pub(crate) struct Security {
    sd: PSECURITY_DESCRIPTOR,
    pub(crate) attrs: SECURITY_ATTRIBUTES,
}

impl Security {
    pub(crate) fn new(sddl: &str) -> Result<Security, String> {
        let w: Vec<u16> = sddl.encode_utf16().chain([0]).collect();
        let mut sd = PSECURITY_DESCRIPTOR::default();
        // SAFETY: texto terminado em zero; o Windows aloca o descritor, liberado no Drop.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(w.as_ptr()),
                SDDL_REVISION_1,
                &mut sd,
                None,
            )
            .map_err(|e| format!("descritor de segurança: {e}"))?;
        }
        Ok(Security {
            sd,
            attrs: SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: sd.0,
                bInheritHandle: false.into(),
            },
        })
    }
}

impl Drop for Security {
    fn drop(&mut self) {
        // SAFETY: o descritor veio de ConvertStringSecurityDescriptorToSecurityDescriptorW.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(self.sd.0)));
        }
    }
}

// SAFETY: o descritor é só lido pelo Windows ao criar cada ponta do canal.
unsafe impl Send for Security {}
unsafe impl Sync for Security {}

fn create_pipe(name: &str, sec: &mut Security, first: bool) -> std::io::Result<NamedPipeServer> {
    // SAFETY: os atributos valem enquanto `sec` existir, e ele vive mais que esta chamada.
    unsafe {
        ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .create_with_security_attributes_raw(name, &mut sec.attrs as *mut _ as *mut c_void)
    }
}

fn pipe_handle<T: std::os::windows::io::AsRawHandle>(p: &T) -> HANDLE {
    HANDLE(p.as_raw_handle())
}

/// Um nome de canal que ninguém adivinha.
pub fn pipe_name() -> String {
    let mut r = [0u8; 16];
    let _ = getrandom::fill(&mut r);
    let hex: String = r.iter().map(|b| format!("{b:02x}")).collect();
    format!(r"\\.\pipe\remdesk-{hex}")
}

/// Aceita o ajudante no canal: só o processo que o vigia acabou de ligar entra.
pub async fn accept_helpers(
    name: String,
    mode: Mode,
    hub: Arc<Hub>,
    expected: Arc<AtomicU32>,
) -> Result<(), String> {
    let mut sec = Security::new(&pipe_sddl(mode)?)?;
    let mut first = true;
    loop {
        let server = match create_pipe(&name, &mut sec, first) {
            Ok(s) => s,
            Err(e) => {
                // sem a ponta nenhum ajudante entra: tenta de novo, nunca desiste
                crate::log(&format!("não consegui criar o canal com o ajudante: {e}"));
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }
        };
        first = false;
        if let Err(e) = server.connect().await {
            crate::log(&format!("canal com o ajudante: {e}"));
            continue;
        }
        let mut pid = 0u32;
        // SAFETY: a ponta é válida; o Windows só escreve o número do processo.
        let _ = unsafe { GetNamedPipeClientProcessId(pipe_handle(&server), &mut pid) };
        // o vigia anota o número logo depois de ligar o ajudante; dá um tempo a ele
        let mut ok = pid != 0 && pid == expected.load(Ordering::SeqCst);
        if !ok && pid != 0 {
            tokio::time::sleep(Duration::from_millis(500)).await;
            ok = pid == expected.load(Ordering::SeqCst);
        }
        if ok {
            crate::log(&format!("ajudante ligado (processo {pid})"));
            hub.attach(server);
        } else {
            crate::log(&format!(
                "canal com o ajudante: recusei o processo {pid}, que não foi ligado pelo RemDesk"
            ));
        }
    }
}

/// O ajudante abre o canal e confere que do outro lado está o processo que o ligou.
pub async fn connect_to_service(
    name: &str,
    server_pid: u32,
) -> Result<tokio::net::windows::named_pipe::NamedPipeClient, String> {
    let mut tries = 0;
    let client = loop {
        match ClientOptions::new().open(name) {
            Ok(c) => break c,
            Err(e) if tries < 50 => {
                tries += 1;
                let _ = e;
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Err(e) => return Err(format!("não consegui abrir o canal com o serviço: {e}")),
        }
    };
    let mut pid = 0u32;
    // SAFETY: a ponta é válida; o Windows só escreve o número do processo.
    let _ = unsafe { GetNamedPipeServerProcessId(pipe_handle(&client), &mut pid) };
    if pid != server_pid {
        return Err(format!(
            "o canal é de outro processo ({pid}, esperado {server_pid}); não sigo"
        ));
    }
    Ok(client)
}

// ---------- o vigia ----------

/// Um ajudante que sai antes disto conta como "saiu logo depois de ligar".
const CRASH_WINDOW: Duration = Duration::from_secs(10);

pub trait Child: Send {
    fn pid(&self) -> u32;
    fn running(&mut self) -> bool;
    fn kill(&mut self);
}

pub trait Launcher: Send {
    /// A sessão que está na tela agora (`None` se não há nenhuma).
    fn session(&self) -> Option<u32>;
    fn launch(&self, session: u32, args: &[String]) -> Result<Box<dyn Child>, String>;
}

/// Mantém um ajudante ligado na sessão que está na tela: liga outro se ele morrer ou se a
/// sessão mudar. Para quando `stop` liga, levando o ajudante junto.
pub fn supervise(
    launcher: Box<dyn Launcher>,
    args: Vec<String>,
    expected: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
) {
    let mut child: Option<(u32, Box<dyn Child>, std::time::Instant)> = None;
    let mut backoff = Duration::ZERO;
    let mut not_before = std::time::Instant::now();
    let mut last_note = String::new();
    let mut note = |m: String| {
        if m != last_note {
            crate::log(&m);
            last_note = m;
        }
    };
    while !stop.load(Ordering::SeqCst) {
        let want = launcher.session();
        let (alive, crashed_early) = match &mut child {
            Some((s, c, at)) => {
                let same = Some(*s) == want;
                let running = c.running();
                (
                    same && running,
                    same && !running && at.elapsed() < CRASH_WINDOW,
                )
            }
            None => (false, false),
        };
        if !alive {
            if let Some((_, mut c, at)) = child.take() {
                c.kill();
                if crashed_early {
                    // saiu logo depois de ligar: espera cada vez mais antes de tentar de novo
                    backoff = (backoff * 2).clamp(Duration::from_secs(2), Duration::from_secs(30));
                    not_before = std::time::Instant::now() + backoff;
                    note(format!(
                        "o ajudante saiu logo depois de ligar; tento de novo em {} s",
                        backoff.as_secs()
                    ));
                } else {
                    if at.elapsed() >= CRASH_WINDOW {
                        backoff = Duration::ZERO;
                    }
                    note("o ajudante parou ou a sessão mudou; ligando outro".into());
                }
            }
            match want {
                None => note("nenhuma sessão na tela; esperando".into()),
                Some(_) if std::time::Instant::now() < not_before => {}
                Some(s) => match launcher.launch(s, &args) {
                    Ok(c) => {
                        expected.store(c.pid(), Ordering::SeqCst);
                        note(format!(
                            "ajudante ligado na sessão {s} (processo {})",
                            c.pid()
                        ));
                        child = Some((s, c, std::time::Instant::now()));
                    }
                    Err(e) => {
                        note(format!("não consegui ligar o ajudante: {e}"));
                        std::thread::sleep(Duration::from_secs(2));
                    }
                },
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    if let Some((_, mut c, _)) = child {
        c.kill();
    }
}

/// `run --split`: o ajudante é um processo comum, desta conta e desta sessão.
pub struct SplitLauncher;

struct StdChild(std::process::Child);

impl Child for StdChild {
    fn pid(&self) -> u32 {
        self.0.id()
    }
    fn running(&mut self) -> bool {
        matches!(self.0.try_wait(), Ok(None))
    }
    fn kill(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Launcher for SplitLauncher {
    fn session(&self) -> Option<u32> {
        Some(0)
    }
    fn launch(&self, _session: u32, args: &[String]) -> Result<Box<dyn Child>, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let c = std::process::Command::new(exe)
            .args(args)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(Box::new(StdChild(c)))
    }
}

/// O serviço: o ajudante vai para a sessão da tela, com uma cópia do token do serviço (conta
/// do sistema) trocada de sessão, como no G7 e no G8.
pub struct SessionLauncher;

struct ProcChild {
    process: HANDLE,
    pid: u32,
}

// SAFETY: o identificador do processo pode ser usado de qualquer thread.
unsafe impl Send for ProcChild {}

impl Child for ProcChild {
    fn pid(&self) -> u32 {
        self.pid
    }
    fn running(&mut self) -> bool {
        // SAFETY: identificador válido até o Drop.
        unsafe { WaitForSingleObject(self.process, 0) == WAIT_TIMEOUT }
    }
    fn kill(&mut self) {
        // SAFETY: identificador válido até o Drop.
        unsafe {
            let _ = TerminateProcess(self.process, 1);
            let _ = WaitForSingleObject(self.process, 2000);
        }
    }
}

impl Drop for ProcChild {
    fn drop(&mut self) {
        // SAFETY: fechado uma vez só.
        unsafe {
            let _ = CloseHandle(self.process);
        }
    }
}

impl Launcher for SessionLauncher {
    fn session(&self) -> Option<u32> {
        // SAFETY: sem argumentos.
        let s = unsafe { windows::Win32::System::RemoteDesktop::WTSGetActiveConsoleSessionId() };
        (s != u32::MAX).then_some(s)
    }

    fn launch(&self, session: u32, args: &[String]) -> Result<Box<dyn Child>, String> {
        use windows::Win32::Security::{
            CreateRestrictedToken, DuplicateTokenEx, SecurityImpersonation, SetTokenInformation,
            TokenPrimary, TokenSessionId, DISABLE_MAX_PRIVILEGE, TOKEN_ACCESS_MASK,
            TOKEN_ADJUST_DEFAULT, TOKEN_ADJUST_SESSIONID, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE,
        };
        use windows::Win32::System::Threading::{
            CreateProcessAsUserW, CREATE_NO_WINDOW, PROCESS_INFORMATION, STARTUPINFOW,
        };
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut line = format!("\"{}\"", exe.display());
        for a in args {
            line.push_str(&format!(" \"{a}\""));
        }
        let mut line: Vec<u16> = line.encode_utf16().chain([0]).collect();
        let mut desk: Vec<u16> = "winsta0\\default".encode_utf16().chain([0]).collect();
        // SAFETY: tokens e textos válidos durante as chamadas; os identificadores são fechados.
        unsafe {
            let mut own = HANDLE::default();
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_DUPLICATE
                    | TOKEN_QUERY
                    | TOKEN_ASSIGN_PRIMARY
                    | TOKEN_ADJUST_DEFAULT
                    | TOKEN_ADJUST_SESSIONID,
                &mut own,
            )
            .map_err(|e| e.to_string())?;
            let mut copy = HANDLE::default();
            let r = DuplicateTokenEx(
                own,
                TOKEN_ACCESS_MASK(0x0200_0000), // MAXIMUM_ALLOWED
                None,
                SecurityImpersonation,
                TokenPrimary,
                &mut copy,
            );
            let _ = CloseHandle(own);
            r.map_err(|e| e.to_string())?;
            let r = SetTokenInformation(
                copy,
                TokenSessionId,
                &session as *const u32 as *const c_void,
                4,
            );
            if let Err(e) = r {
                let _ = CloseHandle(copy);
                return Err(e.to_string());
            }
            // O ajudante continua sendo a conta do sistema (é o que abre a tela de login, a
            // tela bloqueada e a janela de permissão), mas sem os poderes especiais que ela traz
            // e que ele não usa (depurar processos, agir como parte do sistema, trocar dono de
            // arquivos, carregar drivers…): fica só o de atravessar pastas.
            let mut lean = HANDLE::default();
            let copy = match CreateRestrictedToken(
                copy,
                DISABLE_MAX_PRIVILEGE,
                None,
                None,
                None,
                &mut lean,
            ) {
                Ok(()) => {
                    let _ = CloseHandle(copy);
                    lean
                }
                Err(e) => {
                    crate::log(&format!(
                        "não consegui tirar os poderes especiais do ajudante ({e}); ele vai com todos"
                    ));
                    copy
                }
            };
            let si = STARTUPINFOW {
                cb: std::mem::size_of::<STARTUPINFOW>() as u32,
                lpDesktop: PWSTR(desk.as_mut_ptr()),
                ..Default::default()
            };
            let mut pi = PROCESS_INFORMATION::default();
            let r = CreateProcessAsUserW(
                Some(copy),
                PCWSTR::null(),
                Some(PWSTR(line.as_mut_ptr())),
                None,
                None,
                false,
                CREATE_NO_WINDOW,
                None,
                PCWSTR::null(),
                &si,
                &mut pi,
            );
            let _ = CloseHandle(copy);
            r.map_err(|e| e.to_string())?;
            let _ = CloseHandle(pi.hThread);
            Ok(Box::new(ProcChild {
                process: pi.hProcess,
                pid: pi.dwProcessId,
            }))
        }
    }
}

/// O vigia rodando, com o ajudante que ele mantém.
pub struct Helpers {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Helpers {
    fn spawn(launcher: Box<dyn Launcher>, args: Vec<String>, expected: Arc<AtomicU32>) -> Helpers {
        let stop = Arc::new(AtomicBool::new(false));
        let s2 = stop.clone();
        let thread = std::thread::Builder::new()
            .name("vigia".into())
            .spawn(move || supervise(launcher, args, expected, s2))
            .expect("thread do vigia");
        Helpers {
            stop,
            thread: Some(thread),
        }
    }

    /// Desliga o vigia e só volta quando o ajudante já saiu: o serviço só avisa o Windows que
    /// parou depois disso, e uma reinstalação logo em seguida acha o programa livre.
    pub fn shutdown(mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Liga o canal e o vigia; devolve o `Hub` e o vigia.
pub fn start_helpers(mode: Mode, log_file: Option<&std::path::Path>) -> (Arc<Hub>, Helpers) {
    let hub = Hub::new();
    let name = pipe_name();
    let expected = Arc::new(AtomicU32::new(0));
    tokio::spawn({
        let (name, hub, expected) = (name.clone(), hub.clone(), expected.clone());
        async move {
            if let Err(e) = accept_helpers(name, mode, hub, expected).await {
                crate::log(&e);
            }
        }
    });
    let mut args = vec![
        "helper".to_string(),
        "--pipe".to_string(),
        name,
        "--server-pid".to_string(),
        std::process::id().to_string(),
    ];
    if let Some(f) = log_file {
        args.push("--log".into());
        args.push(f.display().to_string());
    }
    let launcher: Box<dyn Launcher> = match mode {
        Mode::Service => Box::new(SessionLauncher),
        Mode::Split => Box::new(SplitLauncher),
    };
    (hub, Helpers::spawn(launcher, args, expected))
}

// ---------- a entrada do serviço ----------

windows_service::define_windows_service!(ffi_service_main, service_main);

/// `remdesk service`: o Windows chama isto ao iniciar o serviço instalado.
pub fn run_dispatcher() -> Result<(), String> {
    windows_service::service_dispatcher::start(SERVICE_NAME, ffi_service_main)
        .map_err(|e| format!("isto só roda como serviço do Windows: {e}"))
}

fn service_main(_args: Vec<std::ffi::OsString>) {
    if let Err(e) = service_body() {
        crate::log(&format!("serviço: {e}"));
    }
}

fn service_body() -> Result<(), String> {
    use windows_service::service::{
        ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus,
        ServiceType,
    };
    use windows_service::service_control_handler::{self, ServiceControlHandlerResult};

    let base = std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".into());
    let dir = std::path::PathBuf::from(base).join("RemDesk");
    let _ = crate::set_log_file(&dir.join("remdesk.log"));
    crate::log("serviço iniciando");
    let stop = Arc::new(tokio::sync::Notify::new());
    let s2 = stop.clone();
    let handler = move |c| match c {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            s2.notify_one();
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    };
    let status =
        service_control_handler::register(SERVICE_NAME, handler).map_err(|e| e.to_string())?;
    let set = |state, accept, code| {
        let _ = status.set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: state,
            controls_accepted: accept,
            exit_code: ServiceExitCode::Win32(code),
            checkpoint: 0,
            wait_hint: Duration::default(),
            process_id: None,
        });
    };
    set(
        ServiceState::Running,
        ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
        0,
    );
    let r = crate::run_as_service(dir, Box::pin(async move { stop.notified().await }));
    if let Err(e) = &r {
        crate::log(&format!("serviço parou com erro: {e}"));
    }
    crate::log("serviço parado");
    set(
        ServiceState::Stopped,
        ServiceControlAccept::empty(),
        if r.is_ok() { 0 } else { 1 },
    );
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn so_o_servico_abre_o_canal_para_a_conta_do_sistema() {
        assert_eq!(pipe_sddl(Mode::Service).unwrap(), "D:P(A;;GA;;;SY)");
        let split = pipe_sddl(Mode::Split).unwrap();
        assert!(split.starts_with("D:P(A;;GA;;;S-1-5-"), "{split}");
        assert!(!split.contains(";SY)"));
        assert!(Security::new(&split).is_ok());
    }

    struct FakeChild {
        pid: u32,
        alive: Arc<Mutex<Vec<u32>>>,
    }

    impl Child for FakeChild {
        fn pid(&self) -> u32 {
            self.pid
        }
        fn running(&mut self) -> bool {
            self.alive.lock().unwrap().contains(&self.pid)
        }
        fn kill(&mut self) {
            self.alive.lock().unwrap().retain(|p| *p != self.pid);
        }
    }

    struct FakeLauncher {
        session: Arc<Mutex<Option<u32>>>,
        alive: Arc<Mutex<Vec<u32>>>,
        launched: Arc<Mutex<Vec<(u32, u32)>>>,
        die_at_once: bool,
    }

    impl Launcher for FakeLauncher {
        fn session(&self) -> Option<u32> {
            *self.session.lock().unwrap()
        }
        fn launch(&self, session: u32, _args: &[String]) -> Result<Box<dyn Child>, String> {
            let mut l = self.launched.lock().unwrap();
            let pid = 100 + l.len() as u32;
            l.push((session, pid));
            if !self.die_at_once {
                self.alive.lock().unwrap().push(pid);
            }
            Ok(Box::new(FakeChild {
                pid,
                alive: self.alive.clone(),
            }))
        }
    }

    fn wait<F: Fn() -> bool>(f: F) {
        for _ in 0..100 {
            if f() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("não aconteceu em 5 s");
    }

    #[test]
    fn vigia_liga_outro_ajudante_quando_morre_ou_a_sessao_muda() {
        let session = Arc::new(Mutex::new(None));
        let alive = Arc::new(Mutex::new(Vec::new()));
        let launched = Arc::new(Mutex::new(Vec::new()));
        let expected = Arc::new(AtomicU32::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let l = FakeLauncher {
            session: session.clone(),
            alive: alive.clone(),
            launched: launched.clone(),
            die_at_once: false,
        };
        let (e2, s2) = (expected.clone(), stop.clone());
        let t = std::thread::spawn(move || supervise(Box::new(l), vec![], e2, s2));
        // sem sessão na tela, nada é ligado
        std::thread::sleep(Duration::from_millis(700));
        assert!(launched.lock().unwrap().is_empty());
        // tela de login (sessão 1)
        *session.lock().unwrap() = Some(1);
        wait(|| launched.lock().unwrap().len() == 1);
        assert_eq!(expected.load(Ordering::SeqCst), 100);
        // o ajudante morre: outro na mesma sessão
        alive.lock().unwrap().clear();
        wait(|| launched.lock().unwrap().len() == 2);
        assert_eq!(launched.lock().unwrap()[1], (1, 101));
        // a sessão muda (alguém entrou com outra conta): o antigo sai, um novo entra
        *session.lock().unwrap() = Some(2);
        wait(|| launched.lock().unwrap().len() == 3);
        assert_eq!(launched.lock().unwrap()[2], (2, 102));
        assert_eq!(*alive.lock().unwrap(), vec![102]);
        assert_eq!(expected.load(Ordering::SeqCst), 102);
        // parar leva o ajudante junto
        stop.store(true, Ordering::SeqCst);
        t.join().unwrap();
        assert!(alive.lock().unwrap().is_empty());
    }

    struct SlowChild(FakeChild);

    impl Child for SlowChild {
        fn pid(&self) -> u32 {
            self.0.pid
        }
        fn running(&mut self) -> bool {
            self.0.running()
        }
        fn kill(&mut self) {
            // o processo de verdade leva um tempo para sair
            std::thread::sleep(Duration::from_millis(400));
            self.0.kill();
        }
    }

    struct SlowLauncher(FakeLauncher);

    impl Launcher for SlowLauncher {
        fn session(&self) -> Option<u32> {
            self.0.session()
        }
        fn launch(&self, session: u32, args: &[String]) -> Result<Box<dyn Child>, String> {
            let c = self.0.launch(session, args)?;
            Ok(Box::new(SlowChild(FakeChild {
                pid: c.pid(),
                alive: self.0.alive.clone(),
            })))
        }
    }

    #[test]
    fn parar_so_volta_depois_de_o_ajudante_sair() {
        let alive = Arc::new(Mutex::new(Vec::new()));
        let launched = Arc::new(Mutex::new(Vec::new()));
        let l = SlowLauncher(FakeLauncher {
            session: Arc::new(Mutex::new(Some(1))),
            alive: alive.clone(),
            launched: launched.clone(),
            die_at_once: false,
        });
        let h = Helpers::spawn(Box::new(l), vec![], Arc::new(AtomicU32::new(0)));
        wait(|| launched.lock().unwrap().len() == 1);
        h.shutdown();
        assert!(alive.lock().unwrap().is_empty(), "o ajudante ainda roda");
    }

    #[test]
    fn ajudante_que_morre_ao_ligar_nao_vira_um_laco() {
        let launched = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let l = FakeLauncher {
            session: Arc::new(Mutex::new(Some(1))),
            alive: Arc::default(),
            launched: launched.clone(),
            die_at_once: true,
        };
        let s2 = stop.clone();
        let t = std::thread::spawn(move || supervise(Box::new(l), vec![], Arc::default(), s2));
        std::thread::sleep(Duration::from_millis(3500));
        stop.store(true, Ordering::SeqCst);
        t.join().unwrap();
        // sem a espera seriam umas 7 tentativas em 3,5 s; com ela, 1 agora, 1 em 2 s
        let n = launched.lock().unwrap().len();
        assert!((1..=3).contains(&n), "{n} tentativas");
    }

    #[tokio::test]
    async fn canal_recusa_quem_o_vigia_nao_ligou_e_aceita_o_esperado() {
        let hub = Hub::new();
        let name = pipe_name();
        let expected = Arc::new(AtomicU32::new(12345)); // outro processo, não este
        tokio::spawn(accept_helpers(
            name.clone(),
            Mode::Split,
            hub.clone(),
            expected.clone(),
        ));
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _c = ClientOptions::new().open(&name).unwrap();
        tokio::time::sleep(Duration::from_millis(900)).await;
        assert!(!hub.connected(), "um processo que o vigia não ligou entrou");
        expected.store(std::process::id(), Ordering::SeqCst);
        let _c2 = connect_to_service(&name, std::process::id()).await.unwrap();
        for _ in 0..50 {
            if hub.connected() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("o ajudante esperado não entrou");
    }

    #[tokio::test]
    async fn ajudante_recusa_canal_de_outro_processo() {
        let hub = Hub::new();
        let name = pipe_name();
        let expected = Arc::new(AtomicU32::new(std::process::id()));
        tokio::spawn(accept_helpers(name.clone(), Mode::Split, hub, expected));
        tokio::time::sleep(Duration::from_millis(100)).await;
        let r = connect_to_service(&name, 1).await;
        assert!(r.is_err());
    }
}
