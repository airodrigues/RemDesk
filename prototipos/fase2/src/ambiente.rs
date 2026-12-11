//! Ambientes do Windows (área de trabalho normal, tela bloqueada, UAC) e a
//! captura que acompanha o ambiente que está à vista. Itens G7 e G8 do
//! Portão 0 (riscos R1 a R3).
//!
//! O Windows mostra a tela bloqueada e a janela de permissão (UAC) em um
//! ambiente separado ("área de trabalho segura", de nome `Winlogon`); só a
//! conta do sistema consegue abri-lo. Para capturar ou digitar nele, a
//! thread precisa ser posta nele (`SetThreadDesktop`) antes de criar
//! qualquer objeto da placa de vídeo, e não pode ter janela própria.

use crate::captura::{criar_dispositivo, criar_textura, ler_rgba, listar_monitores, Duplicacao, Passo};
use crate::Res;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Direct3D11::{D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::DXGI_ERROR_ACCESS_LOST;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::StationsAndDesktops::*;

/// Acesso pedido ao abrir o ambiente: tudo (a conta do sistema tem).
const TUDO: DESKTOP_ACCESS_FLAGS = DESKTOP_ACCESS_FLAGS(0x1000_0000); // GENERIC_ALL

fn nome_de(d: HDESK) -> Option<String> {
    let mut b = [0u16; 128];
    let mut usado = 0u32;
    unsafe {
        GetUserObjectInformationW(HANDLE(d.0), UOI_NAME, Some(b.as_mut_ptr() as *mut _), (b.len() * 2) as u32, Some(&mut usado)).ok()?;
    }
    let fim = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    Some(String::from_utf16_lossy(&b[..fim]))
}

/// Nome do ambiente que está à vista agora (`Default`, `Winlogon`...).
/// `None` quando esta conta não tem acesso a ele (conta comum diante da
/// tela bloqueada ou da UAC).
pub fn ambiente_a_vista() -> Option<String> {
    unsafe {
        let d = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS).ok()?;
        let n = nome_de(d);
        let _ = CloseDesktop(d);
        n
    }
}

/// Roda `f` em uma thread nova posta no ambiente que está à vista, e
/// devolve o nome do ambiente e o resultado. É o que permite mover o mouse
/// e digitar na tela bloqueada e na UAC.
pub fn no_ambiente_a_vista<R: Send + 'static>(f: impl FnOnce(&str) -> R + Send + 'static) -> Res<(String, R)> {
    let t = std::thread::spawn(move || -> Result<(String, R), String> {
        unsafe {
            let d = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, TUDO).map_err(|e| format!("não abriu o ambiente à vista: {e}"))?;
            SetThreadDesktop(d).map_err(|e| format!("não entrou no ambiente à vista: {e}"))?;
            let nome = nome_de(d).unwrap_or_else(|| "?".into());
            let r = f(&nome);
            Ok((nome, r))
        }
    });
    Ok(t.join().map_err(|_| "a thread do ambiente entrou em pânico")??)
}

/// Pedido de imagem fora da cadência normal, com um rótulo.
#[derive(Default)]
pub struct Pedidos {
    pub rotulo: Mutex<Option<String>>,
}

/// Estado compartilhado de uma captura.
pub struct Controle {
    pub parar: AtomicBool,
    /// Quadros novos entregues pelo Windows desde o começo (serve para ver
    /// se a tela mudou depois de um toque).
    pub quadros: AtomicU64,
    /// Intervalo entre imagens gravadas, em milissegundos.
    pub intervalo_ms: AtomicU64,
    pub pedidos: Pedidos,
}

impl Controle {
    pub fn novo() -> Arc<Self> {
        Arc::new(Self { parar: AtomicBool::new(false), quadros: AtomicU64::new(0), intervalo_ms: AtomicU64::new(2000), pedidos: Pedidos::default() })
    }
    pub fn pedir_imagem(&self, rotulo: &str) {
        *self.pedidos.rotulo.lock().unwrap() = Some(rotulo.to_string());
    }
}

/// Quem recebe as linhas de registro da captura.
pub type Anotar = Arc<dyn Fn(String) + Send + Sync>;

/// Fração dos pontos com algum canal acima de 24 (0 = tela preta).
pub fn fracao_clara(rgba: &[u8]) -> f64 {
    let n = rgba.len() / 4;
    if n == 0 {
        return 0.0;
    }
    let claros = rgba.chunks_exact(4).filter(|p| p[0] > 24 || p[1] > 24 || p[2] > 24).count();
    claros as f64 / n as f64
}

fn gravar_png(caminho: &PathBuf, rgba: &[u8], w: u32, h: u32) -> Res<()> {
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for p in rgba.chunks_exact(4) {
        rgb.extend_from_slice(&p[..3]);
    }
    let f = std::io::BufWriter::new(std::fs::File::create(caminho)?);
    let mut enc = png::Encoder::new(f, w, h);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    enc.write_header()?.write_image_data(&rgb)?;
    Ok(())
}

static SEQ: AtomicU64 = AtomicU64::new(0);

/// Inicia a captura do monitor principal no ambiente que está à vista
/// agora. A thread termina sozinha quando o ambiente à vista muda (quem
/// chama abre outra), quando `parar` é ligado ou em erro grave.
///
/// `troca` é o instante em que a troca de ambiente foi percebida: a
/// primeira imagem gravada registra quanto tempo levou desde ela.
pub fn iniciar_captura(saida: PathBuf, inicio: Instant, troca: Instant, ctl: Arc<Controle>, anotar: Anotar) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let r = capturar(&saida, inicio, troca, &ctl, &anotar);
        if let Err(e) = r {
            anotar(format!("captura: parou com erro: {e}"));
        }
    })
}

fn capturar(saida: &PathBuf, inicio: Instant, troca: Instant, ctl: &Controle, anotar: &Anotar) -> Res<()> {
    let (desk, nome) = unsafe {
        let d = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, TUDO).map_err(|e| format!("não abriu o ambiente à vista: {e}"))?;
        SetThreadDesktop(d).map_err(|e| format!("não entrou no ambiente à vista: {e}"))?;
        (d, nome_de(d).unwrap_or_else(|| "desconhecido".into()))
    };
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    anotar(format!("captura: começou no ambiente {nome}"));
    let comeco = Instant::now();
    let mut primeira = true;
    let mut ultima_gravacao = Instant::now() - Duration::from_secs(60);
    'refazer: while !ctl.parar.load(Ordering::SeqCst) {
        // Monitor principal: o que começa no ponto (0, 0).
        let lista = listar_monitores()?;
        let m = lista.iter().find(|m| m.x == 0 && m.y == 0).or(lista.first()).ok_or("nenhum monitor")?;
        let disp = criar_dispositivo(&m.adaptador)?;
        let dup = match Duplicacao::nova(&disp, &m.saida) {
            Ok(d) => d,
            Err(e) => {
                anotar(format!("captura: o Windows recusou capturar o ambiente {nome}: {e}"));
                std::thread::sleep(Duration::from_millis(500));
                if ambiente_mudou(&nome) {
                    break 'refazer;
                }
                continue 'refazer;
            }
        };
        let (w, h) = (dup.largura, dup.altura);
        let alvo = criar_textura(&disp.device, w, h, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_USAGE_DEFAULT, D3D11_BIND_RENDER_TARGET.0 as u32, 0)?;
        let apoio = criar_textura(&disp.device, w, h, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32)?;
        let mut tem_imagem = false;
        let mut avisou_sem_imagem = false;
        let mut ultima_checagem = Instant::now();
        loop {
            if ctl.parar.load(Ordering::SeqCst) {
                break 'refazer;
            }
            if ultima_checagem.elapsed() >= Duration::from_millis(200) {
                ultima_checagem = Instant::now();
                if ambiente_mudou(&nome) {
                    break 'refazer;
                }
            }
            match dup.proximo_ex(&disp.ctx, 100, &alvo, !tem_imagem) {
                Ok(Passo::Quadro(info)) if info.t_presente_us == 0 => {
                    // Entrega forçada (o Windows não disse que a imagem mudou): só vale se
                    // não for preta. Medido em 2026-12-11: numa tela que muda, a primeira
                    // entrega assim veio preta, e a imagem de verdade veio logo depois.
                    if fracao_clara(&ler_rgba(&disp.ctx, &alvo, &apoio, w, h)?) > 0.0 {
                        tem_imagem = true;
                        anotar(format!("captura: primeira imagem de {nome} veio sem aviso de mudança (tela parada) e não é preta; vale"));
                    }
                }
                Ok(Passo::Quadro(_)) => {
                    tem_imagem = true;
                    ctl.quadros.fetch_add(1, Ordering::SeqCst);
                }
                Ok(_) => {}
                Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST => {
                    anotar(format!("captura: o Windows tirou a captura ({nome}); refazendo"));
                    continue 'refazer;
                }
                Err(e) => {
                    anotar(format!("captura: erro ao pegar quadro ({nome}): {e}; refazendo"));
                    std::thread::sleep(Duration::from_millis(200));
                    continue 'refazer;
                }
            }
            if !tem_imagem && !avisou_sem_imagem && comeco.elapsed() > Duration::from_secs(3) {
                avisou_sem_imagem = true;
                anotar(format!("captura: nenhuma imagem de {nome} em 3 s"));
            }
            let pedido = if tem_imagem { ctl.pedidos.rotulo.lock().unwrap().take() } else { None };
            // Nos primeiros 3 s de cada ambiente, uma imagem a cada 0,5 s (o R1 mede a primeira boa em até 3 s).
            let intervalo = if comeco.elapsed() < Duration::from_secs(3) { Duration::from_millis(500) } else { Duration::from_millis(ctl.intervalo_ms.load(Ordering::SeqCst)) };
            if tem_imagem && (pedido.is_some() || primeira || ultima_gravacao.elapsed() >= intervalo) {
                ultima_gravacao = Instant::now();
                let rgba = ler_rgba(&disp.ctx, &alvo, &apoio, w, h)?;
                let clara = fracao_clara(&rgba);
                let seq = SEQ.fetch_add(1, Ordering::SeqCst);
                let t = inicio.elapsed().as_secs_f64();
                let rotulo = pedido.unwrap_or_else(|| "rotina".into());
                let arq = saida.join(format!("{seq:04}-{t:06.1}s-{nome}-{rotulo}.png"));
                gravar_png(&arq, &rgba, w, h)?;
                let extra = if primeira { format!("; primeira deste ambiente, {:.2} s depois da troca", troca.elapsed().as_secs_f64()) } else { String::new() };
                anotar(format!("imagem {seq:04} ({nome}, {rotulo}): {w}x{h}, {:.0}% de pontos claros{extra}", clara * 100.0));
                primeira = false;
            }
        }
    }
    unsafe {
        let _ = CloseDesktop(desk);
    }
    anotar(format!("captura: terminou no ambiente {nome}"));
    Ok(())
}

fn ambiente_mudou(nome: &str) -> bool {
    match ambiente_a_vista() {
        Some(n) => n != nome,
        None => true,
    }
}

#[cfg(test)]
mod testes {
    use super::fracao_clara;

    #[test]
    fn tela_preta_e_tela_clara() {
        assert_eq!(fracao_clara(&[0, 0, 0, 255, 10, 20, 24, 255]), 0.0);
        assert_eq!(fracao_clara(&[0, 0, 0, 255, 200, 0, 0, 255]), 0.5);
    }
}
