//! Contas puras usadas nas medições: percentis e leitura do H.264 em
//! formato Annex B. Sem nada do Windows, para poder ter teste.

/// Percentil pelo método do "posto mais próximo": o menor valor tal que
/// pelo menos `p`% das amostras são menores ou iguais a ele.
/// `ordenado` precisa estar em ordem crescente e não pode ser vazio.
pub fn percentil(ordenado: &[i64], p: f64) -> i64 {
    assert!(!ordenado.is_empty());
    let n = ordenado.len();
    let posto = ((p / 100.0) * n as f64).ceil() as usize;
    ordenado[posto.clamp(1, n) - 1]
}

/// Mediana: o valor do meio, ou a média dos dois do meio.
pub fn mediana(ordenado: &[i64]) -> f64 {
    assert!(!ordenado.is_empty());
    let n = ordenado.len();
    if n % 2 == 1 {
        ordenado[n / 2] as f64
    } else {
        (ordenado[n / 2 - 1] + ordenado[n / 2]) as f64 / 2.0
    }
}

/// Percorre as unidades (NAL) de um trecho H.264 Annex B. Devolve, para
/// cada uma, o tipo (5 bits) e o conteúdo sem o código de início.
pub fn nals(dados: &[u8]) -> Vec<(u8, &[u8])> {
    let mut inicios = Vec::new(); // (posição do código, posição do conteúdo)
    let mut i = 0;
    while i + 3 <= dados.len() {
        if dados[i] == 0 && dados[i + 1] == 0 && dados[i + 2] == 1 {
            inicios.push((i, i + 3));
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut saida = Vec::new();
    for (k, &(_, conteudo)) in inicios.iter().enumerate() {
        let mut fim = if k + 1 < inicios.len() { inicios[k + 1].0 } else { dados.len() };
        // O código de 4 bytes (00 00 00 01) deixa um zero sobrando no fim da unidade anterior.
        while fim > conteudo && dados[fim - 1] == 0 && k + 1 < inicios.len() {
            fim -= 1;
        }
        if fim > conteudo {
            saida.push((dados[conteudo] & 0x1f, &dados[conteudo..fim]));
        }
    }
    saida
}

/// Há um quadro completo (IDR, tipo 5) neste trecho?
pub fn tem_idr(dados: &[u8]) -> bool {
    nals(dados).iter().any(|(t, _)| *t == 5)
}

/// Texto do codec para o navegador ("avc1.PPCCLL"), tirado do SPS (tipo 7):
/// perfil, restrições e nível reais do vídeo.
pub fn codec_do_sps(dados: &[u8]) -> Option<String> {
    nals(dados)
        .iter()
        .find(|(t, n)| *t == 7 && n.len() >= 4)
        .map(|(_, n)| format!("avc1.{:02x}{:02x}{:02x}", n[1], n[2], n[3]))
}

/// Resumo dos tipos de unidade de um trecho, para o registro ("7,8,5").
pub fn tipos(dados: &[u8]) -> String {
    nals(dados).iter().map(|(t, _)| t.to_string()).collect::<Vec<_>>().join(",")
}

/// Tipo da fatia de uma unidade de imagem (tipos 1 e 5): 'P', 'B' ou 'I'.
/// Lê os dois primeiros campos do cabeçalho da fatia (Exp-Golomb).
pub fn tipo_de_fatia(nal: &[u8]) -> Option<char> {
    if nal.is_empty() || !matches!(nal[0] & 0x1f, 1 | 5) {
        return None;
    }
    // Tira os bytes de prevenção (00 00 03) do começo; o cabeçalho cabe em poucos bytes.
    let mut limpo = Vec::new();
    let mut zeros = 0;
    for &b in nal[1..].iter().take(24) {
        if zeros >= 2 && b == 3 {
            zeros = 0;
            continue;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        limpo.push(b);
    }
    let mut pos = 0usize;
    let mut ue = || -> Option<u32> {
        let bit = |p: usize| limpo.get(p / 8).map(|b| (b >> (7 - p % 8)) & 1);
        let mut z = 0;
        while bit(pos)? == 0 {
            z += 1;
            pos += 1;
            if z > 31 {
                return None;
            }
        }
        pos += 1;
        let mut v = 0u32;
        for _ in 0..z {
            v = (v << 1) | bit(pos)? as u32;
            pos += 1;
        }
        Some((1u32 << z) - 1 + v)
    };
    let _primeiro_bloco = ue()?;
    match ue()? % 5 {
        0 => Some('P'),
        1 => Some('B'),
        2 => Some('I'),
        _ => Some('?'),
    }
}

/// Conta as fatias P, B e I de um trecho de vídeo.
pub fn contar_fatias(dados: &[u8]) -> (usize, usize, usize) {
    let (mut p, mut b, mut i) = (0, 0, 0);
    for (_, n) in nals(dados) {
        match tipo_de_fatia(n) {
            Some('P') => p += 1,
            Some('B') => b += 1,
            Some('I') => i += 1,
            _ => {}
        }
    }
    (p, b, i)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentil_posto_mais_proximo() {
        let v: Vec<i64> = (1..=100).collect();
        assert_eq!(percentil(&v, 95.0), 95);
        assert_eq!(percentil(&v, 100.0), 100);
        assert_eq!(percentil(&v, 50.0), 50);
        // Com 20 amostras, 95% pede o 19º valor: só 1 amostra pode passar dele.
        let v: Vec<i64> = (1..=20).collect();
        assert_eq!(percentil(&v, 95.0), 19);
        assert_eq!(percentil(&[7], 95.0), 7);
        // Um valor fora da curva entre 10 amostras aparece no percentil 95.
        assert_eq!(percentil(&[1, 1, 1, 1, 1, 1, 1, 1, 1, 900], 95.0), 900);
    }

    #[test]
    fn mediana_par_e_impar() {
        assert_eq!(mediana(&[1, 2, 3]), 2.0);
        assert_eq!(mediana(&[1, 2, 3, 10]), 2.5);
        assert_eq!(mediana(&[5]), 5.0);
    }

    #[test]
    fn nals_com_codigos_de_3_e_4_bytes() {
        let dados = [0, 0, 0, 1, 0x67, 0x64, 0x00, 0x33, 0xaa, 0, 0, 0, 1, 0x68, 0xee, 0, 0, 1, 0x65, 0x88, 0x80];
        let n = nals(&dados);
        assert_eq!(n.len(), 3);
        assert_eq!(n[0].0, 7);
        assert_eq!(n[0].1, &[0x67, 0x64, 0x00, 0x33, 0xaa]);
        assert_eq!(n[1].0, 8);
        assert_eq!(n[1].1, &[0x68, 0xee]);
        assert_eq!(n[2].0, 5);
        assert_eq!(tipos(&dados), "7,8,5");
        assert!(tem_idr(&dados));
        assert_eq!(codec_do_sps(&dados).as_deref(), Some("avc1.640033"));
    }

    #[test]
    fn quadro_parcial_nao_e_idr_nem_tem_sps() {
        let dados = [0, 0, 0, 1, 0x41, 0x9a, 0x00];
        assert!(!tem_idr(&dados));
        assert_eq!(codec_do_sps(&dados), None);
        assert_eq!(tipos(&dados), "1");
        assert!(nals(&[]).is_empty());
        assert!(nals(&[1, 2, 3]).is_empty());
    }
    #[test]
    fn tipo_de_fatia_pelo_cabecalho() {
        // primeiro bloco = 0 (bit "1"), tipo = 7 (I) -> "0001000": 1 0001000 -> 0x88
        assert_eq!(tipo_de_fatia(&[0x65, 0x88, 0x80]), Some('I'));
        // primeiro bloco = 0, tipo = 5 (P) -> "00110": 1 00110 00 -> 0x98
        assert_eq!(tipo_de_fatia(&[0x41, 0x98]), Some('P'));
        // primeiro bloco = 0, tipo = 1 (B) -> "010": 1 010 0000 -> 0xa0
        assert_eq!(tipo_de_fatia(&[0x01, 0xa0]), Some('B'));
        // primeiro bloco = 0, tipo = 0 (P) -> "1": 11 000000 -> 0xc0
        assert_eq!(tipo_de_fatia(&[0x41, 0xc0]), Some('P'));
        assert_eq!(tipo_de_fatia(&[0x67, 0x64]), None);
        assert_eq!(tipo_de_fatia(&[0x41]), None);
        let fluxo = [0, 0, 0, 1, 0x65, 0x88, 0x80, 0, 0, 1, 0x41, 0x98, 0, 0, 1, 0x01, 0xa0];
        assert_eq!(contar_fatias(&fluxo), (1, 1, 1));
    }
}
