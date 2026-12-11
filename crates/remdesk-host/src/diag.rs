//! `remdesk diag-video`: confere a captura e o compressor deste desktop só na memória.
//! Não usa a rede nem grava imagem; mostra números.

use std::time::{Duration, Instant};

use crate::capture::{Captured, DxgiSource, PointerUpdate, ScreenSource};
use crate::encode::{self, MfEncoder, VideoEncoder};
use crate::log;
use crate::pointer::ShapeKind;
use crate::refine::{refine_png, Rgba};

#[derive(Default)]
struct Pointer {
    tips: u32,
    hidden: u32,
    min: (i32, i32),
    max: (i32, i32),
    shapes: Vec<(ShapeKind, u32, u32)>,
}

impl Pointer {
    fn add(&mut self, p: &PointerUpdate) {
        if let Some(t) = p.tip {
            if self.tips == 0 {
                (self.min, self.max) = ((t.x, t.y), (t.x, t.y));
            }
            self.tips += 1;
            self.hidden += u32::from(!t.visible);
            self.min = (self.min.0.min(t.x), self.min.1.min(t.y));
            self.max = (self.max.0.max(t.x), self.max.1.max(t.y));
        }
        if let Some(s) = &p.shape {
            self.shapes.push((s.kind, s.image.w, s.image.h));
        }
    }
}

fn png_matches(img: &Rgba) -> Result<bool, String> {
    let png = refine_png(img)?;
    let mut r = png::Decoder::new(std::io::Cursor::new(png))
        .read_info()
        .map_err(|e| e.to_string())?;
    let mut buf = vec![0; r.output_buffer_size().unwrap_or(0)];
    let info = r.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let rgb = img
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]]);
    Ok(buf[..info.buffer_size()].iter().copied().eq(rgb))
}

pub fn run(monitor: Option<u32>, seconds: u64) -> Result<(), String> {
    encode::startup().map_err(|e| e.to_string())?;
    let mut src = DxgiSource::new().map_err(|e| e.to_string())?;
    for line in src.describe() {
        log(&line);
    }
    let id = src
        .layout()
        .pick(monitor)
        .map(|m| m.id)
        .ok_or("nenhum monitor")?;
    src.select(id).map_err(|e| e.to_string())?;
    let gpu = src.gpu().ok_or("sem captura")?;
    let mut enc = MfEncoder::new(&gpu, 60, 8_000).map_err(|e| e.to_string())?;
    log(&format!(
        "capturando o monitor {id} ({}x{}); compressor: {}; taxa lida: {:?} kbit/s",
        gpu.w,
        gpu.h,
        enc.name,
        enc.kbps_now()
    ));

    let (start, total, half) = (
        Instant::now(),
        Duration::from_secs(seconds),
        Duration::from_secs(seconds / 2),
    );
    let (mut frames, mut deltas, mut delta_bytes, mut lost, mut errors) =
        (0u32, 0u32, 0usize, 0u32, 0u32);
    let mut keys: [Vec<usize>; 2] = [Vec::new(), Vec::new()];
    let mut encode_ms: Vec<f64> = Vec::new();
    let mut pointer = Pointer::default();
    let (mut refines, mut refines_ok, mut refine_ms) = (0u32, 0u32, Vec::<f64>::new());
    let mut last_change = Instant::now();
    let mut refined_seq = 0u64;
    let mut next_key = Instant::now();
    let mut switched = false;
    // qualquer monitor que mude de tamanho ou de lugar aparece aqui, capturado ou não
    let mut seen = src.layout();
    let mut next_look = Instant::now() + Duration::from_secs(2);
    while start.elapsed() < total {
        if Instant::now() >= next_look {
            next_look = Instant::now() + Duration::from_secs(2);
            if let Ok(fresh) = DxgiSource::new() {
                let now = fresh.layout();
                if now != seen {
                    for line in fresh.describe() {
                        log(&format!("monitores mudaram: {line}"));
                    }
                    seen = now;
                }
            }
        }
        let phase = usize::from(start.elapsed() >= half);
        if phase == 1 && !switched {
            switched = true;
            enc.set_kbps(2_000);
            log(&format!(
                "metade do tempo: taxa pedida 2000 kbit/s; lida: {:?} kbit/s",
                enc.kbps_now()
            ));
        }
        match src
            .next(Duration::from_millis(16))
            .map_err(|e| e.to_string())?
        {
            Captured::Frame(f, p) => {
                frames += 1;
                pointer.add(&p);
                last_change = Instant::now();
                let t0 = Instant::now();
                match enc.encode(&f) {
                    Ok(e) if !e.key => {
                        deltas += 1;
                        delta_bytes += e.data.len();
                        encode_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
                    }
                    Ok(_) => {}
                    Err(_) => errors += 1,
                }
            }
            Captured::PointerOnly(p) => pointer.add(&p),
            Captured::Nothing => {}
            Captured::Lost => {
                lost += 1;
                log("a captura caiu e foi refeita (troca de modo ou de ambiente)");
                if let Some(g) = src.gpu() {
                    log(&format!("captura refeita: agora {}x{}", g.w, g.h));
                    enc = MfEncoder::new(&g, 60, if switched { 2_000 } else { 8_000 })
                        .map_err(|e| e.to_string())?;
                }
            }
        }
        // um quadro completo por segundo, da última imagem: o tamanho mostra se a taxa mudou
        if Instant::now() >= next_key {
            next_key = Instant::now() + Duration::from_secs(1);
            if let Some(f) = src.last() {
                enc.force_keyframe();
                match enc.encode(&f) {
                    Ok(e) if e.key => keys[phase].push(e.data.len()),
                    Ok(_) => log("pedido de quadro completo não atendido"),
                    Err(_) => errors += 1,
                }
            }
        }
        // a tela parou: a imagem exata volta idêntica do PNG?
        let seq = src.last().map(|f| f.seq).unwrap_or(0);
        if seq != refined_seq && last_change.elapsed() >= Duration::from_millis(300) {
            refined_seq = seq;
            let t0 = Instant::now();
            let img = src.read_rgba().map_err(|e| e.to_string())?;
            let same = png_matches(&img)?;
            refine_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
            refines += 1;
            refines_ok += u32::from(same);
        }
    }
    // a tela não parou nenhuma vez: confere a imagem exata assim mesmo, uma vez
    if refines == 0 && src.last().is_some() {
        let t0 = Instant::now();
        let img = src.read_rgba().map_err(|e| e.to_string())?;
        let same = png_matches(&img)?;
        log(&format!(
            "a tela não parou; imagem exata forçada no fim: idêntica depois do PNG: {}; {:.0} ms",
            if same { "sim" } else { "NÃO" },
            t0.elapsed().as_secs_f64() * 1000.0
        ));
    }
    let avg = |v: &[usize]| {
        if v.is_empty() {
            0
        } else {
            v.iter().sum::<usize>() / v.len()
        }
    };
    let median = |v: &mut Vec<f64>| {
        v.sort_by(|a, b| a.total_cmp(b));
        v.get(v.len() / 2).copied().unwrap_or(0.0)
    };
    log(&format!("codec para o navegador: {:?}", enc.config()));
    log(&format!("imagens novas: {frames}; quadros parciais: {deltas} ({} KB no total); mediana da compressão: {:.1} ms; falhas: {errors}; quedas da captura: {lost}", delta_bytes / 1024, median(&mut encode_ms)));
    log(&format!(
        "quadros completos: {} a 8000 kbit/s (média {} KB) e {} a 2000 kbit/s (média {} KB)",
        keys[0].len(),
        avg(&keys[0]) / 1024,
        keys[1].len(),
        avg(&keys[1]) / 1024
    ));
    log(&format!(
        "imagens exatas: {refines}, idênticas depois do PNG: {refines_ok}; mediana: {:.0} ms",
        median(&mut refine_ms)
    ));
    log(&format!(
        "ponteiro: {} posições ({} escondido), ponta de ({}, {}) a ({}, {}); desenhos: {:?}",
        pointer.tips,
        pointer.hidden,
        pointer.min.0,
        pointer.min.1,
        pointer.max.0,
        pointer.max.1,
        pointer.shapes
    ));
    Ok(())
}
