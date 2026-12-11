//! Monitores do desktop e conversão da posição do mouse.
//!
//! A página manda a posição como fração do monitor mostrado (`nx`, `ny` de 0 a 65535).
//! Aqui ela vira pixel físico do desktop e, para o Windows, posição absoluta de 0 a 65535
//! na área virtual que junta todos os monitores (que pode começar em coordenada negativa).

use serde::Serialize;

/// Um monitor, em pixels físicos.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Monitor {
    pub id: u32,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub primary: bool,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Layout {
    pub monitors: Vec<Monitor>,
}

const FULL: i64 = 65535;

/// `round(a × b / c)` para valores não negativos; `c = 0` dá 0.
fn mul_div_round(a: i64, b: i64, c: i64) -> i64 {
    if c <= 0 {
        0
    } else {
        (a * b + c / 2) / c
    }
}

impl Layout {
    /// O monitor pedido; se ele sumiu ou nenhum foi pedido, o principal; sem monitores, `None`.
    pub fn pick(&self, wanted: Option<u32>) -> Option<&Monitor> {
        wanted
            .and_then(|id| self.monitors.iter().find(|m| m.id == id))
            .or_else(|| self.monitors.iter().find(|m| m.primary))
            .or_else(|| self.monitors.first())
    }

    /// `x`, `y`, largura e altura da área que junta todos os monitores.
    pub fn virtual_bounds(&self) -> Option<(i32, i32, u32, u32)> {
        let first = self.monitors.first()?;
        let (mut x0, mut y0) = (i64::from(first.x), i64::from(first.y));
        let (mut x1, mut y1) = (x0 + i64::from(first.w), y0 + i64::from(first.h));
        for m in &self.monitors[1..] {
            x0 = x0.min(i64::from(m.x));
            y0 = y0.min(i64::from(m.y));
            x1 = x1.max(i64::from(m.x) + i64::from(m.w));
            y1 = y1.max(i64::from(m.y) + i64::from(m.h));
        }
        Some((x0 as i32, y0 as i32, (x1 - x0) as u32, (y1 - y0) as u32))
    }

    /// Pixel físico do desktop. Monitor que não existe: `None` (a posição é descartada).
    pub fn to_pixel(&self, monitor: u32, nx: u16, ny: u16) -> Option<(i32, i32)> {
        let m = self.monitors.iter().find(|m| m.id == monitor)?;
        let px = i64::from(m.x) + mul_div_round(i64::from(nx), i64::from(m.w) - 1, FULL);
        let py = i64::from(m.y) + mul_div_round(i64::from(ny), i64::from(m.h) - 1, FULL);
        Some((px as i32, py as i32))
    }

    /// Posição absoluta para o Windows: 0 a 65535 na área virtual.
    pub fn to_absolute(&self, monitor: u32, nx: u16, ny: u16) -> Option<(i32, i32)> {
        let (px, py) = self.to_pixel(monitor, nx, ny)?;
        let (vx, vy, vw, vh) = self.virtual_bounds()?;
        let ax = mul_div_round(i64::from(px) - i64::from(vx), FULL, i64::from(vw) - 1);
        let ay = mul_div_round(i64::from(py) - i64::from(vy), FULL, i64::from(vh) - 1);
        Some((ax as i32, ay as i32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
                    y: 120,
                    w: 1920,
                    h: 1200,
                    primary: false,
                },
            ],
        }
    }

    #[test]
    fn area_virtual_comeca_no_negativo() {
        assert_eq!(casa().virtual_bounds(), Some((-1920, 0, 4480, 1440)));
    }

    #[test]
    fn cantos_em_pixels() {
        let l = casa();
        assert_eq!(l.to_pixel(1, 0, 0), Some((0, 0)));
        assert_eq!(l.to_pixel(1, 65535, 65535), Some((2559, 1439)));
        assert_eq!(l.to_pixel(2, 0, 0), Some((-1920, 120)));
        assert_eq!(l.to_pixel(2, 65535, 65535), Some((-1, 1319)));
    }

    #[test]
    fn cantos_no_formato_do_windows() {
        let l = casa();
        assert_eq!(l.to_absolute(2, 0, 0), Some((0, 5465))); // (-1920, 120)
        assert_eq!(l.to_absolute(2, 65535, 65535), Some((28078, 60070))); // (-1, 1319)
        assert_eq!(l.to_absolute(1, 0, 0), Some((28093, 0))); // (0, 0)
        assert_eq!(l.to_absolute(1, 65535, 65535), Some((65535, 65535)));
    }

    #[test]
    fn monitor_que_sumiu_cai_para_o_principal() {
        let l = casa();
        assert_eq!(l.pick(Some(2)).unwrap().id, 2);
        assert_eq!(l.pick(Some(7)).unwrap().id, 1);
        assert_eq!(l.pick(None).unwrap().id, 1);
        assert_eq!(l.to_pixel(7, 0, 0), None); // posição em monitor que não existe é descartada
        assert_eq!(Layout::default().pick(None), None);
        assert_eq!(Layout::default().to_absolute(1, 0, 0), None);
    }

    #[test]
    fn um_monitor_so_de_um_pixel_nao_divide_por_zero() {
        let l = Layout {
            monitors: vec![Monitor {
                id: 1,
                x: 0,
                y: 0,
                w: 1,
                h: 1,
                primary: true,
            }],
        };
        assert_eq!(l.to_absolute(1, 65535, 65535), Some((0, 0)));
    }
}
