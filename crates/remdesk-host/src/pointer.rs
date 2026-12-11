//! O desenho do ponteiro do mouse, como o Windows entrega, convertido em RGBA.
//!
//! Os pontos de "inverter a cor de baixo" (o cursor de texto é feito deles) não existem em
//! RGBA: ficam pretos, com um contorno branco de 1 ponto, para aparecer em fundo claro e escuro.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ShapeKind {
    /// 1 bit por ponto: máscara E e depois máscara OU-exclusivo (altura dobrada).
    Monochrome,
    /// BGRA com transparência.
    Color,
    /// BGRA em que o alfa diz: 0 = pinta a cor; 255 = OU-exclusivo com a tela.
    MaskedColor,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PointerImage {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq)]
enum Px {
    Clear,
    Paint([u8; 4]),
    Invert,
}

/// Converte o desenho; `h` é a altura que o Windows informa (dobrada no monocromático).
pub fn convert(kind: ShapeKind, w: u32, h: u32, pitch: u32, data: &[u8]) -> Option<PointerImage> {
    let (w, pitch) = (w as usize, pitch as usize);
    let rows = match kind {
        ShapeKind::Monochrome if h.is_multiple_of(2) => h as usize / 2,
        ShapeKind::Monochrome => return None,
        _ => h as usize,
    };
    if w == 0 || rows == 0 || data.len() < pitch * h as usize {
        return None;
    }
    let mut px = vec![Px::Clear; w * rows];
    match kind {
        ShapeKind::Monochrome => {
            if pitch * 8 < w {
                return None;
            }
            let bit = |row: usize, x: usize| data[row * pitch + x / 8] & (0x80 >> (x % 8)) != 0;
            for y in 0..rows {
                for x in 0..w {
                    px[y * w + x] = match (bit(y, x), bit(y + rows, x)) {
                        (false, false) => Px::Paint([0, 0, 0, 255]),
                        (false, true) => Px::Paint([255, 255, 255, 255]),
                        (true, false) => Px::Clear,
                        (true, true) => Px::Invert,
                    };
                }
            }
        }
        ShapeKind::Color | ShapeKind::MaskedColor => {
            if pitch < w * 4 {
                return None;
            }
            for y in 0..rows {
                for x in 0..w {
                    let i = y * pitch + x * 4;
                    let (b, g, r, a) = (data[i], data[i + 1], data[i + 2], data[i + 3]);
                    px[y * w + x] = match kind {
                        ShapeKind::Color => Px::Paint([r, g, b, a]),
                        _ if a == 0 => Px::Paint([r, g, b, 255]),
                        _ if (r, g, b) == (0, 0, 0) => Px::Clear,
                        _ => Px::Invert,
                    };
                }
            }
        }
    }
    let at = |x: isize, y: isize| -> Option<Px> {
        (x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < rows)
            .then(|| px[y as usize * w + x as usize])
    };
    let mut rgba = Vec::with_capacity(w * rows * 4);
    for y in 0..rows as isize {
        for x in 0..w as isize {
            let p = match at(x, y) {
                Some(Px::Paint(c)) => c,
                Some(Px::Invert) => [0, 0, 0, 255],
                _ => {
                    let near = (-1..=1)
                        .any(|dy| (-1..=1).any(|dx| at(x + dx, y + dy) == Some(Px::Invert)));
                    if near {
                        [255, 255, 255, 255]
                    } else {
                        [0, 0, 0, 0]
                    }
                }
            };
            rgba.extend_from_slice(&p);
        }
    }
    Some(PointerImage {
        w: w as u32,
        h: rows as u32,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(s: &PointerImage, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * s.w + x) * 4) as usize;
        s.rgba[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn colorido_troca_azul_e_vermelho() {
        // 1x1, BGRA (10, 20, 30, 200)
        let s = convert(ShapeKind::Color, 1, 1, 4, &[10, 20, 30, 200]).unwrap();
        assert_eq!((s.w, s.h), (1, 1));
        assert_eq!(px(&s, 0, 0), [30, 20, 10, 200]);
    }

    #[test]
    fn monocromatico_preto_branco_transparente_e_inverter() {
        // 5x1: máscara E (linha 1) e OU-exclusivo (linha 2), 1 bit por ponto, do bit mais alto
        // pontos: (E,X) = (0,0) preto, (0,1) branco, (1,0) transparente, (1,0) transparente
        // vizinho do seguinte (vira contorno branco), (1,1) inverter
        let and = 0b0011_1000u8;
        let xor = 0b0100_1000u8;
        let s = convert(ShapeKind::Monochrome, 5, 2, 1, &[and, xor]).unwrap();
        assert_eq!((s.w, s.h), (5, 1));
        assert_eq!(px(&s, 0, 0), [0, 0, 0, 255]);
        assert_eq!(px(&s, 1, 0), [255, 255, 255, 255]);
        assert_eq!(px(&s, 2, 0), [0, 0, 0, 0]);
        assert_eq!(px(&s, 3, 0), [255, 255, 255, 255]);
        assert_eq!(px(&s, 4, 0), [0, 0, 0, 255]);
    }

    #[test]
    fn inverter_ganha_contorno_branco_onde_e_transparente() {
        // 3x3 monocromático: só o centro é "inverter", o resto é transparente
        let and = [0b1110_0000u8, 0b1110_0000, 0b1110_0000];
        let xor = [0u8, 0b0100_0000, 0];
        let data: Vec<u8> = and.iter().chain(xor.iter()).copied().collect();
        let s = convert(ShapeKind::Monochrome, 3, 6, 1, &data).unwrap();
        assert_eq!(px(&s, 1, 1), [0, 0, 0, 255]);
        for (x, y) in [
            (0, 0),
            (1, 0),
            (2, 0),
            (0, 1),
            (2, 1),
            (0, 2),
            (1, 2),
            (2, 2),
        ] {
            assert_eq!(px(&s, x, y), [255, 255, 255, 255], "({x},{y})");
        }
    }

    #[test]
    fn colorido_mascarado() {
        // 3x1 BGRA: alfa 0 = cor; alfa 255 com cor 0 = transparente; alfa 255 com cor = inverter
        let d = [1, 2, 3, 0, 0, 0, 0, 255, 9, 9, 9, 255];
        let s = convert(ShapeKind::MaskedColor, 3, 1, 12, &d).unwrap();
        assert_eq!(px(&s, 0, 0), [3, 2, 1, 255]);
        assert_eq!(px(&s, 2, 0), [0, 0, 0, 255]);
        // o transparente vizinho de um "inverter" vira contorno branco
        assert_eq!(px(&s, 1, 0), [255, 255, 255, 255]);
    }

    #[test]
    fn dados_curtos_sao_recusados() {
        assert!(convert(ShapeKind::Color, 2, 2, 8, &[0; 15]).is_none());
        assert!(convert(ShapeKind::Monochrome, 8, 1, 1, &[0]).is_none());
        assert!(convert(ShapeKind::Color, 0, 0, 0, &[]).is_none());
    }
}
