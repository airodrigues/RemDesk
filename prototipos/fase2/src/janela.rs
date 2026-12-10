//! Janelas de teste, para a tela ter o que mostrar durante as medições:
//!
//! - `Rolar`: cobre o monitor com texto de terminal rolando (com pausas
//!   opcionais, para testar o refinamento com a tela parada);
//! - `Contador`: janelinha com um número que troca a cada 500 ms (sem
//!   ela, tela apagada e tela sem mudança dariam o mesmo resultado).
//!
//! As janelas ficam por cima das outras mas não roubam o foco do teclado.

use crate::relogio;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use windows::core::{w, GUID, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{RegisterPowerSettingNotification, POWERBROADCAST_SETTING};
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy)]
pub enum Modo {
    /// Rola por `mover_ms`; depois, por `piscar_ms`, só um quadradinho no canto
    /// pisca (o resto fica parado, e o vídeo tem tempo de ficar nítido); depois
    /// fica toda parada por `parar_ms`. Com os dois últimos em 0, nunca para.
    Rolar { mover_ms: u64, piscar_ms: u64, parar_ms: u64 },
    Contador,
}

/// Estado da tela segundo o Windows (ligada, apagada, escurecida).
const GUID_CONSOLE_DISPLAY_STATE: GUID = GUID::from_u128(0x6fe69556_704a_47a0_8f24_c28d936fda47);
const PBT_POWERSETTINGCHANGE: usize = 0x8013;
const SC_MONITORPOWER: usize = 0xF170;

static AVISOS: Mutex<Option<Sender<(i64, String)>>> = Mutex::new(None);

fn avisar(texto: String) {
    if let Some(tx) = AVISOS.lock().unwrap().as_ref() {
        let _ = tx.send((relogio::agora_us(), texto));
    }
}

/// Liga o canal por onde as janelas contam o que o Windows avisou
/// (tela apagada/ligada, mudança de resolução). Um canal por processo.
pub fn canal_de_avisos() -> Receiver<(i64, String)> {
    let (tx, rx) = channel();
    *AVISOS.lock().unwrap() = Some(tx);
    rx
}

pub struct Janela {
    parar: Arc<AtomicBool>,
    hwnd: Arc<AtomicIsize>,
    thread: Option<JoinHandle<()>>,
}

impl Janela {
    /// Abre a janela de teste no retângulo dado (coordenadas da área de
    /// trabalho do Windows, em pixels reais).
    pub fn abrir(x: i32, y: i32, largura: i32, altura: i32, modo: Modo) -> Self {
        let parar = Arc::new(AtomicBool::new(false));
        let hwnd = Arc::new(AtomicIsize::new(0));
        let (p, h) = (parar.clone(), hwnd.clone());
        let thread = std::thread::Builder::new().name("janela-de-teste".into()).spawn(move || unsafe { laco(x, y, largura, altura, modo, &p, &h) }).unwrap();
        // Espera a janela existir.
        for _ in 0..200 {
            if hwnd.load(Ordering::SeqCst) != 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        Self { parar, hwnd, thread: Some(thread) }
    }

    /// Pede ao Windows para apagar os monitores (o mesmo estado de quando
    /// ele os apaga por ociosidade). **Só com autorização do dono.**
    pub fn apagar_monitores(&self) {
        let h = HWND(self.hwnd.load(Ordering::SeqCst) as _);
        unsafe {
            let _ = PostMessageW(Some(h), WM_SYSCOMMAND, WPARAM(SC_MONITORPOWER), LPARAM(2));
        }
    }

    pub fn fechar(mut self) {
        self.parar.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

unsafe extern "system" fn procedimento(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_POWERBROADCAST if wp.0 == PBT_POWERSETTINGCHANGE => {
            let s = lp.0 as *const POWERBROADCAST_SETTING;
            if !s.is_null() && (*s).PowerSetting == GUID_CONSOLE_DISPLAY_STATE {
                let estado = match (*s).Data[0] {
                    0 => "apagada",
                    1 => "ligada",
                    2 => "escurecida",
                    _ => "?",
                };
                avisar(format!("Windows diz: tela {estado}"));
            }
            LRESULT(1)
        }
        WM_DISPLAYCHANGE => {
            avisar(format!("Windows diz: a resolução ou os monitores mudaram ({}x{})", lp.0 & 0xffff, (lp.0 >> 16) & 0xffff));
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_ERASEBKGND => LRESULT(1),
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Gerador simples de números, só para variar o texto.
struct Sorteio(u64);
impl Sorteio {
    fn prox(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
}

fn linha_de_texto(n: u64, colunas: usize, s: &mut Sorteio) -> Vec<u16> {
    const PALAVRAS: &[&str] = &[
        "compilando", "módulo", "ação", "teste", "ok", "aviso:", "erro", "função", "captura", "quadro", "ligação", "arquivo", "src/main.rs", "→", "0x7ffe", "pronto", "não", "é", "conexão", "tempo", "ms",
        "bytes", "linha", "resultado", "passou", "falhou", "memória", "índice", "{}", "()", "=>", "let", "fn", "pub", "use", "início", "fim",
    ];
    let mut t = format!("{n:07} ");
    while t.chars().count() < colunas {
        if s.prox() % 5 == 0 {
            t.push_str(&format!("{} ", s.prox() % 100_000));
        } else {
            t.push_str(PALAVRAS[s.prox() as usize % PALAVRAS.len()]);
            t.push(' ');
        }
    }
    t.chars().take(colunas).collect::<String>().encode_utf16().collect()
}

unsafe fn laco(x: i32, y: i32, largura: i32, altura: i32, modo: Modo, parar: &AtomicBool, saida_hwnd: &AtomicIsize) {
    let instancia: HINSTANCE = GetModuleHandleW(None).unwrap().into();
    let classe = w!("RemDeskProtoJanela");
    let wc = WNDCLASSW { lpfnWndProc: Some(procedimento), hInstance: instancia, lpszClassName: classe, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() };
    RegisterClassW(&wc);
    let (jx, jy, jw, jh) = match modo {
        Modo::Rolar { .. } => (x, y, largura, altura),
        Modo::Contador => (x + 80, y + 80, 460.min(largura), 220.min(altura)),
    };
    let hwnd = CreateWindowExW(WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, classe, w!("RemDesk - janela de teste (fecha sozinha)"), WS_POPUP, jx, jy, jw, jh, None, None, Some(instancia), None).expect("janela de teste");
    if matches!(modo, Modo::Contador) {
        let _ = RegisterPowerSettingNotification(HANDLE(hwnd.0), &GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE);
    }
    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    saida_hwnd.store(hwnd.0 as isize, Ordering::SeqCst);

    let hdc = GetDC(Some(hwnd));
    let fundo = COLORREF(0x0020_1810);
    SetBkColor(hdc, fundo);
    let inicio = std::time::Instant::now();

    match modo {
        Modo::Rolar { mover_ms, piscar_ms, parar_ms } => {
            let fonte = CreateFontW(-16, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 1 /* largura fixa */ | 0x30 /* família moderna */, w!("Consolas"));
            SelectObject(hdc, fonte.into());
            let mut tm = TEXTMETRICW::default();
            let _ = GetTextMetricsW(hdc, &mut tm);
            let alt_linha = tm.tmHeight.max(8);
            let colunas = (jw / tm.tmAveCharWidth.max(4)) as usize + 1;
            let cores = [0x00d0d0d0u32, 0x0060d060, 0x0060c0f0, 0x00f0b060, 0x005050f0, 0x00d070d0, 0x00ffffff];
            let mut sorteio = Sorteio(0x5eed);
            let mut n: u64 = 0;
            let mut linha = |hdc: HDC, yy: i32, n: &mut u64| {
                *n += 1;
                SetTextColor(hdc, COLORREF(cores[(*n % cores.len() as u64) as usize]));
                let txt = linha_de_texto(*n, colunas, &mut sorteio);
                let r = RECT { left: 0, top: yy, right: jw, bottom: yy + alt_linha };
                let _ = ExtTextOutW(hdc, 0, yy, ETO_OPAQUE, Some(&r), PCWSTR(txt.as_ptr()), txt.len() as u32, None);
            };
            // Enche a tela de texto antes de começar a rolar.
            let base = jh - alt_linha;
            let mut yy = base % alt_linha - alt_linha;
            while yy <= base {
                linha(hdc, yy, &mut n);
                yy += alt_linha;
            }
            let mut pisca = false;
            let mut volta = 0u32;
            while !parar.load(Ordering::SeqCst) {
                bombear();
                let t = inicio.elapsed().as_millis() as u64;
                let fase = if piscar_ms + parar_ms == 0 { 0 } else { t % (mover_ms + piscar_ms + parar_ms) };
                if fase < mover_ms {
                    let _ = ScrollDC(hdc, 0, -alt_linha, None, None, None, None);
                    linha(hdc, base, &mut n);
                } else if fase < mover_ms + piscar_ms {
                    // Troca a cada ~32 ms: mais rápido que isso e o Windows junta duas
                    // trocas na mesma atualização da tela, e "nada mudou".
                    volta += 1;
                    if volta % 4 != 0 {
                        std::thread::sleep(std::time::Duration::from_millis(8));
                        continue;
                    }
                    pisca = !pisca;
                    let r = RECT { left: jw - 24, top: 4, right: jw - 4, bottom: 24 };
                    SetBkColor(hdc, if pisca { COLORREF(0x00ffffff) } else { fundo });
                    let _ = ExtTextOutW(hdc, 0, 0, ETO_OPAQUE, Some(&r), PCWSTR::null(), 0, None);
                    SetBkColor(hdc, fundo);
                }
                // O Windows junta os desenhos pequenos e só mostra de vez em quando;
                // isto manda mostrar já.
                let _ = GdiFlush();
                std::thread::sleep(std::time::Duration::from_millis(8));
            }
            let _ = DeleteObject(fonte.into());
        }
        Modo::Contador => {
            let fonte = CreateFontW(-110, 0, 0, 0, 700, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI"));
            SelectObject(hdc, fonte.into());
            SetTextColor(hdc, COLORREF(0x0060d0f0));
            let mut ultimo = u64::MAX;
            while !parar.load(Ordering::SeqCst) {
                bombear();
                let n = inicio.elapsed().as_millis() as u64 / 500;
                if n != ultimo {
                    ultimo = n;
                    let txt: Vec<u16> = format!(" {n} ").encode_utf16().collect();
                    let r = RECT { left: 0, top: 0, right: jw, bottom: jh };
                    let _ = ExtTextOutW(hdc, 20, 40, ETO_OPAQUE, Some(&r), PCWSTR(txt.as_ptr()), txt.len() as u32, None);
                    let _ = GdiFlush();
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let _ = DeleteObject(fonte.into());
        }
    }
    ReleaseDC(Some(hwnd), hdc);
    let _ = DestroyWindow(hwnd);
    bombear();
}

unsafe fn bombear() {
    let mut msg = MSG::default();
    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
}
