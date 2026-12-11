//! O que o programa precisa ler do H.264 (formato Annex B, como o compressor entrega).

/// As unidades (NAL) de um trecho Annex B, sem os códigos de início.
pub fn units(data: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new(); // (posição do código, começo do conteúdo)
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            starts.push((i, i + 3));
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut out = Vec::new();
    for (k, &(_, begin)) in starts.iter().enumerate() {
        let last = k + 1 == starts.len();
        let mut end = if last { data.len() } else { starts[k + 1].0 };
        // o código de 4 bytes (00 00 00 01) deixa um zero no fim da unidade anterior
        while !last && end > begin && data[end - 1] == 0 {
            end -= 1;
        }
        if end > begin {
            out.push(&data[begin..end]);
        }
    }
    out
}

fn kind(unit: &[u8]) -> u8 {
    unit[0] & 0x1f
}

/// O trecho traz um quadro completo (IDR, tipo 5)?
pub fn is_keyframe(data: &[u8]) -> bool {
    units(data).iter().any(|u| kind(u) == 5)
}

/// O codec para o `VideoDecoder` do navegador (`avc1.PPCCLL`), tirado do SPS (tipo 7).
pub fn codec_string(data: &[u8]) -> Option<String> {
    units(data)
        .into_iter()
        .find(|u| kind(u) == 7 && u.len() >= 4)
        .map(|u| format!("avc1.{:02x}{:02x}{:02x}", u[1], u[2], u[3]))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPS_PPS_IDR: [u8; 21] = [
        0, 0, 0, 1, 0x67, 0x64, 0x00, 0x33, 0xaa, 0, 0, 0, 1, 0x68, 0xee, 0, 0, 1, 0x65, 0x88, 0x80,
    ];

    #[test]
    fn separa_as_unidades_com_codigos_de_3_e_4_bytes() {
        let u = units(&SPS_PPS_IDR);
        assert_eq!(u.len(), 3);
        assert_eq!(u[0], &[0x67, 0x64, 0x00, 0x33, 0xaa][..]);
        assert_eq!(u[1], &[0x68, 0xee][..]);
        assert_eq!(u[2], &[0x65, 0x88, 0x80][..]);
    }

    #[test]
    fn quadro_completo_e_texto_do_codec() {
        assert!(is_keyframe(&SPS_PPS_IDR));
        assert_eq!(codec_string(&SPS_PPS_IDR).as_deref(), Some("avc1.640033"));
        let delta = [0, 0, 0, 1, 0x41, 0x9a, 0x02];
        assert!(!is_keyframe(&delta));
        assert_eq!(codec_string(&delta), None);
        assert!(units(&[]).is_empty());
        assert!(units(&[0, 0, 1]).is_empty());
    }
}
