//! Mouse e teclado para o Windows (`SendInput`).
//!
//! A parte pura traduz o que a página pediu em eventos (`Ev`), com teste; só `send` fala
//! com o Windows.

use remdesk_host_core::geometry::Layout;
use remdesk_host_core::pressed::{Button, Inject};

/// Um evento para o Windows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ev {
    Key {
        code: u16,
        extended: bool,
        up: bool,
    },
    /// Uma unidade UTF-16 de texto.
    Unit {
        u: u16,
        up: bool,
    },
    /// 0 a 65535 na área que junta todos os monitores.
    MouseAbs {
        x: i32,
        y: i32,
    },
    /// Movimento relativo, em pixels (só para acordar a tela).
    MouseRel {
        dx: i32,
        dy: i32,
    },
    Button {
        b: Button,
        up: bool,
    },
    /// Positivo = rolar para cima (convenção do Windows).
    Wheel {
        delta: i32,
    },
    /// Positivo = para a direita.
    HWheel {
        delta: i32,
    },
}

/// Maior valor da roda aceito por mensagem: dez dentes.
pub const WHEEL_LIMIT: i32 = 1200;

pub fn events(what: &[Inject]) -> Vec<Ev> {
    let mut out = Vec::new();
    for i in what {
        match i {
            Inject::Key { scan, down } => out.push(Ev::Key {
                code: scan.code,
                extended: scan.extended,
                up: !down,
            }),
            Inject::Text(s) => {
                for u in s.encode_utf16() {
                    out.push(Ev::Unit { u, up: false });
                    out.push(Ev::Unit { u, up: true });
                }
            }
            Inject::Button { b, down } => out.push(Ev::Button { b: *b, up: !down }),
        }
    }
    out
}

/// A posição da página (0 a 65535 no monitor mostrado) virando posição do Windows.
/// Monitor que não existe: nada (nunca clica fora do lugar).
pub fn mouse_to(layout: &Layout, monitor: u32, x: u16, y: u16) -> Option<Ev> {
    let (x, y) = layout.to_absolute(monitor, x, y)?;
    Some(Ev::MouseAbs { x, y })
}

/// A roda vem da página em unidades do Windows (120 por dente), com `dy` positivo para
/// baixo, como no navegador.
pub fn wheel(dx: i32, dy: i32) -> Vec<Ev> {
    let mut out = Vec::new();
    let dy = dy.clamp(-WHEEL_LIMIT, WHEEL_LIMIT);
    let dx = dx.clamp(-WHEEL_LIMIT, WHEEL_LIMIT);
    if dy != 0 {
        out.push(Ev::Wheel { delta: -dy });
    }
    if dx != 0 {
        out.push(Ev::HWheel { delta: dx });
    }
    out
}

#[cfg(windows)]
mod win {
    use super::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::*;

    fn key(scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0),
                    wScan: scan,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    fn mouse(dx: i32, dy: i32, data: i32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx,
                    dy,
                    mouseData: data as u32,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    pub fn input(e: Ev) -> INPUT {
        match e {
            // A Pause é, no teclado, uma sequência especial (E1 1D 45) que o SendInput não
            // manda por código de varredura: vai pelo código virtual. Conferido no desktop com
            // `remdesk diag-input --numlock`.
            Ev::Key {
                code: 0x45,
                extended: true,
                up,
            } => {
                let mut i = key(
                    0x45,
                    if up {
                        KEYEVENTF_KEYUP
                    } else {
                        KEYBD_EVENT_FLAGS(0)
                    },
                );
                i.Anonymous.ki.wVk = VK_PAUSE;
                i
            }
            Ev::Key { code, extended, up } => {
                let mut f = KEYEVENTF_SCANCODE;
                if extended {
                    f |= KEYEVENTF_EXTENDEDKEY;
                }
                if up {
                    f |= KEYEVENTF_KEYUP;
                }
                key(code, f)
            }
            Ev::Unit { u, up } => key(
                u,
                if up {
                    KEYEVENTF_UNICODE | KEYEVENTF_KEYUP
                } else {
                    KEYEVENTF_UNICODE
                },
            ),
            Ev::MouseAbs { x, y } => mouse(
                x,
                y,
                0,
                MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
            ),
            Ev::MouseRel { dx, dy } => mouse(dx, dy, 0, MOUSEEVENTF_MOVE),
            Ev::Button { b, up } => {
                let f = match (b, up) {
                    (Button::Left, false) => MOUSEEVENTF_LEFTDOWN,
                    (Button::Left, true) => MOUSEEVENTF_LEFTUP,
                    (Button::Right, false) => MOUSEEVENTF_RIGHTDOWN,
                    (Button::Right, true) => MOUSEEVENTF_RIGHTUP,
                    (Button::Middle, false) => MOUSEEVENTF_MIDDLEDOWN,
                    (Button::Middle, true) => MOUSEEVENTF_MIDDLEUP,
                };
                mouse(0, 0, 0, f)
            }
            Ev::Wheel { delta } => mouse(0, 0, delta, MOUSEEVENTF_WHEEL),
            Ev::HWheel { delta } => mouse(0, 0, delta, MOUSEEVENTF_HWHEEL),
        }
    }

    /// Manda os eventos ao Windows; devolve (aceitos, enviados).
    pub fn send(evs: &[Ev]) -> (u32, u32) {
        if evs.is_empty() {
            return (0, 0);
        }
        let v: Vec<INPUT> = evs.iter().map(|e| input(*e)).collect();
        // SAFETY: vetor de eventos válidos, com o tamanho certo de cada um.
        let ok = unsafe { SendInput(&v, std::mem::size_of::<INPUT>() as i32) };
        (ok, v.len() as u32)
    }
}

pub use win::send;

#[cfg(test)]
mod tests {
    #[test]
    fn pause_vai_pelo_codigo_virtual() {
        use windows::Win32::UI::Input::KeyboardAndMouse::{KEYEVENTF_SCANCODE, VK_PAUSE};
        let scan = remdesk_host_core::keys::scan_of("Pause").unwrap();
        let i = super::win::input(super::Ev::Key {
            code: scan.code,
            extended: scan.extended,
            up: false,
        });
        // SAFETY: montado como teclado.
        let ki = unsafe { i.Anonymous.ki };
        assert_eq!(ki.wVk, VK_PAUSE);
        assert_eq!(ki.dwFlags.0 & KEYEVENTF_SCANCODE.0, 0);
    }

    use super::*;
    use remdesk_host_core::geometry::Monitor;
    use remdesk_host_core::keys::Scan;

    fn casa() -> Layout {
        Layout {
            monitors: vec![
                Monitor {
                    id: 1,
                    x: 0,
                    y: 0,
                    w: 2560,
                    h: 1440,
                    primary: true,
                },
                Monitor {
                    id: 2,
                    x: -1920,
                    y: -164,
                    w: 1920,
                    h: 1200,
                    primary: false,
                },
            ],
        }
    }

    #[test]
    fn tecla_vai_pelo_codigo_com_o_prefixo_estendido() {
        let e = events(&[
            Inject::Key {
                scan: Scan {
                    code: 0x1D,
                    extended: true,
                },
                down: true,
            },
            Inject::Key {
                scan: Scan {
                    code: 0x1D,
                    extended: true,
                },
                down: false,
            },
        ]);
        assert_eq!(
            e,
            vec![
                Ev::Key {
                    code: 0x1D,
                    extended: true,
                    up: false
                },
                Ev::Key {
                    code: 0x1D,
                    extended: true,
                    up: true
                }
            ]
        );
    }

    #[test]
    fn texto_vai_por_unidade_utf16_apertando_e_soltando() {
        let e = events(&[Inject::Text("ç😀".into())]);
        // ç é uma unidade; o emoji são duas (par substituto)
        assert_eq!(e.len(), 6);
        assert_eq!(e[0], Ev::Unit { u: 0xE7, up: false });
        assert_eq!(e[1], Ev::Unit { u: 0xE7, up: true });
        assert_eq!(
            e[2],
            Ev::Unit {
                u: 0xD83D,
                up: false
            }
        );
        assert_eq!(
            e[4],
            Ev::Unit {
                u: 0xDE00,
                up: false
            }
        );
    }

    #[test]
    fn botoes() {
        let e = events(&[
            Inject::Button {
                b: Button::Right,
                down: true,
            },
            Inject::Button {
                b: Button::Right,
                down: false,
            },
        ]);
        assert_eq!(
            e,
            vec![
                Ev::Button {
                    b: Button::Right,
                    up: false
                },
                Ev::Button {
                    b: Button::Right,
                    up: true
                }
            ]
        );
    }

    #[test]
    fn mouse_nos_cantos_da_area_virtual() {
        let l = casa();
        // a área virtual vai de x = -1920 a 2559 e de y = -164 a 1439
        assert_eq!(mouse_to(&l, 2, 0, 0), Some(Ev::MouseAbs { x: 0, y: 0 }));
        assert_eq!(
            mouse_to(&l, 1, 65535, 65535),
            Some(Ev::MouseAbs { x: 65535, y: 65535 })
        );
        assert_eq!(mouse_to(&l, 9, 0, 0), None);
    }

    #[test]
    fn roda_inverte_o_vertical_e_limita() {
        assert_eq!(wheel(0, 120), vec![Ev::Wheel { delta: -120 }]);
        assert_eq!(wheel(-120, 0), vec![Ev::HWheel { delta: -120 }]);
        assert_eq!(
            wheel(0, 100_000),
            vec![Ev::Wheel {
                delta: -WHEEL_LIMIT
            }]
        );
        assert!(wheel(0, 0).is_empty());
    }
}
