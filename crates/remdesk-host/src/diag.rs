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

/// `remdesk diag-input --cantos | --texto | --altgr | --soltar`: confere o mouse e o
/// teclado neste desktop, sem rede.
pub mod input {
    use std::time::Duration;

    use remdesk_host_core::keys::{classify, KeyEvent, KeyMode};
    use remdesk_host_core::pressed::Pressed;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_MENU};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetForegroundWindow, GetWindowTextW, SetCursorPos,
    };

    use crate::capture::{DxgiSource, ScreenSource};
    use crate::inject::{events, mouse_to, send, wheel};
    use crate::log;
    use crate::power::{wake_display, Awake};

    fn cursor() -> (i32, i32) {
        let mut p = POINT::default();
        // SAFETY: escreve só no `p`.
        let _ = unsafe { GetCursorPos(&mut p) };
        (p.x, p.y)
    }

    fn focused() -> String {
        let mut buf = [0u16; 256];
        // SAFETY: o Windows escreve no máximo `buf.len()` letras.
        let n = unsafe { GetWindowTextW(GetForegroundWindow(), &mut buf) };
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }

    fn held(vk: u16) -> bool {
        // SAFETY: só lê o estado da tecla.
        (unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000) != 0
    }

    fn key(code: &str, k: &str, down: bool, ctrl: bool, alt: bool, altgr: bool) -> KeyEvent {
        KeyEvent {
            code: code.into(),
            key: k.into(),
            down,
            ctrl,
            alt,
            meta: false,
            altgr,
        }
    }

    /// O caminho da página: classifica, guarda o que ficou apertado e manda ao Windows.
    fn page(p: &mut Pressed, ev: KeyEvent, total: &mut (u32, u32)) {
        let (ok, sent) = send(&events(&p.key(classify(&ev, KeyMode::Mixed))));
        total.0 += ok;
        total.1 += sent;
        std::thread::sleep(Duration::from_millis(30));
    }

    /// Manda pelo mesmo caminho do programa (a thread presa ao ambiente à vista) e espera os
    /// eventos saírem; devolve quantos o Windows aceitou e quantos foram mandados.
    fn via_desktop(t: &crate::desktop::DesktopThread, evs: Vec<crate::inject::Ev>) -> (u32, u32) {
        let (tx, rx) = std::sync::mpsc::channel();
        t.run(move || {
            let _ = tx.send(send(&evs));
        });
        rx.recv_timeout(Duration::from_secs(3)).unwrap_or((0, 0))
    }

    fn countdown() {
        for i in (1..=10).rev() {
            log(&format!("{i}…"));
            std::thread::sleep(Duration::from_secs(1));
        }
        log(&format!("janela em foco: \"{}\"", focused()));
    }

    pub fn run(mode: &str) -> Result<(), String> {
        match mode {
            "cantos" => corners(),
            "texto" => {
                countdown();
                let mut p = Pressed::new();
                let mut t = (0, 0);
                for c in "ação, é, ã, ç, à — teste 123 ".chars() {
                    let s = c.to_string();
                    page(&mut p, key("KeyA", &s, true, false, false, false), &mut t);
                    page(&mut p, key("KeyA", &s, false, false, false, false), &mut t);
                }
                // "Teste" com o Shift apertado pela posição, como a página manda
                page(
                    &mut p,
                    key("ShiftLeft", "Shift", true, false, false, false),
                    &mut t,
                );
                page(&mut p, key("KeyT", "T", true, false, false, false), &mut t);
                page(&mut p, key("KeyT", "T", false, false, false, false), &mut t);
                page(
                    &mut p,
                    key("ShiftLeft", "Shift", false, false, false, false),
                    &mut t,
                );
                for c in "este".chars() {
                    page(
                        &mut p,
                        key("KeyA", &c.to_string(), true, false, false, false),
                        &mut t,
                    );
                }
                log(&format!("o Windows aceitou {} de {} eventos; esperado: \"ação, é, ã, ç, à — teste 123 Teste\"", t.0, t.1));
                Ok(())
            }
            "altgr" => {
                countdown();
                let mut p = Pressed::new();
                let mut t = (0, 0);
                // o que o Chrome manda para AltGr+e no layout Estados Unidos (Internacional)
                page(
                    &mut p,
                    key("ControlLeft", "Control", true, true, false, false),
                    &mut t,
                );
                page(
                    &mut p,
                    key("AltRight", "AltGraph", true, true, true, true),
                    &mut t,
                );
                page(&mut p, key("KeyE", "é", true, true, true, true), &mut t);
                page(&mut p, key("KeyE", "é", false, true, true, true), &mut t);
                page(
                    &mut p,
                    key("AltRight", "AltGraph", false, true, false, true),
                    &mut t,
                );
                page(
                    &mut p,
                    key("ControlLeft", "Control", false, false, false, false),
                    &mut t,
                );
                std::thread::sleep(Duration::from_millis(200));
                log(&format!(
                    "o Windows aceitou {} de {}; Ctrl apertado: {}; Alt apertado: {}; esperado: um \"é\", sem a barra de menus",
                    t.0,
                    t.1,
                    held(VK_CONTROL.0),
                    held(VK_MENU.0)
                ));
                Ok(())
            }
            "soltar" => {
                let th = crate::desktop::DesktopThread::new();
                let mut p = Pressed::new();
                let ev = key("ControlLeft", "Control", true, true, false, false);
                via_desktop(&th, events(&p.key(classify(&ev, KeyMode::Mixed))));
                std::thread::sleep(Duration::from_millis(30));
                let during = held(VK_CONTROL.0);
                // a conexão cai: solta tudo
                let (ok, sent) = via_desktop(&th, events(&p.release_all()));
                std::thread::sleep(Duration::from_millis(100));
                let after = held(VK_CONTROL.0);
                log(&format!(
                    "Ctrl apertado pela página: {during}; depois de soltar tudo ({ok} de {sent} aceitos): {after}; esperado: true e false"
                ));
                Ok(())
            }
            "numlock" => {
                // M10: confere os códigos de Pause e NumLock da tabela. Com a tecla apertada,
                // o Windows diz qual tecla ele acha que é; o estado do NumLock volta como estava.
                use windows::Win32::UI::Input::KeyboardAndMouse::{
                    GetKeyState, VK_NUMLOCK, VK_PAUSE,
                };
                // SAFETY: só lê o estado da tecla.
                let on = || unsafe { GetKeyState(VK_NUMLOCK.0 as i32) } & 1 != 0;
                let th = crate::desktop::DesktopThread::new();
                let start = on();
                let mut seen = Vec::new();
                for (code, k) in [("NumLock", "NumLock"), ("Pause", "Pause")] {
                    let mut p = Pressed::new();
                    let d = key(code, k, true, false, false, false);
                    let u = key(code, k, false, false, false, false);
                    via_desktop(&th, events(&p.key(classify(&d, KeyMode::PositionOnly))));
                    std::thread::sleep(Duration::from_millis(50));
                    let (n, pz) = (held(VK_NUMLOCK.0), held(VK_PAUSE.0));
                    via_desktop(&th, events(&p.key(classify(&u, KeyMode::PositionOnly))));
                    std::thread::sleep(Duration::from_millis(100));
                    seen.push(format!("{code}: o Windows viu NumLock={n}, Pause={pz}"));
                }
                // volta o NumLock como estava antes
                if on() != start {
                    let mut p = Pressed::new();
                    let d = key("NumLock", "NumLock", true, false, false, false);
                    let u = key("NumLock", "NumLock", false, false, false, false);
                    let mut evs = events(&p.key(classify(&d, KeyMode::PositionOnly)));
                    evs.extend(events(&p.key(classify(&u, KeyMode::PositionOnly))));
                    via_desktop(&th, evs);
                    std::thread::sleep(Duration::from_millis(100));
                }
                log(&format!(
                    "{}; esperado: NumLock só no NumLock e Pause só na Pause. NumLock no fim igual ao começo: {}",
                    seen.join("; "),
                    on() == start
                ));
                Ok(())
            }
            "roda" => {
                countdown();
                // três dentes para baixo, espera, três para cima
                let down = send(&wheel(0, 3 * 120));
                std::thread::sleep(Duration::from_secs(2));
                let up = send(&wheel(0, -3 * 120));
                log(&format!(
                    "roda: {down:?} e {up:?} aceitos; esperado: a janela desce três dentes e volta"
                ));
                Ok(())
            }
            "acordar" => {
                let a = Awake::new()?;
                let (ok, sent) = wake_display();
                log(&format!("pedido de ficar acordado feito; ponteiro 1 ponto e volta: {ok} de {sent} aceitos"));
                std::thread::sleep(Duration::from_secs(20));
                drop(a);
                log("pedido devolvido");
                Ok(())
            }
            _ => Err(format!("modo desconhecido: {mode}")),
        }
    }

    fn corners() -> Result<(), String> {
        let layout = DxgiSource::new().map_err(|e| e.to_string())?.layout();
        let th = crate::desktop::DesktopThread::new();
        let start = cursor();
        let mut wrong = 0;
        for m in &layout.monitors {
            for (nx, ny) in [
                (0u16, 0u16),
                (65535, 0),
                (0, 65535),
                (65535, 65535),
                (32768, 32768),
            ] {
                let Some(ev) = mouse_to(&layout, m.id, nx, ny) else {
                    continue;
                };
                via_desktop(&th, vec![ev]);
                std::thread::sleep(Duration::from_millis(60));
                let got = cursor();
                let want = layout.to_pixel(m.id, nx, ny).ok_or("monitor sumiu")?;
                let ok = got == want;
                wrong += u32::from(!ok);
                log(&format!(
                    "monitor {}: pedido ({nx}, {ny}) → esperado {want:?}, ponteiro em {got:?}{}",
                    m.id,
                    if ok { "" } else { "  ← DIFERENTE" }
                ));
            }
        }
        // SAFETY: só devolve o ponteiro ao lugar.
        let _ = unsafe { SetCursorPos(start.0, start.1) };
        log(&format!(
            "{wrong} posições diferentes; ponteiro devolvido a {start:?}"
        ));
        Ok(())
    }
}

/// `remdesk diag-clip`: confere a área de transferência do Windows sem mostrar o que o dono
/// tinha copiado: guarda, grava textos de teste, lê de volta e devolve o original.
pub fn clip(mode: &str) -> Result<(), String> {
    let modes: Vec<&str> = mode.split(',').filter(|m| !m.is_empty()).collect();
    if modes.contains(&"ler") {
        // só lê: quantos arquivos ou se há texto, sem nomes nem conteúdo
        let f = crate::clipboard::read_files();
        let t = crate::clipboard::read_text();
        log(&format!(
            "arquivos: {}; texto: {}; sequência: {}",
            f.map_or("nenhum".into(), |v| v.len().to_string()),
            if t.is_some() { "sim" } else { "não" },
            crate::clipboard::sequence()
        ));
        return Ok(());
    }
    if modes.contains(&"arquivos") {
        let keep = if modes.contains(&"imagem") {
            Keep::Image
        } else if modes.contains(&"deixar") {
            Keep::Both
        } else {
            Keep::Nothing
        };
        return clip_files(keep);
    }
    use crate::clipboard::{read_text, sequence, write_text};
    let original = read_text();
    log(&format!(
        "antes: {}",
        original.as_ref().map_or("sem texto".into(), |t| format!(
            "texto de {} bytes",
            t.len()
        ))
    ));
    let s0 = sequence();
    let curto = "RemDesk ação 😀\r\nlinha 2";
    write_text(curto)?;
    let s1 = sequence();
    log(&format!(
        "curto: igual: {}; a sequência mudou: {}",
        read_text().as_deref() == Some(curto),
        s1 != s0
    ));
    let grande = "ação 😀 123\r\n".repeat(900 * 1024 / 17);
    write_text(&grande)?;
    log(&format!(
        "grande ({} bytes): igual: {}",
        grande.len(),
        read_text().as_deref() == Some(grande.as_str())
    ));
    match &original {
        Some(t) => write_text(t)?,
        None => crate::clipboard::clear()?,
    }
    log(&format!(
        "devolvido como estava: {}",
        read_text() == original
    ));
    Ok(())
}

#[derive(PartialEq)]
enum Keep {
    Nothing,
    Both,
    Image,
}

/// `remdesk diag-clip --arquivos [--deixar | --imagem]`: grava na área de transferência dois
/// arquivos de teste (um texto e uma imagem PNG gerada) e confere a lista lida de volta. Sem
/// opção, devolve o que estava lá (texto ou arquivos); `--deixar` deixa os dois copiados e
/// `--imagem` só a imagem (lista e imagem), para o dono colar.
fn clip_files(keep: Keep) -> Result<(), String> {
    use crate::clipboard::{read_files, read_text, write_files, write_text};
    // uma pasta por rodada: o Explorer pode estar segurando a imagem da rodada anterior
    let run = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let dir = std::env::temp_dir()
        .join("remdesk-diag-arquivos")
        .join(run.to_string());
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let txt = dir.join("teste RemDesk ação.txt");
    std::fs::write(&txt, "RemDesk: arquivo de teste\r\n").map_err(|e| e.to_string())?;
    let png = dir.join("teste RemDesk.png");
    let mut img = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut img, 64, 64);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().map_err(|e| e.to_string())?;
        let px: Vec<u8> = (0..64 * 64)
            .flat_map(|i| [(i % 64 * 4) as u8, (i / 64 * 4) as u8, 160])
            .collect();
        w.write_image_data(&px).map_err(|e| e.to_string())?;
    }
    std::fs::write(&png, &img).map_err(|e| e.to_string())?;
    let (old_files, old_text) = (read_files(), read_text());
    log(&format!(
        "antes: {}",
        match (&old_files, &old_text) {
            (Some(f), _) => format!("{} arquivo(s)", f.len()),
            (None, Some(t)) => format!("texto de {} bytes", t.len()),
            _ => "vazio".into(),
        }
    ));
    let both = vec![txt.clone(), png.clone()];
    write_files(&both, None)?;
    log(&format!(
        "dois arquivos: lista igual: {}",
        read_files().as_deref() == Some(both.as_slice())
    ));
    let one = vec![png.clone()];
    write_files(&one, Some(&img))?;
    log(&format!(
        "imagem: lista igual: {}",
        read_files().as_deref() == Some(one.as_slice())
    ));
    match keep {
        Keep::Both => {
            write_files(&both, None)?;
            log("deixei os dois arquivos copiados: cole no Explorer");
            return Ok(());
        }
        Keep::Image => {
            log("deixei a imagem copiada: cole no Claude do desktop");
            return Ok(());
        }
        Keep::Nothing => {}
    }
    match (old_files, old_text) {
        (Some(f), _) => write_files(&f, None)?,
        (None, Some(t)) => write_text(&t)?,
        _ => crate::clipboard::clear()?,
    }
    log("devolvido como estava");
    Ok(())
}

/// `remdesk diag-audio --seconds S`: capta o som do desktop por S segundos e
/// mostra só contagens e volume (nada é gravado nem mostrado do conteúdo).
pub fn audio(seconds: u64) -> Result<(), String> {
    let mut cap = crate::audio::Capture::start()?;
    let f = cap.format();
    println!(
        "Formato do Windows: {} Hz, {} canais, {} bits{}.",
        f.rate,
        f.channels,
        f.bits,
        if f.float { " (ponto flutuante)" } else { "" }
    );
    let fim = std::time::Instant::now() + std::time::Duration::from_secs(seconds.max(1));
    let (mut blocos, mut bytes, mut pico, mut vazios) = (0u64, 0u64, 0i32, 0u64);
    let mut atraso_max = 0u64;
    while std::time::Instant::now() < fim {
        match cap.next_block(100)? {
            Some((us, pcm)) => {
                blocos += 1;
                bytes += pcm.len() as u64;
                atraso_max = atraso_max.max(crate::server::now_us().saturating_sub(us));
                for c in pcm.as_chunks::<2>().0 {
                    pico = pico.max((i16::from_le_bytes(*c) as i32).abs());
                }
            }
            None => vazios += 1,
        }
    }
    println!(
        "{blocos} blocos, {:.1} s de som (48 kHz estéreo), pico {:.0}% do máximo, {vazios} esperas sem som, atraso da captura até aqui: até {:.1} ms.",
        bytes as f64 / (OUT_BPS as f64),
        pico as f64 * 100.0 / 32767.0,
        atraso_max as f64 / 1000.0
    );
    Ok(())
}

const OUT_BPS: u64 = 48_000 * 4;
