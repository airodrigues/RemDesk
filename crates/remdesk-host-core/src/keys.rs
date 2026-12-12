//! Teclas: tabela de códigos e a regra texto, tecla ou nada.
//!
//! A página manda os fatos de cada tecla (`KeyboardEvent.code`, `key` e modificadores);
//! a decisão fica aqui, onde tem teste. Caractere comum vai como texto (assim o acento e o
//! ç chegam certos, qualquer que seja o layout do desktop); atalho vai como tecla, pela
//! posição. Depois de uma tecla morta (`key: "Dead"`), o texto da tecla seguinte vem da
//! página pelo evento `input` (ajuste 4 do G9.3), não daqui.

use serde::Deserialize;

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct KeyEvent {
    pub code: String,
    pub key: String,
    pub down: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub meta: bool,
    pub altgr: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum KeyMode {
    /// Caractere como texto, atalho como tecla.
    Mixed,
    /// Tudo como tecla, pela posição (telas seguras: vale o layout do desktop).
    PositionOnly,
}

/// Código de varredura do teclado (conjunto 1), como o Windows recebe.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Scan {
    pub code: u16,
    pub extended: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub enum KeyAction {
    Text { s: String, altgr: bool },
    Key { scan: Scan, down: bool },
    Ignore,
}

const fn n(code: u16) -> Scan {
    Scan {
        code,
        extended: false,
    }
}
const fn e(code: u16) -> Scan {
    Scan {
        code,
        extended: true,
    }
}

/// `KeyboardEvent.code` → código de varredura. Fonte: a tabela de códigos de varredura do
/// teclado de PC (conjunto 1), com o prefixo E0 marcado como `extended`.
const TABLE: &[(&str, Scan)] = &[
    ("Escape", n(0x01)),
    ("Digit1", n(0x02)),
    ("Digit2", n(0x03)),
    ("Digit3", n(0x04)),
    ("Digit4", n(0x05)),
    ("Digit5", n(0x06)),
    ("Digit6", n(0x07)),
    ("Digit7", n(0x08)),
    ("Digit8", n(0x09)),
    ("Digit9", n(0x0A)),
    ("Digit0", n(0x0B)),
    ("Minus", n(0x0C)),
    ("Equal", n(0x0D)),
    ("Backspace", n(0x0E)),
    ("Tab", n(0x0F)),
    ("KeyQ", n(0x10)),
    ("KeyW", n(0x11)),
    ("KeyE", n(0x12)),
    ("KeyR", n(0x13)),
    ("KeyT", n(0x14)),
    ("KeyY", n(0x15)),
    ("KeyU", n(0x16)),
    ("KeyI", n(0x17)),
    ("KeyO", n(0x18)),
    ("KeyP", n(0x19)),
    ("BracketLeft", n(0x1A)),
    ("BracketRight", n(0x1B)),
    ("Enter", n(0x1C)),
    ("NumpadEnter", e(0x1C)),
    ("ControlLeft", n(0x1D)),
    ("ControlRight", e(0x1D)),
    ("KeyA", n(0x1E)),
    ("KeyS", n(0x1F)),
    ("KeyD", n(0x20)),
    ("KeyF", n(0x21)),
    ("KeyG", n(0x22)),
    ("KeyH", n(0x23)),
    ("KeyJ", n(0x24)),
    ("KeyK", n(0x25)),
    ("KeyL", n(0x26)),
    ("Semicolon", n(0x27)),
    ("Quote", n(0x28)),
    ("Backquote", n(0x29)),
    ("ShiftLeft", n(0x2A)),
    ("Backslash", n(0x2B)),
    ("KeyZ", n(0x2C)),
    ("KeyX", n(0x2D)),
    ("KeyC", n(0x2E)),
    ("KeyV", n(0x2F)),
    ("KeyB", n(0x30)),
    ("KeyN", n(0x31)),
    ("KeyM", n(0x32)),
    ("Comma", n(0x33)),
    ("Period", n(0x34)),
    ("Slash", n(0x35)),
    ("NumpadDivide", e(0x35)),
    ("ShiftRight", n(0x36)),
    ("NumpadMultiply", n(0x37)),
    ("PrintScreen", e(0x37)),
    ("AltLeft", n(0x38)),
    ("AltRight", e(0x38)),
    ("Space", n(0x39)),
    ("CapsLock", n(0x3A)),
    ("F1", n(0x3B)),
    ("F2", n(0x3C)),
    ("F3", n(0x3D)),
    ("F4", n(0x3E)),
    ("F5", n(0x3F)),
    ("F6", n(0x40)),
    ("F7", n(0x41)),
    ("F8", n(0x42)),
    ("F9", n(0x43)),
    ("F10", n(0x44)),
    // ao contrário do que a convenção das mensagens do Windows sugere: pelo SendInput, o 0x45
    // sem prefixo é o NumLock, e com o prefixo estendido é a Pause (conferido no desktop)
    ("Pause", e(0x45)),
    ("NumLock", n(0x45)),
    ("ScrollLock", n(0x46)),
    ("Numpad7", n(0x47)),
    ("Home", e(0x47)),
    ("Numpad8", n(0x48)),
    ("ArrowUp", e(0x48)),
    ("Numpad9", n(0x49)),
    ("PageUp", e(0x49)),
    ("NumpadSubtract", n(0x4A)),
    ("Numpad4", n(0x4B)),
    ("ArrowLeft", e(0x4B)),
    ("Numpad5", n(0x4C)),
    ("Numpad6", n(0x4D)),
    ("ArrowRight", e(0x4D)),
    ("NumpadAdd", n(0x4E)),
    ("Numpad1", n(0x4F)),
    ("End", e(0x4F)),
    ("Numpad2", n(0x50)),
    ("ArrowDown", e(0x50)),
    ("Numpad3", n(0x51)),
    ("PageDown", e(0x51)),
    ("Numpad0", n(0x52)),
    ("Insert", e(0x52)),
    ("NumpadDecimal", n(0x53)),
    ("Delete", e(0x53)),
    ("IntlBackslash", n(0x56)),
    ("F11", n(0x57)),
    ("F12", n(0x58)),
    ("MetaLeft", e(0x5B)),
    ("MetaRight", e(0x5C)),
    ("ContextMenu", e(0x5D)),
    ("IntlRo", n(0x73)),
    ("NumpadComma", n(0x7E)),
];

pub fn scan_of(code: &str) -> Option<Scan> {
    TABLE.iter().find(|(c, _)| *c == code).map(|(_, s)| *s)
}

pub fn classify(ev: &KeyEvent, mode: KeyMode) -> KeyAction {
    if mode == KeyMode::Mixed {
        if ev.key == "Dead" {
            return KeyAction::Ignore;
        }
        // o Espaço vai como tecla: botões, caixas de marcar e players reagem à tecla, não ao caractere
        let one_char = ev.key.chars().count() == 1 && ev.code != "Space";
        if one_char && (ev.altgr || !(ev.ctrl || ev.alt || ev.meta)) {
            return if ev.down {
                KeyAction::Text {
                    s: ev.key.clone(),
                    altgr: ev.altgr,
                }
            } else {
                KeyAction::Ignore
            };
        }
    }
    match scan_of(&ev.code) {
        Some(scan) => KeyAction::Key {
            scan,
            down: ev.down,
        },
        None => KeyAction::Ignore,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(code: &str, key: &str, mods: &str) -> KeyEvent {
        KeyEvent {
            code: code.into(),
            key: key.into(),
            down: true,
            ctrl: mods.contains('c'),
            alt: mods.contains('a'),
            meta: mods.contains('m'),
            altgr: mods.contains('g'),
        }
    }
    fn sc(code: u16, extended: bool) -> Scan {
        Scan { code, extended }
    }

    #[test]
    fn tabela_de_teclas() {
        for (code, s) in [
            ("KeyA", sc(0x1E, false)),
            ("Digit1", sc(0x02, false)),
            ("Enter", sc(0x1C, false)),
            ("NumpadEnter", sc(0x1C, true)),
            ("Escape", sc(0x01, false)),
            ("Tab", sc(0x0F, false)),
            ("Space", sc(0x39, false)),
            ("Backspace", sc(0x0E, false)),
            ("ShiftLeft", sc(0x2A, false)),
            ("ShiftRight", sc(0x36, false)),
            ("ControlLeft", sc(0x1D, false)),
            ("ControlRight", sc(0x1D, true)),
            ("AltLeft", sc(0x38, false)),
            ("AltRight", sc(0x38, true)),
            ("MetaLeft", sc(0x5B, true)),
            ("ContextMenu", sc(0x5D, true)),
            ("F1", sc(0x3B, false)),
            ("F12", sc(0x58, false)),
            ("Delete", sc(0x53, true)),
            ("Insert", sc(0x52, true)),
            ("Home", sc(0x47, true)),
            ("End", sc(0x4F, true)),
            ("PageUp", sc(0x49, true)),
            ("PageDown", sc(0x51, true)),
            ("ArrowUp", sc(0x48, true)),
            ("ArrowDown", sc(0x50, true)),
            ("ArrowLeft", sc(0x4B, true)),
            ("ArrowRight", sc(0x4D, true)),
            ("NumpadDivide", sc(0x35, true)),
            ("IntlBackslash", sc(0x56, false)),
            ("IntlRo", sc(0x73, false)),
        ] {
            assert_eq!(scan_of(code), Some(s), "{code}");
        }
        assert_eq!(scan_of("TeclaQueNaoExiste"), None);
    }

    /// As 104 teclas do padrão americano, mais IntlBackslash, IntlRo e NumpadComma (ABNT2).
    const LISTA: &[&str] = &[
        "Escape",
        "F1",
        "F2",
        "F3",
        "F4",
        "F5",
        "F6",
        "F7",
        "F8",
        "F9",
        "F10",
        "F11",
        "F12",
        "PrintScreen",
        "ScrollLock",
        "Pause",
        "Backquote",
        "Digit1",
        "Digit2",
        "Digit3",
        "Digit4",
        "Digit5",
        "Digit6",
        "Digit7",
        "Digit8",
        "Digit9",
        "Digit0",
        "Minus",
        "Equal",
        "Backspace",
        "Tab",
        "KeyQ",
        "KeyW",
        "KeyE",
        "KeyR",
        "KeyT",
        "KeyY",
        "KeyU",
        "KeyI",
        "KeyO",
        "KeyP",
        "BracketLeft",
        "BracketRight",
        "Backslash",
        "CapsLock",
        "KeyA",
        "KeyS",
        "KeyD",
        "KeyF",
        "KeyG",
        "KeyH",
        "KeyJ",
        "KeyK",
        "KeyL",
        "Semicolon",
        "Quote",
        "Enter",
        "ShiftLeft",
        "KeyZ",
        "KeyX",
        "KeyC",
        "KeyV",
        "KeyB",
        "KeyN",
        "KeyM",
        "Comma",
        "Period",
        "Slash",
        "ShiftRight",
        "ControlLeft",
        "MetaLeft",
        "AltLeft",
        "Space",
        "AltRight",
        "MetaRight",
        "ContextMenu",
        "ControlRight",
        "Insert",
        "Home",
        "PageUp",
        "Delete",
        "End",
        "PageDown",
        "ArrowUp",
        "ArrowLeft",
        "ArrowDown",
        "ArrowRight",
        "NumLock",
        "NumpadDivide",
        "NumpadMultiply",
        "NumpadSubtract",
        "Numpad7",
        "Numpad8",
        "Numpad9",
        "NumpadAdd",
        "Numpad4",
        "Numpad5",
        "Numpad6",
        "Numpad1",
        "Numpad2",
        "Numpad3",
        "NumpadEnter",
        "Numpad0",
        "NumpadDecimal",
        "IntlBackslash",
        "IntlRo",
        "NumpadComma",
    ];

    #[test]
    fn toda_tecla_de_um_teclado_comum_tem_entrada() {
        assert_eq!(LISTA.len(), 107);
        let mut vistos = std::collections::HashSet::new();
        for c in LISTA {
            let s = scan_of(c);
            assert!(s.is_some(), "{c}");
            assert!(vistos.insert(s), "código repetido: {c}");
        }
    }

    #[test]
    fn numlock_e_pause_como_o_windows_recebe_por_codigo_de_varredura() {
        // conferido no desktop com `remdesk diag-input --numlock`: o 0x45 sem o prefixo
        // estendido liga e desliga o NumLock; com o prefixo, não
        assert_eq!(
            scan_of("NumLock"),
            Some(Scan {
                code: 0x45,
                extended: false
            })
        );
        assert_eq!(
            scan_of("Pause"),
            Some(Scan {
                code: 0x45,
                extended: true
            })
        );
    }

    #[test]
    fn espaco_vai_como_tecla_para_botoes_e_caixas_de_marcar() {
        // botões, caixas de marcar e players reagem à tecla Espaço, não ao caractere
        for down in [true, false] {
            let e = KeyEvent {
                down,
                ..ev("Space", " ", "")
            };
            assert_eq!(
                classify(&e, KeyMode::Mixed),
                KeyAction::Key {
                    scan: scan_of("Space").unwrap(),
                    down
                }
            );
        }
    }

    #[test]
    fn caractere_vai_como_texto() {
        for k in ["a", "A", "ç", "é", "ã", "1", "?"] {
            assert_eq!(
                classify(&ev("KeyX", k, ""), KeyMode::Mixed),
                KeyAction::Text {
                    s: k.into(),
                    altgr: false
                },
                "{k}"
            );
        }
        let solta = KeyEvent {
            down: false,
            ..ev("KeyA", "a", "")
        };
        assert_eq!(classify(&solta, KeyMode::Mixed), KeyAction::Ignore);
        assert_eq!(
            classify(&ev("Quote", "Dead", ""), KeyMode::Mixed),
            KeyAction::Ignore
        );
    }

    #[test]
    fn atalho_vai_como_tecla_pela_posicao() {
        assert_eq!(
            classify(&ev("KeyC", "c", "c"), KeyMode::Mixed),
            KeyAction::Key {
                scan: sc(0x2E, false),
                down: true
            }
        );
        assert_eq!(
            classify(&ev("Tab", "Tab", "a"), KeyMode::Mixed),
            KeyAction::Key {
                scan: sc(0x0F, false),
                down: true
            }
        );
        assert_eq!(
            classify(&ev("KeyR", "r", "m"), KeyMode::Mixed),
            KeyAction::Key {
                scan: sc(0x13, false),
                down: true
            }
        );
        assert_eq!(
            classify(&ev("Enter", "Enter", ""), KeyMode::Mixed),
            KeyAction::Key {
                scan: sc(0x1C, false),
                down: true
            }
        );
        // Ctrl+Alt de verdade
        assert_eq!(
            classify(&ev("KeyE", "e", "ca"), KeyMode::Mixed),
            KeyAction::Key {
                scan: sc(0x12, false),
                down: true
            }
        );
    }

    #[test]
    fn caractere_de_altgr_vai_como_texto() {
        assert_eq!(
            classify(&ev("KeyE", "é", "cag"), KeyMode::Mixed),
            KeyAction::Text {
                s: "é".into(),
                altgr: true
            }
        );
        assert_eq!(
            classify(&ev("Comma", "ç", "cag"), KeyMode::Mixed),
            KeyAction::Text {
                s: "ç".into(),
                altgr: true
            }
        );
    }

    #[test]
    fn modo_pela_posicao_nunca_manda_texto() {
        assert_eq!(
            classify(&ev("KeyA", "a", ""), KeyMode::PositionOnly),
            KeyAction::Key {
                scan: sc(0x1E, false),
                down: true
            }
        );
        assert_eq!(
            classify(&ev("Quote", "Dead", ""), KeyMode::PositionOnly),
            KeyAction::Key {
                scan: sc(0x28, false),
                down: true
            }
        );
    }
}
