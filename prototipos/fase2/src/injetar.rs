//! Injeção de teclado e mouse para os itens G6 e G7 (riscos R10 e R2).
//!
//! Só usado por roteiros fixos embutidos nos protótipos: nada aqui obedece
//! a algo vindo da rede. Nunca há Enter em nenhuma sequência.

use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN};
use windows::Win32::Foundation::POINT;

/// Código de varredura do Shift da esquerda (conjunto 1).
pub const SHIFT: u16 = 0x2A;
pub const CTRL: u16 = 0x1D;
pub const BACKSPACE: u16 = 0x0E;

fn tecla(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    }
}

fn enviar(v: &[INPUT]) -> u32 {
    unsafe { SendInput(v, std::mem::size_of::<INPUT>() as i32) }
}

/// Resultado de um envio: quantos eventos o Windows aceitou de quantos.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aceitos {
    pub aceitos: u32,
    pub enviados: u32,
}

impl Aceitos {
    pub fn todos(&self) -> bool {
        self.aceitos == self.enviados
    }
    fn somar(&mut self, a: u32, e: u32) {
        self.aceitos += a;
        self.enviados += e;
    }
}

/// Eventos (apertar e soltar) que entregam `s` **como texto**, um caractere
/// UTF-16 por vez (é o `KEYEVENTF_UNICODE`; o programa recebe o caractere
/// pronto, sem depender do layout do teclado).
pub fn eventos_texto(s: &str) -> Vec<INPUT> {
    let mut v = Vec::new();
    for u in s.encode_utf16() {
        v.push(tecla(0, u, KEYEVENTF_UNICODE));
        v.push(tecla(0, u, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
    }
    v
}

/// Digita `s` como texto, um caractere por vez, com uma pausa entre eles.
/// `antes` é chamado antes de cada caractere; se devolver `false`, para
/// (é a trava do ensaio: só digita se a janela em foco for a certa).
pub fn digitar_texto(s: &str, pausa_ms: u64, mut antes: impl FnMut() -> bool) -> Aceitos {
    let mut r = Aceitos { aceitos: 0, enviados: 0 };
    for c in s.chars() {
        if !antes() {
            break;
        }
        let ev = eventos_texto(&c.to_string());
        r.somar(enviar(&ev), ev.len() as u32);
        std::thread::sleep(std::time::Duration::from_millis(pausa_ms));
    }
    r
}

/// Aperta (`baixo = true`) ou solta uma tecla pelo código de varredura.
pub fn tecla_posicao(scan: u16, baixo: bool) -> Aceitos {
    let flags = if baixo { KEYEVENTF_SCANCODE } else { KEYEVENTF_SCANCODE | KEYEVENTF_KEYUP };
    let a = enviar(&[tecla(0, scan, flags)]);
    Aceitos { aceitos: a, enviados: 1 }
}

/// Uma tecla do roteiro "pela posição": código de varredura e se vai com Shift.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Posicao {
    pub scan: u16,
    pub shift: bool,
}

/// Traduz a frase do teste para teclas pela posição, no layout Estados
/// Unidos (o do desktop). Só conhece os caracteres que os roteiros usam;
/// qualquer outro é erro (melhor falhar do que digitar algo inesperado).
pub fn frase_por_posicao(s: &str) -> Result<Vec<Posicao>, char> {
    s.chars()
        .map(|c| {
            let shift = c.is_ascii_uppercase();
            let scan = match c.to_ascii_lowercase() {
                'a' => 0x1E,
                'c' => 0x2E,
                'e' => 0x12,
                'o' => 0x18,
                's' => 0x1F,
                't' => 0x14,
                '-' => 0x0C,
                '1' => 0x02,
                '2' => 0x03,
                '3' => 0x04,
                outro => return Err(outro),
            };
            Ok(Posicao { scan, shift })
        })
        .collect()
}

/// Guarda que solta o Shift ao sair do escopo (inclusive em erro ou pânico),
/// para nenhuma tecla ficar presa no desktop.
pub struct ShiftApertado;

impl ShiftApertado {
    pub fn apertar() -> (Self, Aceitos) {
        (ShiftApertado, tecla_posicao(SHIFT, true))
    }
}

impl Drop for ShiftApertado {
    fn drop(&mut self) {
        tecla_posicao(SHIFT, false);
    }
}

/// Digita teclas pela posição, apertando e soltando o Shift quando preciso.
pub fn digitar_posicao(teclas: &[Posicao], pausa_ms: u64) -> Aceitos {
    let mut r = Aceitos { aceitos: 0, enviados: 0 };
    for t in teclas {
        let guarda = if t.shift {
            let (g, a) = ShiftApertado::apertar();
            r.somar(a.aceitos, a.enviados);
            Some(g)
        } else {
            None
        };
        let a = tecla_posicao(t.scan, true);
        r.somar(a.aceitos, a.enviados);
        let a = tecla_posicao(t.scan, false);
        r.somar(a.aceitos, a.enviados);
        if guarda.is_some() {
            drop(guarda);
            r.somar(1, 1); // a soltura do Shift (o guarda não devolve o resultado)
        }
        std::thread::sleep(std::time::Duration::from_millis(pausa_ms));
    }
    r
}

/// Toca uma tecla (aperta e solta) pela posição, `n` vezes.
pub fn tocar(scan: u16, n: u32, pausa_ms: u64) -> Aceitos {
    let mut r = Aceitos { aceitos: 0, enviados: 0 };
    for _ in 0..n {
        let a = tecla_posicao(scan, true);
        r.somar(a.aceitos, a.enviados);
        let a = tecla_posicao(scan, false);
        r.somar(a.aceitos, a.enviados);
        std::thread::sleep(std::time::Duration::from_millis(pausa_ms));
    }
    r
}

/// Move o ponteiro para (x, y), em pontos da área de trabalho virtual, pelo
/// mesmo caminho que o produto usará (`SendInput` com coordenadas absolutas).
pub fn mover_mouse(x: i32, y: i32) -> u32 {
    unsafe {
        let (vx, vy) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        let (vw, vh) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
        let nx = ((x - vx) as i64 * 65535 / (vw - 1).max(1) as i64) as i32;
        let ny = ((y - vy) as i64 * 65535 / (vh - 1).max(1) as i64) as i32;
        let e = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: nx, dy: ny, mouseData: 0, dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK, time: 0, dwExtraInfo: 0 } },
        };
        enviar(&[e])
    }
}

/// Clique com o botão esquerdo onde o ponteiro está (sem mover).
pub fn clicar_aqui() -> u32 {
    let ev = |f| INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: f, time: 0, dwExtraInfo: 0 } } };
    enviar(&[ev(MOUSEEVENTF_LEFTDOWN), ev(MOUSEEVENTF_LEFTUP)])
}

/// Aperta (`baixo`) ou solta o botão esquerdo onde o ponteiro está.
pub fn botao_esquerdo(baixo: bool) -> u32 {
    let f = if baixo { MOUSEEVENTF_LEFTDOWN } else { MOUSEEVENTF_LEFTUP };
    let e = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: f, time: 0, dwExtraInfo: 0 } } };
    enviar(&[e])
}

/// Posição atual do ponteiro, se o Windows deixar ler.
pub fn posicao_mouse() -> Option<(i32, i32)> {
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p).ok().map(|_| (p.x, p.y)) }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn texto_vira_um_par_por_unidade_utf16() {
        let v = eventos_texto("aç—");
        assert_eq!(v.len(), 6);
        unsafe {
            assert_eq!(v[2].Anonymous.ki.wScan, 'ç' as u16);
            assert_eq!(v[3].Anonymous.ki.dwFlags, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP);
            assert_eq!(v[4].Anonymous.ki.wScan, 0x2014);
        }
    }

    #[test]
    fn frase_do_roteiro_por_posicao() {
        let t = frase_por_posicao("Teste-acao-123").unwrap();
        assert_eq!(t.len(), 14);
        assert_eq!(t[0], Posicao { scan: 0x14, shift: true });
        assert_eq!(t[1], Posicao { scan: 0x12, shift: false });
        assert_eq!(t[5], Posicao { scan: 0x0C, shift: false });
        assert_eq!(t[13], Posicao { scan: 0x04, shift: false });
        assert!(t[1..].iter().all(|p| !p.shift));
    }

    #[test]
    fn caractere_desconhecido_e_erro() {
        assert_eq!(frase_por_posicao("ação"), Err('ç'));
        // Enter nunca: não há como pedir.
        assert_eq!(frase_por_posicao("a\n"), Err('\n'));
    }
}
