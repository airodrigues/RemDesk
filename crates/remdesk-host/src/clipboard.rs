//! A área de transferência do Windows: ler e gravar texto. O registro nunca recebe o conteúdo,
//! só o tamanho.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use remdesk_host_core::clip::{to_windows_newlines, ClipMemory};
use windows::core::w;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData,
    GetClipboardSequenceNumber, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
};
use windows::Win32::System::Ole::{CF_HDROP, CF_UNICODETEXT};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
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

/// O bloco `CF_HDROP`: o cabeçalho `DROPFILES` (20 bytes, nomes em UTF-16) e os caminhos,
/// cada um terminado por 0, com um 0 a mais no fim.
fn dropfiles_bytes(paths: &[PathBuf]) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend(20u32.to_le_bytes()); // pFiles
    b.extend([0u8; 8]); // pt
    b.extend(0u32.to_le_bytes()); // fNC
    b.extend(1u32.to_le_bytes()); // fWide
    for p in paths {
        for u in p.as_os_str().to_string_lossy().encode_utf16() {
            b.extend(u.to_le_bytes());
        }
        b.extend([0, 0]);
    }
    b.extend([0, 0]);
    b
}

/// Os arquivos copiados no Explorer (`CF_HDROP`); `None` se não há arquivos.
pub fn read_files() -> Option<Vec<PathBuf>> {
    read_files_checked().ok().flatten()
}

/// Os formatos na área de transferência (aberta).
fn formats() -> Vec<u32> {
    let mut v = Vec::new();
    let mut f = 0;
    loop {
        // SAFETY: a área de transferência está aberta por quem chama.
        f = unsafe { EnumClipboardFormats(f) };
        if f == 0 {
            return v;
        }
        v.push(f);
    }
}

/// Para o registro: quantos formatos há e se há lista de arquivos ou texto (sem conteúdo).
pub fn formats_summary() -> String {
    match Open::new(None) {
        Ok(_open) => {
            let f = formats();
            format!(
                "{} formato(s); arquivos: {}; texto: {}",
                f.len(),
                if f.contains(&(CF_HDROP.0 as u32)) {
                    "sim"
                } else {
                    "não"
                },
                if f.contains(&(CF_UNICODETEXT.0 as u32)) {
                    "sim"
                } else {
                    "não"
                }
            )
        }
        Err(e) => e,
    }
}

/// Como `read_files`, mas diz por que não leu quando há arquivos e o Windows não os entregou.
/// Pergunta com a área de transferência aberta, como a leitura do texto.
pub fn read_files_checked() -> Result<Option<Vec<PathBuf>>, String> {
    let _open = Open::new(None)?;
    if !formats().contains(&(CF_HDROP.0 as u32)) {
        return Ok(None);
    }
    // SAFETY: a área de transferência está aberta; o `HDROP` é dela e só é lido.
    unsafe {
        let h =
            GetClipboardData(CF_HDROP.0 as u32).map_err(|e| format!("GetClipboardData: {e}"))?;
        let drop = HDROP(h.0);
        let n = DragQueryFileW(drop, u32::MAX, None);
        let mut out = Vec::new();
        for i in 0..n {
            let len = DragQueryFileW(drop, i, None) as usize;
            let mut buf = vec![0u16; len + 1];
            let got = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
            out.push(PathBuf::from(String::from_utf16_lossy(&buf[..got])));
        }
        if out.is_empty() {
            return Err(format!("lista vazia (DragQueryFileW deu {n})"));
        }
        Ok(Some(out))
    }
}

/// Copia `bytes` para um bloco do Windows e o entrega à área de transferência (aberta).
///
/// # Safety
/// A área de transferência tem de estar aberta e esvaziada por este processo.
unsafe fn put(format: u32, bytes: &[u8]) -> Result<(), String> {
    let g = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)).map_err(|e| e.to_string())?;
    let p = GlobalLock(g) as *mut u8;
    if p.is_null() {
        let _ = GlobalFree(Some(g));
        return Err("não consegui preparar a área de transferência".into());
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
    let _ = GlobalUnlock(g);
    if let Err(e) = SetClipboardData(format, Some(HANDLE(g.0))) {
        let _ = GlobalFree(Some(g));
        return Err(e.to_string());
    }
    Ok(())
}

/// Põe os arquivos na área de transferência como o Explorer faz no Ctrl+C (lista, "copiar")
/// e, se vier, a imagem PNG também como imagem.
pub fn write_files(paths: &[PathBuf], png: Option<&[u8]>) -> Result<(), String> {
    let owner = Owner::new();
    let _open = Open::new(owner.as_ref().map(|o| o.0))?;
    // SAFETY: a área de transferência está aberta e é nossa depois do `EmptyClipboard`.
    unsafe {
        EmptyClipboard().map_err(|e| e.to_string())?;
        put(CF_HDROP.0 as u32, &dropfiles_bytes(paths))?;
        let effect = RegisterClipboardFormatW(w!("Preferred DropEffect"));
        if effect != 0 {
            put(effect, &1u32.to_le_bytes())?; // DROPEFFECT_COPY
        }
        if let Some(png) = png {
            let f = RegisterClipboardFormatW(w!("PNG"));
            if f != 0 {
                put(f, png)?;
            }
        }
    }
    Ok(())
}

/// Põe no desktop os arquivos que a página mandou: anotados na memória (para não voltarem à
/// página) e gravados. Só a quantidade vai ao registro.
pub fn set_files_from_page(paths: &[PathBuf], png: Option<&[u8]>) {
    let names: Vec<String> = paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    match write_files(paths, png) {
        Ok(()) => {
            // só depois de gravar: se falhar, a próxima cópia do dono não é engolida
            memory().from_page_files(&names);
            crate::log(&format!(
                "área de transferência: {} arquivo(s) da página copiados{}",
                paths.len(),
                if png.is_some() { " (com a imagem)" } else { "" }
            ))
        }
        Err(e) => crate::log(&format!(
            "área de transferência: não consegui copiar {} arquivo(s): {e}",
            paths.len()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn dropfiles_monta_a_lista_com_dois_zeros() {
        let b = dropfiles_bytes(&[PathBuf::from(r"C:\a"), PathBuf::from(r"D:\ç")]);
        // cabeçalho: pFiles = 20, ponto (0, 0), fNC = 0, fWide = 1
        assert_eq!(&b[0..4], &20u32.to_le_bytes());
        assert_eq!(&b[4..16], &[0u8; 12]);
        assert_eq!(&b[16..20], &1u32.to_le_bytes());
        let wide: Vec<u16> = b[20..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        let mut esperado: Vec<u16> = r"C:\a".encode_utf16().collect();
        esperado.push(0);
        esperado.extend(r"D:\ç".encode_utf16());
        esperado.extend([0, 0]);
        assert_eq!(wide, esperado);
    }
}
