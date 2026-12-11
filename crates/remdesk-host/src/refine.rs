//! A imagem exata (refinamento): PNG sem perda dos pontos capturados.

/// Pontos em RGBA, linha a linha de cima para baixo.
#[derive(Clone, Debug, PartialEq)]
pub struct Rgba {
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

/// PNG RGB de 8 bits, sem perda, com a compressão rápida (o G1 mediu até 35 ms em 2560x1440).
pub fn refine_png(img: &Rgba) -> Result<Vec<u8>, String> {
    if img.data.len() != img.w as usize * img.h as usize * 4 {
        return Err("tamanho da imagem não bate com a largura e a altura".into());
    }
    let rgb: Vec<u8> = img
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    let mut out = Vec::with_capacity(1 << 20);
    let mut enc = png::Encoder::new(&mut out, img.w, img.h);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    let mut w = enc.write_header().map_err(|e| e.to_string())?;
    w.write_image_data(&rgb).map_err(|e| e.to_string())?;
    w.finish().map_err(|e| e.to_string())?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn o_png_volta_com_os_mesmos_pontos() {
        let (w, h) = (5u32, 3u32);
        let mut rgba = Vec::new();
        for i in 0..(w * h) {
            rgba.extend_from_slice(&[(i * 7) as u8, (i * 13) as u8, (255 - i) as u8, 255]);
        }
        let img = Rgba {
            w,
            h,
            data: rgba.clone(),
        };
        let png = refine_png(&img).unwrap();
        let dec = png::Decoder::new(std::io::Cursor::new(png));
        let mut reader = dec.read_info().unwrap();
        let mut buf = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut buf).unwrap();
        assert_eq!((info.width, info.height), (w, h));
        assert_eq!(info.color_type, png::ColorType::Rgb);
        let rgb: Vec<u8> = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect();
        assert_eq!(&buf[..info.buffer_size()], &rgb[..]);
    }

    #[test]
    fn tamanho_errado_e_erro() {
        assert!(refine_png(&Rgba {
            w: 2,
            h: 2,
            data: vec![0; 15]
        })
        .is_err());
    }
}
