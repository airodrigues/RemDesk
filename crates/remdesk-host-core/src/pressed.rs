//! O que esta conexão deixou apertado no desktop, e soltar tudo.
//!
//! Quando a página perde o foco, a conexão cai ou a sessão troca, tudo o que foi apertado
//! por ela é solto, uma vez só. Um caractere de AltGr solta antes o Alt e o Ctrl que
//! estiverem apertados, porque o Windows enxerga AltGr como Ctrl+Alt e o texto chegaria
//! como atalho.

use serde::Deserialize;

use crate::keys::{KeyAction, Scan};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    Left,
    Right,
    Middle,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Inject {
    Text(String),
    Key { scan: Scan, down: bool },
    Button { b: Button, down: bool },
}

const ALT: u16 = 0x38;
const CTRL: u16 = 0x1D;

#[derive(Default)]
pub struct Pressed {
    /// Na ordem em que foram apertadas.
    keys: Vec<Scan>,
    buttons: Vec<Button>,
}

impl Pressed {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn key(&mut self, a: KeyAction) -> Vec<Inject> {
        match a {
            KeyAction::Ignore => Vec::new(),
            KeyAction::Key { scan, down: true } => {
                if !self.keys.contains(&scan) {
                    self.keys.push(scan);
                }
                vec![Inject::Key { scan, down: true }]
            }
            KeyAction::Key { scan, down: false } => {
                if self.release_key(scan) {
                    vec![Inject::Key { scan, down: false }]
                } else {
                    Vec::new()
                }
            }
            KeyAction::Text { s, altgr } => {
                let mut out = Vec::new();
                if altgr {
                    // primeiro os Alt (com o Ctrl ainda apertado), depois os Ctrl
                    for code in [ALT, CTRL] {
                        let held: Vec<Scan> = self
                            .keys
                            .iter()
                            .copied()
                            .filter(|k| k.code == code)
                            .collect();
                        for scan in held {
                            self.release_key(scan);
                            out.push(Inject::Key { scan, down: false });
                        }
                    }
                }
                out.push(Inject::Text(s));
                out
            }
        }
    }

    pub fn button(&mut self, b: Button, down: bool) -> Vec<Inject> {
        if down {
            if !self.buttons.contains(&b) {
                self.buttons.push(b);
            }
        } else if let Some(i) = self.buttons.iter().position(|x| *x == b) {
            self.buttons.remove(i);
        } else {
            return Vec::new();
        }
        vec![Inject::Button { b, down }]
    }

    /// Foco perdido, conexão caída, troca de sessão: solta tudo, do último para o primeiro.
    pub fn release_all(&mut self) -> Vec<Inject> {
        let mut out: Vec<Inject> = self
            .buttons
            .drain(..)
            .rev()
            .map(|b| Inject::Button { b, down: false })
            .collect();
        out.extend(
            self.keys
                .drain(..)
                .rev()
                .map(|scan| Inject::Key { scan, down: false }),
        );
        out
    }

    fn release_key(&mut self, scan: Scan) -> bool {
        match self.keys.iter().position(|k| *k == scan) {
            Some(i) => {
                self.keys.remove(i);
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sc(code: u16, extended: bool) -> Scan {
        Scan { code, extended }
    }
    fn dn(code: u16, ext: bool) -> KeyAction {
        KeyAction::Key {
            scan: sc(code, ext),
            down: true,
        }
    }
    fn up(code: u16, ext: bool) -> KeyAction {
        KeyAction::Key {
            scan: sc(code, ext),
            down: false,
        }
    }
    fn iup(code: u16, ext: bool) -> Inject {
        Inject::Key {
            scan: sc(code, ext),
            down: false,
        }
    }

    #[test]
    fn soltar_tudo_solta_teclas_e_botoes_e_so_uma_vez() {
        let mut p = Pressed::new();
        p.key(dn(0x1D, false));
        p.key(dn(0x2A, false));
        p.button(Button::Left, true);
        let solto = p.release_all();
        assert_eq!(solto.len(), 3);
        assert!(
            solto.contains(&iup(0x1D, false))
                && solto.contains(&iup(0x2A, false))
                && solto.contains(&Inject::Button {
                    b: Button::Left,
                    down: false
                })
        );
        assert!(p.release_all().is_empty());
    }

    #[test]
    fn soltar_o_que_nao_esta_apertado_nao_gera_nada() {
        let mut p = Pressed::new();
        assert!(p.key(up(0x1D, false)).is_empty());
        assert!(p.button(Button::Right, false).is_empty());
    }

    #[test]
    fn repeticao_de_tecla_apertada_passa() {
        let mut p = Pressed::new();
        assert_eq!(p.key(dn(0x1E, false)).len(), 1);
        assert_eq!(p.key(dn(0x1E, false)).len(), 1);
        assert_eq!(p.release_all().len(), 1);
    }

    #[test]
    fn texto_de_altgr_solta_ctrl_e_alt_antes() {
        let mut p = Pressed::new();
        p.key(dn(0x1D, false)); // o navegador manda Ctrl esquerdo + Alt direito
        p.key(dn(0x38, true));
        let saida = p.key(KeyAction::Text {
            s: "é".into(),
            altgr: true,
        });
        // primeiro o Alt, com o Ctrl ainda apertado (um Alt solto sozinho ativaria a barra de
        // menus), depois o Ctrl, depois o texto
        assert_eq!(
            saida,
            vec![iup(0x38, true), iup(0x1D, false), Inject::Text("é".into())]
        );
        // as solturas de verdade já não geram nada
        assert!(p.key(up(0x38, true)).is_empty() && p.key(up(0x1D, false)).is_empty());
    }

    #[test]
    fn texto_comum_nao_mexe_no_shift() {
        let mut p = Pressed::new();
        p.key(dn(0x2A, false));
        assert_eq!(
            p.key(KeyAction::Text {
                s: "A".into(),
                altgr: false
            }),
            vec![Inject::Text("A".into())]
        );
    }
}
