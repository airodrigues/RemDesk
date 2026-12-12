//! A escala do Windows ajustada à tela de quem controla (design de 2026-12-12).
//!
//! Regra pura: qual degrau usar, o que trocar em cada monitor e o que devolver depois. Os
//! valores de escala são **relativos à recomendada** do monitor, como o Windows os guarda; a
//! volta grava o valor cru de antes (pode estar fora da faixa aceita, e o Windows o trata pelo
//! limite).

use serde::{Deserialize, Serialize};

/// A escada de escalas do Windows, em %.
pub const STEPS: [u32; 12] = [100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500];

/// Um monitor como o Windows o mostra agora.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonScale {
    /// O caminho do monitor (`monitorDevicePath`): o mesmo depois de reiniciar.
    pub id: String,
    /// `\\.\DISPLAYn`, só para o registro.
    pub name: String,
    pub min_rel: i32,
    pub cur_rel: i32,
    pub max_rel: i32,
}

/// Um pedido de troca: o monitor `id` passa ao valor relativo `rel`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetRel {
    pub id: String,
    pub rel: i32,
}

/// Um monitor no arquivo do "antes".
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BeforeMon {
    pub id: String,
    /// O valor cru de antes do primeiro ajuste; nunca muda enquanto o arquivo existe.
    pub before_rel: i32,
    /// O valor que o RemDesk aplicou por último.
    pub applied_rel: i32,
}

/// O arquivo do "antes": de que conta e de quais monitores.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Before {
    pub sid: String,
    pub mons: Vec<BeforeMon>,
}

/// O degrau pedido pela tela de quem controla; `None` quando não há o que ajustar.
pub fn target_pct(dpr: f64, touch: bool, on: bool) -> Option<u32> {
    if touch || !on || !dpr.is_finite() || dpr <= 0.0 {
        return None;
    }
    let want = (dpr * 100.0).round().min(f64::from(u32::MAX)) as u32;
    STEPS
        .iter()
        .copied()
        .filter(|&p| p <= want)
        .next_back()
        .filter(|&p| p > 100)
}

/// O índice na escada de um valor relativo, limitado à escada.
fn index_of(m: &MonScale, rel: i32) -> usize {
    let i = i64::from(rel) - i64::from(m.min_rel);
    i.clamp(0, STEPS.len() as i64 - 1) as usize
}

/// A porcentagem de um valor relativo (o índice é limitado à escada).
pub fn pct_of(m: &MonScale, rel: i32) -> u32 {
    STEPS[index_of(m, rel)]
}

/// O valor relativo do maior degrau até `pct`, dentro do que o monitor aceita.
pub fn rel_for(m: &MonScale, pct: u32) -> i32 {
    let idx = STEPS.iter().rposition(|&p| p <= pct).unwrap_or(0) as i32;
    (m.min_rel + idx).clamp(m.min_rel, m.max_rel.max(m.min_rel))
}

/// O que trocar para chegar a `target` e o arquivo do "antes" atualizado (`None` quando nada
/// fica diferente do antes e não havia arquivo).
pub fn plan_apply(
    mons: &[MonScale],
    before: Option<&Before>,
    sid: &str,
    target: u32,
) -> (Option<Before>, Vec<SetRel>) {
    let mut out = before.cloned().unwrap_or_else(|| Before {
        sid: sid.to_string(),
        mons: Vec::new(),
    });
    let mut sets = Vec::new();
    let mut changed = false;
    for m in mons {
        let known = out.mons.iter().position(|b| b.id == m.id);
        let before_rel = known.map_or(m.cur_rel, |i| out.mons[i].before_rel);
        let want = if target > pct_of(m, before_rel) {
            rel_for(m, target)
        } else {
            before_rel
        };
        if want != m.cur_rel {
            sets.push(SetRel {
                id: m.id.clone(),
                rel: want,
            });
        }
        match known {
            Some(i) => out.mons[i].applied_rel = want,
            None if want != before_rel => out.mons.push(BeforeMon {
                id: m.id.clone(),
                before_rel,
                applied_rel: want,
            }),
            None => {}
        }
        changed |= want != before_rel;
    }
    let keep = before.is_some() || changed;
    (keep.then_some(out), sets)
}

/// O que trocar para voltar ao antes. Monitor que sumiu é pulado; monitor que o dono mudou à
/// mão (não está mais no valor aplicado) fica como ele deixou.
pub fn plan_restore(mons: &[MonScale], before: &Before) -> Vec<SetRel> {
    before
        .mons
        .iter()
        .filter_map(|b| {
            let m = mons.iter().find(|m| m.id == b.id)?;
            (m.cur_rel == b.applied_rel && m.cur_rel != b.before_rel).then(|| SetRel {
                id: b.id.clone(),
                rel: b.before_rel,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m1() -> MonScale {
        MonScale {
            id: "m1".into(),
            name: "\\\\.\\DISPLAY1".into(),
            min_rel: 0,
            cur_rel: 0,
            max_rel: 5,
        }
    }
    fn m2() -> MonScale {
        MonScale {
            id: "m2".into(),
            name: "\\\\.\\DISPLAY2".into(),
            min_rel: -2,
            cur_rel: -4,
            max_rel: 2,
        }
    }
    fn set(id: &str, rel: i32) -> SetRel {
        SetRel { id: id.into(), rel }
    }
    fn bm(id: &str, before_rel: i32, applied_rel: i32) -> BeforeMon {
        BeforeMon {
            id: id.into(),
            before_rel,
            applied_rel,
        }
    }

    #[test]
    fn alvo_segue_a_escala_do_aparelho() {
        assert_eq!(target_pct(1.5, false, true), Some(150));
        assert_eq!(target_pct(1.65, false, true), Some(150)); // zoom do Chrome 110%
        assert_eq!(target_pct(1.25, false, true), Some(125));
        assert_eq!(target_pct(1.0, false, true), None); // nada a fazer
        assert_eq!(target_pct(1.5, true, true), None); // celular
        assert_eq!(target_pct(1.5, false, false), None); // botão desligado
        for d in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(target_pct(d, false, true), None);
        }
        assert_eq!(target_pct(7.0, false, true), Some(500));
    }

    #[test]
    fn porcentagem_do_valor_cru_e_limitada() {
        assert_eq!(pct_of(&m1(), 0), 100);
        assert_eq!(pct_of(&m1(), 2), 150);
        assert_eq!(pct_of(&m2(), -4), 100);
        assert_eq!(pct_of(&m2(), 0), 150);
        assert_eq!(rel_for(&m1(), 150), 2);
        assert_eq!(rel_for(&m2(), 150), 0);
        assert_eq!(rel_for(&m1(), 500), 5); // 225%, o máximo dele
    }

    #[test]
    fn aplicar_guarda_o_cru_de_antes_e_o_aplicado() {
        let (b, sets) = plan_apply(&[m1(), m2()], None, "S-1", 150);
        assert_eq!(sets, vec![set("m1", 2), set("m2", 0)]);
        assert_eq!(
            b.unwrap(),
            Before {
                sid: "S-1".into(),
                mons: vec![bm("m1", 0, 2), bm("m2", -4, 0)],
            }
        );
    }

    #[test]
    fn outro_aparelho_vai_direto_e_o_antes_nao_muda() {
        // aplicado 150; o computador da empresa pede 125
        let (b0, _) = plan_apply(&[m1(), m2()], None, "S-1", 150);
        let agora = [
            MonScale { cur_rel: 2, ..m1() },
            MonScale { cur_rel: 0, ..m2() },
        ];
        let (b, sets) = plan_apply(&agora, b0.as_ref(), "S-1", 125);
        assert_eq!(sets, vec![set("m1", 1), set("m2", -1)]);
        let b = b.unwrap();
        assert_eq!(b.mons, vec![bm("m1", 0, 1), bm("m2", -4, -1)]);
    }

    #[test]
    fn nunca_abaixo_da_de_antes() {
        let alto = MonScale { cur_rel: 3, ..m1() }; // já 175%
        let (b, sets) = plan_apply(&[alto], None, "S-1", 150);
        assert!(sets.is_empty());
        assert_eq!(b, None); // nada tocado, nada a guardar
    }

    #[test]
    fn voltar_respeita_mudanca_a_mao_e_pula_monitor_que_sumiu() {
        let b = Before {
            sid: "S-1".into(),
            mons: vec![bm("m1", 0, 2), bm("m2", -4, 0), bm("m3", 0, 2)],
        };
        let agora = [
            MonScale { cur_rel: 3, ..m1() }, // o dono pôs 175% à mão
            MonScale { cur_rel: 0, ..m2() },
        ];
        assert_eq!(plan_restore(&agora, &b), vec![set("m2", -4)]);
    }
}
