//! Ritmo do vídeo: nada de fila, ajuste da qualidade e tela parada.
//!
//! Nunca se acumula fila: a captura guarda só a imagem mais nova ([`LatestSlot`]) e nada
//! novo é comprimido enquanto o quadro anterior não saiu pela rede ([`SendGate`]). O tempo
//! que cada quadro levou para escoar ajusta a taxa ([`RateController`]). Com a tela parada
//! vai uma imagem exata, uma vez, e depois só o sinal de vida ([`IdleTracker`]).

use std::time::{Duration, Instant};

/// Guarda só o item mais recente. Quem captura põe; quem comprime tira.
pub struct LatestSlot<T> {
    item: Option<T>,
    skipped: u64,
}

impl<T> Default for LatestSlot<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> LatestSlot<T> {
    pub fn new() -> Self {
        Self {
            item: None,
            skipped: 0,
        }
    }

    pub fn put(&mut self, v: T) {
        if self.item.replace(v).is_some() {
            self.skipped += 1;
        }
    }

    pub fn take(&mut self) -> Option<T> {
        self.item.take()
    }

    /// Quantos itens foram trocados por um mais novo antes de alguém tirá-los.
    pub fn skipped(&self) -> u64 {
        self.skipped
    }
}

/// No máximo um quadro comprimido esperando a rede. Enquanto ele não escoa, nada novo é comprimido.
#[derive(Default)]
pub struct SendGate {
    in_flight_since: Option<Instant>,
}

impl SendGate {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn can_encode(&self) -> bool {
        self.in_flight_since.is_none()
    }

    /// O quadro foi entregue à conexão.
    pub fn on_handed(&mut self, now: Instant) {
        self.in_flight_since = Some(now);
    }

    /// O quadro saiu; devolve quanto tempo ele levou para escoar.
    pub fn on_drained(&mut self, now: Instant) -> Duration {
        self.in_flight_since
            .take()
            .map(|t| now.saturating_duration_since(t))
            .unwrap_or_default()
    }
}

pub const MIN_KBPS: u32 = 1_000;
pub const START_KBPS: u32 = 8_000;
pub const MAX_KBPS: u32 = 30_000;
/// Quadros bons seguidos para subir a taxa.
const GOOD_TO_RAISE: u32 = 30;

pub struct RateController {
    kbps: u32,
    good_streak: u32,
}

impl Default for RateController {
    fn default() -> Self {
        Self::new()
    }
}

impl RateController {
    pub fn new() -> Self {
        Self {
            kbps: START_KBPS,
            good_streak: 0,
        }
    }

    pub fn kbps(&self) -> u32 {
        self.kbps
    }

    /// Mais que um intervalo de quadro para escoar: taxa × 0,7. Até meio intervalo: conta um
    /// bom; 30 bons seguidos: taxa × 1,1. No meio: zera a sequência. Devolve a taxa nova.
    pub fn on_drained(&mut self, drain: Duration, frame_interval: Duration) -> u32 {
        if drain > frame_interval {
            self.kbps = (self.kbps * 7 / 10).max(MIN_KBPS);
            self.good_streak = 0;
        } else if drain <= frame_interval / 2 {
            self.good_streak += 1;
            if self.good_streak >= GOOD_TO_RAISE {
                self.kbps = (self.kbps * 11 / 10).min(MAX_KBPS);
                self.good_streak = 0;
            }
        } else {
            self.good_streak = 0;
        }
        self.kbps
    }
}

pub const IDLE_AFTER: Duration = Duration::from_millis(300);
pub const HEARTBEAT_EVERY: Duration = Duration::from_secs(1);

#[derive(Debug, PartialEq)]
pub enum IdleStep {
    Nothing,
    SendRefine,
    Heartbeat,
}

pub struct IdleTracker {
    last_frame: Instant,
    refined: bool,
    /// Último envio de qualquer coisa: quadro, refinamento ou sinal de vida.
    last_signal: Instant,
}

impl IdleTracker {
    pub fn new(now: Instant) -> Self {
        Self {
            last_frame: now,
            refined: false,
            last_signal: now,
        }
    }

    /// Saiu um quadro novo (a tela mudou).
    pub fn on_frame(&mut self, now: Instant) {
        self.last_frame = now;
        self.refined = false;
        self.last_signal = now;
    }

    pub fn tick(&mut self, now: Instant) -> IdleStep {
        if !self.refined && now.saturating_duration_since(self.last_frame) >= IDLE_AFTER {
            self.refined = true;
            self.last_signal = now;
            return IdleStep::SendRefine;
        }
        if now.saturating_duration_since(self.last_signal) >= HEARTBEAT_EVERY {
            self.last_signal = now;
            return IdleStep::Heartbeat;
        }
        IdleStep::Nothing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn so_o_mais_recente_fica_e_os_pulados_sao_contados() {
        let mut s = LatestSlot::new();
        s.put(1);
        s.put(2);
        s.put(3);
        assert_eq!((s.take(), s.take(), s.skipped()), (Some(3), None, 2));
    }

    #[test]
    fn nao_comprime_enquanto_o_quadro_anterior_nao_escoou() {
        let t = Instant::now();
        let mut g = SendGate::new();
        assert!(g.can_encode());
        g.on_handed(t);
        assert!(!g.can_encode());
        assert_eq!(g.on_drained(t + MS(40)), MS(40));
        assert!(g.can_encode());
    }

    #[test]
    fn rede_lenta_baixa_a_taxa_ate_o_piso() {
        let mut r = RateController::new();
        assert_eq!(r.kbps(), 8_000);
        assert_eq!(r.on_drained(MS(40), MS(16)), 5_600);
        for _ in 0..20 {
            r.on_drained(MS(40), MS(16));
        }
        assert_eq!(r.kbps(), MIN_KBPS);
    }

    #[test]
    fn trinta_quadros_bons_seguidos_sobem_a_taxa_ate_o_teto() {
        let mut r = RateController::new();
        for _ in 0..29 {
            assert_eq!(r.on_drained(MS(5), MS(16)), 8_000);
        }
        assert_eq!(r.on_drained(MS(5), MS(16)), 8_800);
        for _ in 0..30 * 20 {
            r.on_drained(MS(5), MS(16));
        }
        assert_eq!(r.kbps(), MAX_KBPS);
    }

    #[test]
    fn quadro_mediano_nem_sobe_nem_desce_mas_zera_a_sequencia() {
        let mut r = RateController::new();
        for _ in 0..29 {
            r.on_drained(MS(5), MS(16));
        }
        assert_eq!(r.on_drained(MS(12), MS(16)), 8_000);
        assert_eq!(r.on_drained(MS(5), MS(16)), 8_000);
    }

    #[test]
    fn tela_parada_manda_um_refinamento_e_depois_so_sinal_de_vida() {
        let t = Instant::now();
        let mut i = IdleTracker::new(t);
        i.on_frame(t);
        assert_eq!(i.tick(t + MS(299)), IdleStep::Nothing);
        assert_eq!(i.tick(t + MS(300)), IdleStep::SendRefine);
        assert_eq!(i.tick(t + MS(600)), IdleStep::Nothing);
        assert_eq!(i.tick(t + MS(1_300)), IdleStep::Heartbeat);
        assert_eq!(i.tick(t + MS(1_400)), IdleStep::Nothing);
        assert_eq!(i.tick(t + MS(2_300)), IdleStep::Heartbeat);
        i.on_frame(t + MS(2_400)); // a tela voltou a mudar
        assert_eq!(i.tick(t + MS(2_700)), IdleStep::SendRefine);
    }
}
