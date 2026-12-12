//! A escala do Windows ajustada à tela de quem controla (design de 2026-12-12).
//!
//! Regra pura: qual degrau usar, o que trocar em cada monitor e o que devolver depois. Os
//! valores de escala são **relativos à recomendada** do monitor, como o Windows os guarda; a
//! volta grava o valor cru de antes (pode estar fora da faixa aceita, e o Windows o trata pelo
//! limite).

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::session::RECONNECT_GRACE;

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
    /// A largura em pixels físicos (0 se o Windows não disse).
    #[serde(default)]
    pub width: u32,
}

/// O pedido de quem controla: o degrau e a largura da tela dele, em pixels físicos. Só os
/// monitores pelo menos tão largos quanto ela são ajustados (os mais estreitos já cabem).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ask {
    pub pct: u32,
    /// 0: sem largura (todos os monitores).
    pub min_w: u32,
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
    /// O aplicado antes deste: se a troca para `applied_rel` falhou (no todo ou em parte), o
    /// monitor ficou nele, e a volta também vale a partir dele.
    #[serde(default)]
    pub prev_rel: Option<i32>,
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
        .rfind(|&p| p <= want)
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

/// O que trocar para chegar ao pedido e o arquivo do "antes" atualizado (`None` quando nada
/// fica diferente do antes e não havia arquivo).
pub fn plan_apply(
    mons: &[MonScale],
    before: Option<&Before>,
    sid: &str,
    ask: Ask,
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
        // folga de 5%: a página mede a própria tela com arredondamento
        let wide = u64::from(m.width) * 105 >= u64::from(ask.min_w) * 100;
        let want = if wide && ask.pct > pct_of(m, before_rel) {
            rel_for(m, ask.pct)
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
            Some(i) => {
                let b = &mut out.mons[i];
                if b.applied_rel != want {
                    b.prev_rel = Some(b.applied_rel);
                    b.applied_rel = want;
                }
            }
            None if want != before_rel => out.mons.push(BeforeMon {
                id: m.id.clone(),
                before_rel,
                applied_rel: want,
                prev_rel: None,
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
            let ours = m.cur_rel == b.applied_rel || Some(m.cur_rel) == b.prev_rel;
            (ours && m.cur_rel != b.before_rel).then(|| SetRel {
                id: b.id.clone(),
                rel: b.before_rel,
            })
        })
        .collect()
}

/// O que fazer com a escala agora.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Desired {
    /// Não mexer (uma sessão nova acabou de entrar e ainda não disse o que quer).
    Keep,
    /// Ajustar para este degrau.
    Target(Ask),
    /// Voltar ao antes.
    Nothing,
}

/// Quanto tempo, depois da senha certa, o que está aplicado espera o pedido da página nova.
pub const PENDING: Duration = Duration::from_secs(15);

/// O que a sessão quer da escala, a cada instante.
#[derive(Debug, Default)]
pub struct Want {
    /// O último degrau pedido (`None`: não ajustar).
    target: Option<Ask>,
    /// A sessão atual já disse o que quer.
    requested: bool,
    /// Desde quando uma sessão nova espera o pedido da página.
    pending_since: Option<Instant>,
    /// Desde quando a sessão está sem conexão (só depois de um pedido dela).
    idle_since: Option<Instant>,
}

impl Want {
    pub fn new() -> Want {
        Want::default()
    }

    /// Senha certa: uma sessão nova. O que está aplicado fica até ela pedir (ou até `PENDING`).
    pub fn login(&mut self, now: Instant) {
        self.requested = false;
        self.pending_since = Some(now);
        self.idle_since = None;
    }

    /// O pedido da página (`None`: não ajustar).
    pub fn request(&mut self, target: Option<Ask>, _now: Instant) {
        self.target = target;
        self.requested = true;
        self.pending_since = None;
    }

    /// A conexão de trabalho abriu.
    pub fn attached(&mut self) {
        self.idle_since = None;
    }

    /// A sessão ficou sem conexão. Antes de a sessão pedir, não conta: é a conexão antiga
    /// fechando depois de um login novo.
    pub fn detached(&mut self, now: Instant) {
        if self.requested {
            self.idle_since = Some(now);
        }
    }

    /// Encerrar sessão, ou o serviço parando.
    pub fn end(&mut self) {
        *self = Want::default();
    }

    pub fn desired(&self, now: Instant) -> Desired {
        if let (Some(t), false) = (self.pending_since, self.requested) {
            return if now.saturating_duration_since(t) < PENDING {
                Desired::Keep
            } else {
                Desired::Nothing
            };
        }
        let Some(target) = self.target else {
            return Desired::Nothing;
        };
        match self.idle_since {
            Some(t) if now.saturating_duration_since(t) >= RECONNECT_GRACE => Desired::Nothing,
            _ => Desired::Target(target),
        }
    }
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
            width: 2560,
        }
    }
    fn m2() -> MonScale {
        MonScale {
            id: "m2".into(),
            name: "\\\\.\\DISPLAY2".into(),
            min_rel: -2,
            cur_rel: -4,
            max_rel: 2,
            width: 1920,
        }
    }
    fn ask(pct: u32) -> Ask {
        Ask { pct, min_w: 0 }
    }
    fn set(id: &str, rel: i32) -> SetRel {
        SetRel { id: id.into(), rel }
    }
    fn bm(id: &str, before_rel: i32, applied_rel: i32) -> BeforeMon {
        BeforeMon {
            id: id.into(),
            before_rel,
            applied_rel,
            prev_rel: None,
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
        let (b, sets) = plan_apply(&[m1(), m2()], None, "S-1", ask(150));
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
        let (b0, _) = plan_apply(&[m1(), m2()], None, "S-1", ask(150));
        let agora = [
            MonScale { cur_rel: 2, ..m1() },
            MonScale { cur_rel: 0, ..m2() },
        ];
        let (b, sets) = plan_apply(&agora, b0.as_ref(), "S-1", ask(125));
        assert_eq!(sets, vec![set("m1", 1), set("m2", -1)]);
        let b = b.unwrap();
        let prev = |mut x: BeforeMon, p| {
            x.prev_rel = Some(p);
            x
        };
        assert_eq!(
            b.mons,
            vec![prev(bm("m1", 0, 1), 2), prev(bm("m2", -4, -1), 0)]
        );
    }

    #[test]
    fn nunca_abaixo_da_de_antes() {
        let alto = MonScale { cur_rel: 3, ..m1() }; // já 175%
        let (b, sets) = plan_apply(&[alto], None, "S-1", ask(150));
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

    const S: fn(u64) -> Duration = Duration::from_secs;

    #[test]
    fn sem_nada_e_nothing() {
        assert_eq!(Want::new().desired(Instant::now()), Desired::Nothing);
    }

    #[test]
    fn depois_do_login_espera_15_s_pelo_pedido() {
        let t0 = Instant::now();
        let mut w = Want::new();
        w.request(Some(ask(150)), t0);
        w.attached();
        w.login(t0 + S(10)); // o notebook entra de novo com a senha
        assert_eq!(w.desired(t0 + S(24)), Desired::Keep);
        w.request(Some(ask(150)), t0 + S(12));
        assert_eq!(w.desired(t0 + S(13)), Desired::Target(ask(150)));
        let mut v = Want::new();
        v.login(t0);
        assert_eq!(v.desired(t0 + S(14)), Desired::Keep);
        assert_eq!(v.desired(t0 + S(15)), Desired::Nothing);
    }

    #[test]
    fn queda_curta_nao_muda_e_300_s_sem_conexao_volta() {
        let t0 = Instant::now();
        let mut w = Want::new();
        w.login(t0);
        w.attached();
        w.request(Some(ask(150)), t0);
        w.detached(t0 + S(1));
        assert_eq!(w.desired(t0 + S(300)), Desired::Target(ask(150)));
        w.attached();
        w.detached(t0 + S(400));
        assert_eq!(w.desired(t0 + S(699)), Desired::Target(ask(150)));
        assert_eq!(w.desired(t0 + S(700)), Desired::Nothing);
    }

    #[test]
    fn celular_assume_e_volta() {
        let t0 = Instant::now();
        let mut w = Want::new();
        w.login(t0);
        w.attached();
        w.request(Some(ask(150)), t0);
        w.login(t0 + S(5));
        w.attached();
        w.request(None, t0 + S(6));
        assert_eq!(w.desired(t0 + S(6)), Desired::Nothing);
    }

    #[test]
    fn encerrar_volta_na_hora() {
        let t0 = Instant::now();
        let mut w = Want::new();
        w.login(t0);
        w.attached();
        w.request(Some(ask(150)), t0);
        w.end();
        assert_eq!(w.desired(t0), Desired::Nothing);
    }

    #[test]
    fn queda_da_conexao_antiga_depois_do_login_nao_conta() {
        let t0 = Instant::now();
        let mut w = Want::new();
        w.login(t0);
        w.attached();
        w.request(Some(ask(150)), t0);
        w.login(t0 + S(1));
        w.detached(t0 + S(2)); // a conexão antiga fecha atrasada
        w.attached();
        w.request(Some(ask(150)), t0 + S(3));
        assert_eq!(w.desired(t0 + S(400)), Desired::Target(ask(150)));
    }

    #[test]
    fn so_ajusta_monitor_tao_largo_quanto_a_tela_de_quem_controla() {
        let notebook = Ask {
            pct: 150,
            min_w: 2560,
        };
        let (b, sets) = plan_apply(&[m1(), m2()], None, "S-1", notebook);
        assert_eq!(sets, vec![set("m1", 2)]);
        // o arredondamento da página (1707 × 1,5 = 2560,5) não tira o monitor de 2560
        let quase = Ask {
            pct: 150,
            min_w: 2561,
        };
        assert_eq!(
            plan_apply(&[m1(), m2()], None, "S-1", quase).1,
            vec![set("m1", 2)]
        );
        assert_eq!(b.unwrap().mons, vec![bm("m1", 0, 2)]);
        // vindo de um ajuste dos dois (outro aparelho), o monitor estreito volta ao antes
        let (b0, _) = plan_apply(&[m1(), m2()], None, "S-1", ask(150));
        let agora = [
            MonScale { cur_rel: 2, ..m1() },
            MonScale { cur_rel: 0, ..m2() },
        ];
        let (_, sets) = plan_apply(&agora, b0.as_ref(), "S-1", notebook);
        assert_eq!(sets, vec![set("m2", -4)]);
    }
}
