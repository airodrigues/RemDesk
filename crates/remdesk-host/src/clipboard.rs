//! A área de transferência do Windows: ler e gravar texto. O registro nunca recebe o conteúdo,
//! só o tamanho.

use std::sync::Mutex;
use std::time::Duration;

use remdesk_host_core::clip::{to_windows_newlines, ClipMemory};
use windows::core::w;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard,
    SetClipboardData,
};
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
};

/// O último texto que passou, em qualquer direção (um por processo: o vigia do vídeo e o
/// injetor do mesmo processo a dividem).
pub static MEMORY: Mutex<ClipMemory> = Mutex::new(ClipMemory::new());

/// A memória, mesmo que um pânico em outra thread a tenha deixado marcada.
pub fn memory() -> std::sync::MutexGuard<'static, ClipMemory> {
    MEMORY.lock().unwrap_or_else(|e| e.into_inner())
}

/// Muda a cada vez que alguém grava na área de transferência.
pub fn sequence() -> u32 {
    // SAFETY: só lê um contador.
    unsafe { GetClipboardSequenceNumber() }
}

/// Uma janela só de mensagens, para ser a dona da área de transferência ao gravar (com dona
/// nula o `SetClipboardData` pode falhar). Some ao sair de cena.
struct Owner(HWND);

impl Owner {
    fn new() -> Option<Owner> {
        // SAFETY: cria uma janela invisível, de uma classe do sistema, sem pai visível.
        unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("RemDesk"),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
        }
        .ok()
        .map(Owner)
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        // SAFETY: a janela é nossa.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// A área de transferência aberta; fecha ao sair de cena. Outro programa pode estar com ela
/// aberta: tenta de novo até 10 vezes, com 10 ms entre elas.
struct Open;

impl Open {
    fn new(owner: Option<HWND>) -> Result<Open, String> {
        let mut last = String::new();
        for i in 0..10 {
            // SAFETY: abrir não mexe em nada; fechamos ao sair de cena.
            match unsafe { OpenClipboard(owner) } {
                Ok(()) => return Ok(Open),
                Err(e) => last = e.to_string(),
            }
            if i < 9 {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        Err(format!("a área de transferência está ocupada ({last})"))
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: foi aberta por este valor.
        let _ = unsafe { CloseClipboard() };
    }
}

/// O texto da área de transferência; `None` se não há texto ou não deu para abrir.
pub fn read_text() -> Option<String> {
    let _open = Open::new(None).ok()?;
    // SAFETY: a área de transferência está aberta; o bloco é só lido, entre trancar e soltar,
    // e o tamanho vem do próprio bloco (o texto pode não terminar em zero dentro dele).
    unsafe {
        let h = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
        let g = HGLOBAL(h.0);
        let p = GlobalLock(g) as *const u16;
        if p.is_null() {
            return None;
        }
        let n = GlobalSize(g) / 2;
        let all = std::slice::from_raw_parts(p, n);
        let end = all.iter().position(|&c| c == 0).unwrap_or(n);
        let text = String::from_utf16_lossy(&all[..end]);
        let _ = GlobalUnlock(g);
        Some(text)
    }
}

/// Grava o texto como veio (quem chama já converteu as quebras de linha).
pub fn write_text(text: &str) -> Result<(), String> {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let owner = Owner::new();
    let _open = Open::new(owner.as_ref().map(|o| o.0))?;
    // SAFETY: a área de transferência está aberta e é nossa depois do `EmptyClipboard`; o bloco
    // tem o tamanho exato do texto mais o zero; se o Windows não o aceitar, ele continua nosso
    // e é liberado aqui.
    unsafe {
        EmptyClipboard().map_err(|e| e.to_string())?;
        let g = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2).map_err(|e| e.to_string())?;
        let p = GlobalLock(g) as *mut u16;
        if p.is_null() {
            let _ = GlobalFree(Some(g));
            return Err("não consegui preparar o texto".into());
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
        let _ = GlobalUnlock(g);
        if let Err(e) = SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(g.0))) {
            let _ = GlobalFree(Some(g));
            return Err(e.to_string());
        }
    }
    Ok(())
}

/// Esvazia a área de transferência.
pub fn clear() -> Result<(), String> {
    let owner = Owner::new();
    let _open = Open::new(owner.as_ref().map(|o| o.0))?;
    // SAFETY: a área de transferência está aberta.
    unsafe { EmptyClipboard() }.map_err(|e| e.to_string())
}

/// Põe no desktop o texto que veio da página: quebras de linha do Windows, anotado na memória
/// (para não voltar à página) e gravado. Só o tamanho vai ao registro.
pub fn set_from_page(text: &str) {
    let text = to_windows_newlines(text);
    memory().from_page(&text);
    match write_text(&text) {
        Ok(()) => crate::log(&format!(
            "área de transferência: texto de {} bytes veio da página",
            text.len()
        )),
        Err(e) => crate::log(&format!(
            "área de transferência: não consegui pôr o texto de {} bytes: {e}",
            text.len()
        )),
    }
}
