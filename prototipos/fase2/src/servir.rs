//! Modo `--servir`: captura, comprime e manda o vídeo por WebSocket para a
//! página de teste `video.html`, só em `127.0.0.1`. Quando a tela para por
//! 300 ms, manda a imagem de refinamento (PNG, sem perda).
//!
//! Só mostra a tela; não aceita mouse nem teclado. Encerra sozinho.

use crate::captura::{criar_dispositivo, criar_textura, ler_rgba, Duplicacao, Monitor, Passo};
use crate::compressor::{Compressor, Config};
use crate::conversor::Conversor;
use crate::janela::{Janela, Modo};
use crate::{estat, relogio, Res};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse};
use axum::routing::get;
use std::io::Write;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::broadcast;
use windows::Win32::Graphics::Direct3D11::{D3D11_CPU_ACCESS_READ, D3D11_USAGE_STAGING};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};

pub struct Opcoes {
    pub endereco: SocketAddr,
    pub segundos: u64,
    pub fps: u32,
    pub kbps: u32,
    pub perfil: u32,
    /// Janela de texto: (rola por ms, pisca um canto por ms, para por ms). `None` = sem janela.
    pub janela: Option<(u64, u64, u64)>,
    pub saida: Option<PathBuf>,
    /// Só para diagnóstico: um quadro cujas regiões alteradas ficam todas dentro desta caixa
    /// (esquerda, topo, direita, base) não conta como mudança da tela.
    pub ignorar_caixa: Option<(i32, i32, i32, i32)>,
    /// Modo do item G5: HTTPS no endereço do Tailscale, porta 443, só para o login do dono.
    pub tailscale: bool,
}

/// O que as conexões compartilham com a thread de vídeo.
struct Estado {
    mensagens: broadcast::Sender<Arc<Vec<u8>>>,
    /// Texto JSON com a configuração do vídeo, pronto depois do primeiro quadro completo.
    config: Mutex<Option<String>>,
    /// Alguém acabou de conectar (ou pediu): mandar um quadro completo.
    pedir_completo: AtomicBool,
    registro: Mutex<Option<std::fs::File>>,
    /// "http" (127.0.0.1) ou "https" (Tailscale).
    esquema: &'static str,
    origem: String,
}

impl Estado {
    fn registrar(&self, linha: &str) {
        println!("{linha}");
        if let Some(f) = self.registro.lock().unwrap().as_mut() {
            let _ = writeln!(f, "{linha}");
            let _ = f.flush();
        }
    }
}

const PAGINA: &str = include_str!("../assets/video.html");
const TECLAS: &str = include_str!("../assets/teclas.html");

fn sha256_hex(dados: &[u8]) -> String {
    let mut h = [0u8; 32];
    unsafe {
        let _ = BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, dados, &mut h);
    }
    h.iter().map(|b| format!("{b:02x}")).collect()
}

fn png_rgb(rgba: &[u8], largura: u32, altura: u32) -> Res<Vec<u8>> {
    let mut rgb = Vec::with_capacity(rgba.len() / 4 * 3);
    for p in rgba.chunks_exact(4) {
        rgb.extend_from_slice(&p[..3]);
    }
    let mut saida = Vec::with_capacity(1 << 20);
    {
        let mut enc = png::Encoder::new(&mut saida, largura, altura);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        let mut w = enc.write_header()?;
        w.write_image_data(&rgb)?;
        w.finish()?;
    }
    Ok(saida)
}

pub fn servir(op: Opcoes, monitor: &Monitor) -> Res<()> {
    let ts = if op.tailscale { Some(crate::tailscale::preparar()?) } else { None };
    if ts.is_none() && !op.endereco.ip().is_loopback() {
        return Err("este modo só serve em 127.0.0.1 (ou use --servir-tailscale)".into());
    }
    let registro = match &op.saida {
        Some(p) => {
            std::fs::create_dir_all(p)?;
            Some(std::fs::File::create(p.join("servir.log"))?)
        }
        None => None,
    };
    let (mensagens, _) = broadcast::channel(64);
    let (esquema, origem) = match &ts {
        Some(p) => ("https", format!("https://{}", p.nome)),
        None => ("http", format!("http://{}", op.endereco)),
    };
    let estado = Arc::new(Estado { mensagens, config: Mutex::new(None), pedir_completo: AtomicBool::new(false), registro: Mutex::new(registro), esquema, origem });

    // Encerra sozinho, aconteça o que acontecer.
    let limite = op.segundos;
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(limite));
        println!("tempo esgotado ({limite} s): encerrando.");
        std::process::exit(0);
    });

    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    let app = axum::Router::new().route("/", get(pagina)).route("/ws", get(ws)).route("/teclas", get(pagina_teclas)).route("/teclas/ws", get(ws_teclas)).with_state(estado.clone());
    if let Some(p) = &ts {
        let e2 = estado.clone();
        let reg: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(move |l: &str| e2.registrar(l));
        let ouvinte = rt.block_on(crate::tailscale::Ouvinte::novo(p, reg))?;
        estado.registrar(&format!("servindo em https://{}/ (só em {}:443) por até {} s; só para ver; sem senha; só o login {}", p.nome, p.ip, op.segundos, p.dono));
        rt.spawn(async move {
            let _ = axum::serve(ouvinte, app).await;
        });
        return video(&op, monitor, &estado);
    }
    let ouvinte = rt.block_on(tokio::net::TcpListener::bind(op.endereco))?;
    estado.registrar(&format!("servindo em http://{} por até {} s (só para ver; sem senha; só neste computador)", op.endereco, op.segundos));
    {
        rt.spawn(async move {
            // Sem juntar pacotes pequenos (TCP_NODELAY): com ele desligado, os quadros
            // pequenos de uma tela quase parada esperavam ~30 ms a mais (medido em 2026-12-10).
            use axum::serve::ListenerExt;
            let ouvinte = ouvinte.tap_io(|tcp| {
                let _ = tcp.set_nodelay(true);
            });
            let _ = axum::serve(ouvinte, app).await;
        });
    }
    video(&op, monitor, &estado)
}

async fn pagina(State(estado): State<Arc<Estado>>, cab: HeaderMap) -> impl IntoResponse {
    if !host_certo(&estado, &cab) {
        return (StatusCode::FORBIDDEN, "acesso negado").into_response();
    }
    ([(header::CACHE_CONTROL, "no-store"), (header::X_FRAME_OPTIONS, "DENY")], Html(PAGINA)).into_response()
}

fn host_certo(estado: &Estado, cab: &HeaderMap) -> bool {
    let host = cab.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
    format!("{}://{host}", estado.esquema) == estado.origem
}

async fn pagina_teclas(State(estado): State<Arc<Estado>>, cab: HeaderMap) -> impl IntoResponse {
    if !host_certo(&estado, &cab) {
        return (StatusCode::FORBIDDEN, "acesso negado").into_response();
    }
    ([(header::CACHE_CONTROL, "no-store"), (header::X_FRAME_OPTIONS, "DENY")], Html(TECLAS)).into_response()
}

/// Item G5.3 (R9): a página de teclas manda cada tecla que recebeu, só para ficar no registro.
/// Nada daqui é injetado no desktop.
async fn ws_teclas(State(estado): State<Arc<Estado>>, cab: HeaderMap, up: WebSocketUpgrade) -> impl IntoResponse {
    let origem = cab.get(header::ORIGIN).and_then(|v| v.to_str().ok()).unwrap_or("");
    if !host_certo(&estado, &cab) || origem != estado.origem {
        return (StatusCode::FORBIDDEN, "acesso negado").into_response();
    }
    up.on_upgrade(move |mut s| async move {
        estado.registrar("página de teclas conectou");
        while let Some(Ok(m)) = s.recv().await {
            if let Message::Text(t) = m {
                let t = t.as_str();
                estado.registrar(&format!("tecla: {}", &t[..t.len().min(600)]));
            }
        }
        estado.registrar("página de teclas desconectou");
    })
    .into_response()
}

async fn ws(State(estado): State<Arc<Estado>>, cab: HeaderMap, up: WebSocketUpgrade) -> impl IntoResponse {
    // Outra página aberta no navegador não pode pedir a tela: a origem tem de ser a nossa.
    let origem = cab.get(header::ORIGIN).and_then(|v| v.to_str().ok()).unwrap_or("");
    if !host_certo(&estado, &cab) || origem != estado.origem {
        return (StatusCode::FORBIDDEN, "acesso negado").into_response();
    }
    up.on_upgrade(move |s| conexao(s, estado)).into_response()
}

async fn conexao(mut s: WebSocket, estado: Arc<Estado>) {
    estado.registrar("página conectou");
    let mut rx = estado.mensagens.subscribe();
    estado.pedir_completo.store(true, Ordering::SeqCst);
    // Espera a configuração do vídeo existir (vem com o primeiro quadro completo).
    let config = loop {
        if let Some(c) = estado.config.lock().unwrap().clone() {
            break c;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    if s.send(Message::Text(config.into())).await.is_err() {
        return;
    }
    let mut esperando_completo = true;
    loop {
        tokio::select! {
            m = rx.recv() => match m {
                Ok(m) => {
                    if m[0] == 1 {
                        if esperando_completo && m[1] == 0 {
                            continue; // só dá para começar por um quadro completo
                        }
                        esperando_completo = false;
                    }
                    if s.send(Message::Binary(m.as_ref().clone().into())).await.is_err() {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    estado.registrar(&format!("a página ficou para trás; {n} mensagens puladas; pedindo quadro completo"));
                    esperando_completo = true;
                    estado.pedir_completo.store(true, Ordering::SeqCst);
                }
                Err(_) => break,
            },
            m = s.recv() => match m {
                Some(Ok(Message::Text(t))) => {
                    if t.as_str().contains("\"quero_completo\"") {
                        estado.pedir_completo.store(true, Ordering::SeqCst);
                    }
                    estado.registrar(&format!("página: {}", t.as_str()));
                }
                Some(Ok(_)) => {}
                _ => break,
            }
        }
    }
    estado.registrar("página desconectou");
}

/// As regiões alteradas ficam todas dentro da caixa a ignorar?
fn dentro(caixa: Option<(i32, i32, i32, i32, u32)>, ignorar: Option<(i32, i32, i32, i32)>) -> bool {
    match (caixa, ignorar) {
        (Some((l, t, d, b, _)), Some((il, it, id, ib))) => l >= il && t >= it && d <= id && b <= ib,
        _ => false,
    }
}

fn video(op: &Opcoes, m: &Monitor, estado: &Estado) -> Res<()> {
    let disp = criar_dispositivo(&m.adaptador)?;
    let dup = Duplicacao::nova(&disp, &m.saida)?;
    let (w, h) = (dup.largura, dup.altura);
    let mut conv = Conversor::novo(&disp, w, h, 8)?;
    let apoio = criar_textura(&disp.device, w, h, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32)?;
    let cfg = Config { largura: w, altura: h, fps: op.fps, kbps: op.kbps, gop: op.fps * 60, perfil: op.perfil };
    let (comp, rx) = Compressor::novo(&disp.device, &cfg)?;
    estado.registrar(&format!("monitor {}: {} {}x{}; compressor: {}", m.indice, m.nome, w, h, comp.nome));
    let janela = op.janela.map(|(mover_ms, piscar_ms, parar_ms)| Janela::abrir(m.x, m.y, m.largura as i32, m.altura as i32, Modo::Rolar { mover_ms, piscar_ms, parar_ms }));
    std::thread::sleep(Duration::from_millis(500));

    let intervalo = 1_000_000 / op.fps as i64;
    let mut proximo = relogio::agora_us();
    let mut numero: u32 = 0;
    // Carimbo da entrada -> (número, instante da captura).
    let mut pendentes: std::collections::HashMap<i64, (u32, i64)> = std::collections::HashMap::new();
    let mut t_ultima_mudanca = relogio::agora_us();
    let mut refinado = false;
    let mut refinos: u32 = 0;
    let mut tem_imagem = false;
    let mut reenviar = false;
    let (mut com_regiao, mut sem_regiao) = (0u64, 0u64);
    let mut t_contagem = relogio::agora_us();
    let mut isolados = 0u32;
    // Diagnóstico: em que retângulo a tela mudou (contagem por caixa, a cada 5 s).
    let mut caixas: std::collections::HashMap<(i32, i32, i32, i32), u32> = std::collections::HashMap::new();
    // (carimbo do quadro recém-entregue ao compressor, prazo para esperar a saída dele)
    let mut esperar_saida: Option<(i64, i64)> = None;

    loop {
        let agora = relogio::agora_us();
        if agora < proximo {
            std::thread::sleep(Duration::from_micros((proximo - agora) as u64));
        }
        if estado.pedir_completo.swap(false, Ordering::SeqCst) {
            comp.pedir_quadro_completo();
            reenviar = true;
        }
        let mut entrar = None;
        match dup.proximo(&disp.ctx, 20, &conv.bgra) {
            Ok(Passo::Quadro(info)) if tem_imagem && (info.metadados == 0 || dentro(info.caixa, op.ignorar_caixa)) => {
                // Quadro "novo" sem nenhuma região alterada, ou alterado só dentro da caixa que o
                // teste mandou ignorar: não conta como mudança da tela.
                sem_regiao += 1;
                if reenviar {
                    entrar = Some(relogio::agora_us());
                }
            }
            Ok(Passo::Quadro(info)) => {
                com_regiao += 1;
                if let Some((l, t, d, b, _)) = info.caixa {
                    *caixas.entry((l, t, d, b)).or_insert(0) += 1;
                }
                // Diagnóstico: quadro isolado (a tela estava quieta há mais de 60 ms): onde mudou?
                if info.t_captura_us - t_ultima_mudanca > 60_000 && isolados < 60 {
                    isolados += 1;
                    estado.registrar(&format!("quadro isolado depois de {} ms quieta; regiões alteradas: {:?}", (info.t_captura_us - t_ultima_mudanca) / 1000, info.caixa));
                }
                proximo = info.t_captura_us + intervalo;
                t_ultima_mudanca = info.t_captura_us;
                refinado = false;
                tem_imagem = true;
                entrar = Some(info.t_captura_us);
            }
            Ok(Passo::SoMouse) | Ok(Passo::Tempo) => {
                // Tela parada e alguém pediu quadro completo: comprime de novo a última imagem.
                if reenviar && tem_imagem {
                    entrar = Some(relogio::agora_us());
                }
            }
            Err(e) => return Err(format!("a captura falhou: {e}").into()),
        }
        if let Some(t_captura) = entrar {
            if comp.creditos() > 0 {
                let nv12 = conv.converter()?;
                let carimbo = relogio::agora_us() * 10;
                comp.entrar(&nv12, carimbo)?;
                esperar_saida = Some((carimbo, relogio::agora_us() + 14_000));
                pendentes.insert(carimbo, (numero, t_captura));
                numero = numero.wrapping_add(1);
                if reenviar {
                    reenviar = false;
                    if refinado {
                        // O quadro completo pedido vai por cima da imagem exata na página:
                        // conta como "a tela acabou de parar", para um novo refinamento ir depois dele.
                        refinado = false;
                        t_ultima_mudanca = relogio::agora_us();
                    }
                }
            }
        }

        // Saídas do compressor -> página. Depois de entregar um quadro ao compressor, espera a
        // saída dele (até 14 ms) em vez de só olhar na volta seguinte do laço.
        loop {
            let s = if let Some((carimbo, prazo)) = esperar_saida {
                let falta = prazo - relogio::agora_us();
                if falta <= 0 {
                    esperar_saida = None;
                    continue;
                }
                match rx.recv_timeout(Duration::from_micros(falta as u64)) {
                    Ok(s) => {
                        if s.tempo_amostra == carimbo {
                            esperar_saida = None;
                        }
                        s
                    }
                    Err(_) => {
                        esperar_saida = None;
                        continue;
                    }
                }
            } else {
                match rx.try_recv() {
                    Ok(s) => s,
                    Err(_) => break,
                }
            };
            let Some((n, t_captura)) = pendentes.remove(&s.tempo_amostra) else { continue };
            let completo = s.completo || estat::tem_idr(&s.dados);
            if completo && estado.config.lock().unwrap().is_none() {
                if let Some(codec) = estat::codec_do_sps(&s.dados) {
                    let c = format!("{{\"tipo\":\"config\",\"codec\":\"{codec}\",\"largura\":{w},\"altura\":{h},\"fps\":{},\"compressor\":\"{}\",\"monitor\":\"{}\"}}", op.fps, comp.nome, m.nome.replace('\\', "\\\\"));
                    estado.registrar(&format!("configuração do vídeo: {c}"));
                    *estado.config.lock().unwrap() = Some(c);
                }
            }
            let mut msg = Vec::with_capacity(16 + s.dados.len());
            msg.extend_from_slice(&[1, completo as u8, 0, 0]);
            msg.extend_from_slice(&n.to_le_bytes());
            msg.extend_from_slice(&relogio::epoca_ms_de(t_captura).to_le_bytes());
            msg.extend_from_slice(&s.dados);
            let _ = estado.mensagens.send(Arc::new(msg));
        }

        // Refinamento: a tela parou há 300 ms.
        if tem_imagem && !refinado && relogio::agora_us() - t_ultima_mudanca >= 300_000 {
            let t0 = relogio::agora_us();
            let rgba = ler_rgba(&disp.ctx, &conv.bgra, &apoio, w, h)?;
            let t1 = relogio::agora_us();
            let resumo = sha256_hex(&rgba);
            let t2 = relogio::agora_us();
            let png = png_rgb(&rgba, w, h)?;
            let t3 = relogio::agora_us();
            refinos += 1;
            let json = format!(
                "{{\"tipo\":\"refino\",\"n\":{refinos},\"largura\":{w},\"altura\":{h},\"sha256\":\"{resumo}\",\"t_parou_ms\":{:.3},\"t_pronto_ms\":{:.3},\"ler_ms\":{:.1},\"resumo_ms\":{:.1},\"png_ms\":{:.1},\"png_bytes\":{}}}",
                relogio::epoca_ms_de(t_ultima_mudanca),
                relogio::epoca_ms_de(t3),
                (t1 - t0) as f64 / 1000.0,
                (t2 - t1) as f64 / 1000.0,
                (t3 - t2) as f64 / 1000.0,
                png.len()
            );
            estado.registrar(&format!("refinamento: {json}"));
            let mut msg = Vec::with_capacity(8 + json.len() + png.len());
            msg.extend_from_slice(&[2, 0, 0, 0]);
            msg.extend_from_slice(&(json.len() as u32).to_le_bytes());
            msg.extend_from_slice(json.as_bytes());
            msg.extend_from_slice(&png);
            let _ = estado.mensagens.send(Arc::new(msg));
            refinado = true;
        }
        if relogio::agora_us() - t_contagem >= 5_000_000 {
            t_contagem = relogio::agora_us();
            estado.registrar(&format!("captura: {com_regiao} quadros contados como mudança da tela, {sem_regiao} não contados (sem região alterada ou só dentro da caixa ignorada)"));
            let mut v: Vec<_> = caixas.drain().collect();
            v.sort_by(|a, b| b.1.cmp(&a.1));
            v.truncate(6);
            estado.registrar(&format!("  onde mudou nos últimos 5 s (esquerda, topo, direita, base: quadros): {v:?}"));
        }
        if comp.falhou() {
            if let Some(j) = janela {
                j.fechar();
            }
            return Err("o compressor avisou um erro".into());
        }
    }
}
