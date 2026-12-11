//! proto-teclas: protótipo descartável do item G6 do Portão 0 (risco R10).
//!
//!   proto-teclas --espera 5                 espera 5 s e digita a frase como TEXTO na janela em foco
//!   proto-teclas --espera 5 --com-shift     digita "Teste" como texto com o Shift apertado pela posição
//!   proto-teclas --ensaio [--com-shift]     abre uma janela própria e só digita se ela estiver em foco
//!                                           (espera até 20 s um clique nela); confere o que chegou
//!
//! Programa comum, sem poderes a mais. Digita uma única vez e encerra.
//! Um programa comum não consegue digitar em janela aberta "como
//! administrador": para o teste, usar programas abertos do jeito normal.

use remdesk_proto_fase2::injetar::{digitar_texto, Aceitos, ShiftApertado};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::Duration;
use windows::core::{w, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Diagnostics::Debug::Beep;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::*;

const FRASE: &str = "ação, é, ã, ç, à — teste 123";
const FRASE_SHIFT: &str = "Teste";

struct Args {
    espera: u64,
    com_shift: bool,
    ensaio: bool,
}

fn ler_args() -> Result<Args, String> {
    let mut a = Args { espera: 5, com_shift: false, ensaio: false };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--espera" => a.espera = it.next().ok_or("falta o valor de --espera")?.parse().map_err(|_| "--espera inválido")?,
            "--com-shift" => a.com_shift = true,
            "--ensaio" => a.ensaio = true,
            outro => return Err(format!("opção desconhecida: {outro}")),
        }
    }
    if a.espera > 60 {
        return Err("--espera de no máximo 60 s".into());
    }
    Ok(a)
}

fn texto_janela(h: HWND) -> String {
    let mut b = [0u16; 512];
    let n = unsafe { GetWindowTextW(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}

fn classe_janela(h: HWND) -> String {
    let mut b = [0u16; 256];
    let n = unsafe { GetClassNameW(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}

fn programa_da_janela(h: HWND) -> String {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return format!("processo {pid} (não deu para ler o nome)");
        };
        let mut b = [0u16; 1024];
        let mut n = b.len() as u32;
        let r = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(p);
        match r {
            Ok(()) => format!("{} (processo {pid})", String::from_utf16_lossy(&b[..n as usize])),
            Err(_) => format!("processo {pid} (não deu para ler o nome)"),
        }
    }
}

fn descrever_foco() -> (HWND, String) {
    let h = unsafe { GetForegroundWindow() };
    let d = format!("janela \"{}\", classe {}, {}", texto_janela(h), classe_janela(h), programa_da_janela(h));
    (h, d)
}

fn contagem(segundos: u64) {
    for s in (1..=segundos).rev() {
        println!("  {s}...");
        unsafe {
            let _ = Beep(660, 120);
        }
        std::thread::sleep(Duration::from_millis(880));
    }
}

/// Digita a frase da rodada; `pode` é consultado antes de cada caractere.
fn digitar(com_shift: bool, pode: impl FnMut() -> bool) -> (Aceitos, Option<Aceitos>) {
    if com_shift {
        let (guarda, a_shift) = ShiftApertado::apertar();
        std::thread::sleep(Duration::from_millis(30));
        let r = digitar_texto(FRASE_SHIFT, 15, pode);
        std::thread::sleep(Duration::from_millis(30));
        drop(guarda);
        (r, Some(a_shift))
    } else {
        (digitar_texto(FRASE, 15, pode), None)
    }
}

fn relatar(r: Aceitos, shift: Option<Aceitos>) {
    if let Some(s) = shift {
        println!("Shift apertado pela posição: {} de {} evento aceito pelo Windows", s.aceitos, s.enviados);
    }
    println!("Texto: {} de {} eventos aceitos pelo Windows{}", r.aceitos, r.enviados, if r.todos() { "" } else { "  <-- ALGUM EVENTO FOI RECUSADO" });
}

fn real(a: &Args) {
    let frase = if a.com_shift { FRASE_SHIFT } else { FRASE };
    println!("Vou digitar {:?}{} em {} s, na janela que estiver em foco.", frase, if a.com_shift { " com o Shift apertado" } else { "" }, a.espera);
    println!("Ponha o foco no programa a testar (aberto do jeito normal, não como administrador).");
    contagem(a.espera);
    let (_, foco) = descrever_foco();
    println!("Em foco: {foco}");
    let (r, s) = digitar(a.com_shift, || true);
    relatar(r, s);
    unsafe {
        let _ = Beep(990, 250);
    }
    println!("Pronto. Diga o que apareceu.");
}

// ---------- ensaio: janela própria ----------

static EDIT: AtomicIsize = AtomicIsize::new(0);

unsafe extern "system" fn proc_janela(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            let e = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("EDIT"),
                w!(""),
                WS_CHILD | WS_VISIBLE | WS_BORDER | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                10,
                10,
                560,
                30,
                Some(h),
                None,
                GetModuleHandleW(None).ok().map(|m| m.into()),
                None,
            );
            if let Ok(e) = e {
                EDIT.store(e.0 as isize, Ordering::SeqCst);
            }
            LRESULT(0)
        }
        WM_SETFOCUS => {
            let e = HWND(EDIT.load(Ordering::SeqCst) as *mut _);
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(e));
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

fn ensaio(a: &Args) -> i32 {
    unsafe {
        let inst = GetModuleHandleW(None).expect("módulo");
        let classe = WNDCLASSW { lpfnWndProc: Some(proc_janela), hInstance: inst.into(), lpszClassName: w!("RemDeskProtoTeclas"), ..Default::default() };
        RegisterClassW(&classe);
        let h = CreateWindowExW(WS_EX_TOPMOST, w!("RemDeskProtoTeclas"), w!("RemDesk proto-teclas (ensaio)"), WS_OVERLAPPED | WS_CAPTION | WS_VISIBLE, 100, 100, 600, 100, None, None, Some(inst.into()), None).expect("janela");
        let _ = SetForegroundWindow(h);
        let hw = h.0 as isize;
        let com_shift = a.com_shift;
        let espera = a.espera.min(3);
        // A digitação vai em outra thread: esta precisa ficar tratando as mensagens da janela.
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(espera));
            let alvo = HWND(hw as *mut _);
            // Se o Windows não deu o foco à janela, espera até 20 s alguém clicar nela.
            for _ in 0..200 {
                if GetForegroundWindow() == alvo {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            let (foco, desc) = descrever_foco();
            if foco != alvo {
                println!("ENSAIO ABORTADO: a janela do ensaio não está em foco (em foco: {desc}). Nada foi digitado.");
                let _ = PostMessageW(Some(alvo), WM_CLOSE, WPARAM(0), LPARAM(0));
                return None;
            }
            let mut parou = false;
            let (r, s) = digitar(com_shift, || {
                let ok = GetForegroundWindow() == alvo;
                if !ok {
                    parou = true;
                }
                ok
            });
            if parou {
                println!("ENSAIO INTERROMPIDO: o foco saiu da janela do ensaio; parei de digitar.");
            }
            std::thread::sleep(Duration::from_millis(300));
            let _ = PostMessageW(Some(alvo), WM_CLOSE, WPARAM(0), LPARAM(0));
            Some((r, s, parou))
        });
        let mut msg = MSG::default();
        let mut lido = String::new();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_CLOSE && msg.hwnd == h {
                lido = texto_janela(HWND(EDIT.load(Ordering::SeqCst) as *mut _));
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let Some((r, s, parou)) = t.join().unwrap() else { return 2 };
        relatar(r, s);
        let esperado = if com_shift { FRASE_SHIFT } else { FRASE };
        println!("Esperado: {esperado:?}");
        println!("Chegou:   {lido:?}");
        if !parou && lido == esperado {
            println!("ENSAIO PASSOU");
            0
        } else {
            println!("ENSAIO FALHOU");
            1
        }
    }
}

fn main() {
    let a = match ler_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("erro: {e}");
            std::process::exit(1);
        }
    };
    if a.ensaio {
        std::process::exit(ensaio(&a));
    }
    real(&a);
}
