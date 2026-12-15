//! Estatísticas ao vivo (janela "Estatísticas" da página): o motivo de cada quadro completo
//! e um contador de média e pior valor por segundo.

use serde::Serialize;

/// Por que saiu o último quadro completo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyReason {
    /// Compressor novo numa conexão.
    Conexao,
    /// Troca de monitor.
    Monitor,
    /// A captura voltou (tela segura, bloqueio, resolução).
    Captura,
    /// A página pediu (erro ao descomprimir).
    Pagina,
    /// O primeiro quadro do compressor não era completo.
    Incompleto,
    /// O compressor deu erro e foi refeito.
    Compressor,
    /// Saiu sem ninguém pedir (o intervalo da placa).
    Intervalo,
}

/// Média e pior valor de amostras em microssegundos.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spread {
    pub n: u32,
    pub sum_us: u64,
    pub max_us: u64,
}

impl Spread {
    pub fn add(&mut self, us: u64) {
        self.n = self.n.saturating_add(1);
        self.sum_us = self.sum_us.saturating_add(us);
        self.max_us = self.max_us.max(us);
    }
    pub fn avg_ms(&self) -> f64 {
        if self.n == 0 {
            0.0
        } else {
            self.sum_us as f64 / self.n as f64 / 1000.0
        }
    }
    pub fn max_ms(&self) -> f64 {
        self.max_us as f64 / 1000.0
    }
    /// Devolve o que juntou e começa do zero.
    pub fn take(&mut self) -> Spread {
        std::mem::take(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spread_media_pior_e_zera() {
        let mut s = Spread::default();
        assert_eq!(s.avg_ms(), 0.0);
        s.add(1000);
        s.add(3000);
        assert_eq!(s.avg_ms(), 2.0);
        assert_eq!(s.max_ms(), 3.0);
        let t = s.take();
        assert_eq!((t.n, t.avg_ms(), t.max_ms()), (2, 2.0, 3.0));
        assert_eq!(s.n, 0);
        assert_eq!(s.avg_ms(), 0.0);
        assert_eq!(s.max_ms(), 0.0);
    }
}
