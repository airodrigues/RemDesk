//! Ambientes do Windows: a área de trabalho comum (`Default`) e as telas seguras (`Winlogon`:
//! login, bloqueio com o campo do PIN, janela de permissão). Só a conta do sistema abre as
//! telas seguras. Para capturar ou mandar mouse e teclado numa delas, a thread precisa estar
//! posta nela (`SetThreadDesktop`) antes de criar qualquer objeto da placa de vídeo, e não pode
//! ter janela própria (achado do G7).

use std::cell::Cell;
use std::ffi::c_void;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, GetUserObjectInformationW, OpenInputDesktop, SetThreadDesktop,
    DESKTOP_ACCESS_FLAGS, DESKTOP_CONTROL_FLAGS, DESKTOP_JOURNALPLAYBACK, DESKTOP_READOBJECTS,
    DESKTOP_WRITEOBJECTS, HDESK, UOI_NAME,
};

/// Acesso total (a conta do sistema tem nas telas seguras).
const GENERIC_ALL: DESKTOP_ACCESS_FLAGS = DESKTOP_ACCESS_FLAGS(0x1000_0000);

/// O ambiente é uma tela segura? Sem saber o nome, não é (um programa comum não vê as telas
/// seguras, e na área de trabalho dele o teclado misto é o certo).
pub fn is_secure(name: Option<&str>) -> bool {
    matches!(name, Some(n) if !n.eq_ignore_ascii_case("Default"))
}

fn name_of(d: HDESK) -> Option<String> {
    let mut b = [0u16; 128];
    let mut used = 0u32;
    // SAFETY: buffer do tamanho informado; o Windows escreve o nome terminado em zero.
    unsafe {
        GetUserObjectInformationW(
            HANDLE(d.0),
            UOI_NAME,
            Some(b.as_mut_ptr() as *mut c_void),
            (b.len() * 2) as u32,
            Some(&mut used),
        )
        .ok()?;
    }
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    Some(String::from_utf16_lossy(&b[..end]))
}

/// O nome do ambiente à vista (`Default`, `Winlogon`…), ou `None` se esta conta não tem acesso
/// a ele.
pub fn input_desktop_name() -> Option<String> {
    // SAFETY: o identificador é fechado logo depois de ler o nome.
    unsafe {
        let d = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS).ok()?;
        let n = name_of(d);
        let _ = CloseDesktop(d);
        n
    }
}

thread_local! {
    /// O ambiente em que esta thread foi posta (para fechar o anterior ao trocar).
    static ATTACHED: Cell<*mut c_void> = const { Cell::new(std::ptr::null_mut()) };
}

/// Põe a thread atual no ambiente à vista e devolve o nome dele. `None` se não deu (a thread
/// continua onde estava).
pub fn attach_to_input() -> Option<String> {
    let masks = [
        GENERIC_ALL,
        DESKTOP_ACCESS_FLAGS(
            DESKTOP_READOBJECTS.0 | DESKTOP_WRITEOBJECTS.0 | DESKTOP_JOURNALPLAYBACK.0,
        ),
    ];
    for mask in masks {
        // SAFETY: o identificador novo fica com a thread; o anterior é fechado depois da troca.
        unsafe {
            let Ok(d) = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, mask) else {
                continue;
            };
            if SetThreadDesktop(d).is_ok() {
                let old = ATTACHED.with(|a| a.replace(d.0));
                if !old.is_null() && old != d.0 {
                    let _ = CloseDesktop(HDESK(old));
                }
                return name_of(d);
            }
            let _ = CloseDesktop(d);
        }
    }
    None
}

type Job = Box<dyn FnOnce() + Send>;

/// Uma thread presa ao ambiente à vista: antes de cada tarefa, ela se muda para o ambiente
/// que estiver na tela agora. É por ela que saem o mouse e o teclado.
pub struct DesktopThread {
    tx: std::sync::mpsc::Sender<Job>,
}

impl DesktopThread {
    pub fn new() -> DesktopThread {
        let (tx, rx) = std::sync::mpsc::channel::<Job>();
        let _ = std::thread::Builder::new()
            .name("ambiente".into())
            .spawn(move || {
                let mut here: Option<String> = None;
                while let Ok(job) = rx.recv() {
                    let now = input_desktop_name();
                    if now.is_some() && now != here {
                        if let Some(n) = attach_to_input() {
                            here = Some(n);
                        }
                    }
                    job();
                }
            });
        DesktopThread { tx }
    }

    /// Roda `f` na thread, na ordem em que foi pedido.
    pub fn run(&self, f: impl FnOnce() + Send + 'static) {
        let _ = self.tx.send(Box::new(f));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn so_a_area_de_trabalho_comum_nao_e_tela_segura() {
        assert!(!is_secure(Some("Default")));
        assert!(!is_secure(Some("default")));
        assert!(is_secure(Some("Winlogon")));
        assert!(is_secure(Some("Screen-saver")));
        assert!(!is_secure(None));
    }

    #[test]
    fn esta_conta_ve_a_area_de_trabalho_comum() {
        // o agente roda numa sessão aberta, sem bloqueio
        assert_eq!(input_desktop_name().as_deref(), Some("Default"));
        let t = DesktopThread::new();
        let (tx, rx) = std::sync::mpsc::channel();
        t.run(move || {
            let _ = tx.send(attach_to_input());
        });
        let got = rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap();
        assert_eq!(got.as_deref(), Some("Default"));
    }
}
