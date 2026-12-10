//! proto-video: protótipo descartável do item G1 do Portão 0 (fase 2).
//!
//! Modos:
//!   proto-video --listar
//!   proto-video --monitor <n> --segundos 30 --saida <pasta>       mede o compressor (R5)
//!
//! Só captura e comprime; não aceita mouse nem teclado de lugar nenhum.

use remdesk_proto_fase2::captura::{criar_dispositivo, listar_monitores, Duplicacao, Passo};
use remdesk_proto_fase2::compressor::{Compressor, Config, Saida};
use remdesk_proto_fase2::conversor::Conversor;
use remdesk_proto_fase2::janela::{Janela, Modo};
use remdesk_proto_fase2::{estat, relogio, Res};
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;
use windows::Win32::Media::MediaFoundation::{MFStartup, MFSTARTUP_FULL, MF_VERSION};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};

struct Args {
    listar: bool,
    monitor: usize,
    segundos: u64,
    saida: Option<PathBuf>,
    fps: u32,
    kbps: u32,
    perfil: u32,
    janela: bool,
}

fn ler_args() -> Res<Args> {
    let mut a = Args { listar: false, monitor: 0, segundos: 30, saida: None, fps: 60, kbps: 20_000, perfil: 100, janela: true };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut valor = |nome: &str| it.next().ok_or(format!("falta o valor de {nome}"));
        match arg.as_str() {
            "--listar" => a.listar = true,
            "--monitor" => a.monitor = valor("--monitor")?.parse()?,
            "--segundos" => a.segundos = valor("--segundos")?.parse()?,
            "--saida" => a.saida = Some(valor("--saida")?.into()),
            "--fps" => a.fps = valor("--fps")?.parse()?,
            "--kbps" => a.kbps = valor("--kbps")?.parse()?,
            "--perfil" => a.perfil = valor("--perfil")?.parse()?,
            "--sem-janela" => a.janela = false,
            outro => return Err(format!("argumento desconhecido: {outro}").into()),
        }
    }
    Ok(a)
}

fn main() {
    if let Err(e) = rodar() {
        eprintln!("ERRO: {e}");
        std::process::exit(1);
    }
}

fn rodar() -> Res<()> {
    let args = ler_args()?;
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
    }
    let monitores = listar_monitores()?;
    if args.listar {
        for m in &monitores {
            println!("monitor {}: {} {}x{} em ({}, {}) na placa {}", m.indice, m.nome, m.largura, m.altura, m.x, m.y, m.placa);
        }
        return Ok(());
    }
    medir(&args, &monitores)
}

/// Um quadro entregue ao compressor.
#[derive(Clone, Default)]
struct Reg {
    t_presente: i64,
    t_captura: i64,
    /// Logo antes de chamar a entrada do compressor.
    t_entrada: i64,
    /// Logo depois de a entrada voltar.
    t_entrada_fim: i64,
    t_saida: Option<i64>,
    bytes: usize,
    completo: bool,
    acumulados: u32,
}

fn recolher(rx: &std::sync::mpsc::Receiver<Saida>, quadros: &mut [Reg], mapa: &HashMap<i64, usize>, video: &mut Vec<u8>, orfas: &mut u32, primeira: &mut Option<Vec<u8>>) -> usize {
    let mut n = 0;
    while let Ok(s) = rx.try_recv() {
        n += 1;
        if primeira.is_none() {
            *primeira = Some(s.dados.clone());
        }
        match mapa.get(&s.tempo_amostra) {
            Some(&i) => {
                quadros[i].t_saida = Some(s.t_saida_us);
                quadros[i].bytes = s.dados.len();
                quadros[i].completo = s.completo || estat::tem_idr(&s.dados);
            }
            None => *orfas += 1,
        }
        video.extend_from_slice(&s.dados);
    }
    n
}

fn medir(args: &Args, monitores: &[remdesk_proto_fase2::captura::Monitor]) -> Res<()> {
    let m = monitores.get(args.monitor).ok_or("monitor não existe; use --listar")?;
    let pasta = args.saida.clone().ok_or("falta --saida <pasta> (fora do repositório)")?;
    std::fs::create_dir_all(&pasta)?;
    let mut resumo = String::new();
    let mut diz = |s: String| {
        println!("{s}");
        resumo.push_str(&s);
        resumo.push('\n');
    };

    diz(format!("monitor {}: {} {}x{} na placa {}", m.indice, m.nome, m.largura, m.altura, m.placa));
    let disp = criar_dispositivo(&m.adaptador)?;
    let dup = Duplicacao::nova(&disp, &m.saida)?;
    let (w, h) = (dup.largura, dup.altura);
    let mut conv = Conversor::novo(&disp, w, h, 8)?;
    let cfg = Config { largura: w, altura: h, fps: args.fps, kbps: args.kbps, gop: args.fps * 10, perfil: args.perfil };
    let (comp, rx) = Compressor::novo(&disp.device, &cfg)?;
    diz(format!("compressores H.264 de hardware listados pelo Windows: {:?}", comp.candidatos));
    diz(format!("compressor escolhido: {}", comp.nome));
    for a in &comp.ajustes {
        diz(format!("  ajuste: {a}"));
    }
    diz(format!("pedido: {}x{} a no máximo {} quadros/s, {} kbit/s, perfil {}", w, h, args.fps, args.kbps, args.perfil));

    let janela = args.janela.then(|| Janela::abrir(m.x, m.y, m.largura as i32, m.altura as i32, Modo::Rolar { mover_ms: 1, parar_ms: 0 }));
    std::thread::sleep(Duration::from_millis(700));

    // Espera o compressor dizer que aceita a primeira entrada.
    let t0 = relogio::agora_us();
    while comp.creditos() <= 0 && relogio::agora_us() - t0 < 3_000_000 {
        std::thread::sleep(Duration::from_millis(1));
    }
    if comp.creditos() <= 0 {
        return Err("o compressor não pediu nenhuma entrada em 3 s".into());
    }

    let intervalo = 1_000_000 / args.fps as i64;
    let inicio = relogio::agora_us();
    let fim = inicio + args.segundos as i64 * 1_000_000;
    let mut proximo = inicio;
    let mut quadros: Vec<Reg> = Vec::new();
    let mut mapa: HashMap<i64, usize> = HashMap::new();
    let mut video: Vec<u8> = Vec::new();
    let mut primeira: Option<Vec<u8>> = None;
    let (mut orfas, mut sem_credito, mut so_mouse, mut tempos, mut saidas) = (0u32, 0u32, 0u32, 0u32, 0usize);

    loop {
        let agora = relogio::agora_us();
        if agora >= fim {
            break;
        }
        if agora < proximo {
            std::thread::sleep(Duration::from_micros((proximo - agora) as u64));
        }
        match dup.proximo(&disp.ctx, 100, &conv.bgra)? {
            Passo::Quadro(info) => {
                proximo = info.t_captura_us + intervalo;
                if comp.creditos() <= 0 {
                    // "Nada de fila": se o compressor não aceita agora, o quadro é descartado.
                    sem_credito += 1;
                } else {
                    let nv12 = conv.converter()?;
                    let carimbo = info.t_captura_us * 10;
                    let t_entrada = relogio::agora_us();
                    comp.entrar(&nv12, carimbo)?;
                    let t_entrada_fim = relogio::agora_us();
                    mapa.insert(carimbo, quadros.len());
                    quadros.push(Reg { t_presente: info.t_presente_us, t_captura: info.t_captura_us, t_entrada, t_entrada_fim, acumulados: info.acumulados, ..Default::default() });
                }
            }
            Passo::SoMouse => so_mouse += 1,
            Passo::Tempo => tempos += 1,
        }
        saidas += recolher(&rx, &mut quadros, &mapa, &mut video, &mut orfas, &mut primeira);
        if comp.falhou() {
            return Err("o compressor avisou um erro durante a medição".into());
        }
    }
    let duracao_s = (relogio::agora_us() - inicio) as f64 / 1e6;

    // Sem mandar mais nada: as saídas que faltam têm de chegar sozinhas.
    let t_espera = relogio::agora_us();
    while saidas < quadros.len() && relogio::agora_us() - t_espera < 2_000_000 {
        std::thread::sleep(Duration::from_millis(1));
        saidas += recolher(&rx, &mut quadros, &mapa, &mut video, &mut orfas, &mut primeira);
    }
    let saidas_antes_do_dreno = saidas;
    let drenou = comp.drenar(3000);
    std::thread::sleep(Duration::from_millis(100));
    saidas += recolher(&rx, &mut quadros, &mapa, &mut video, &mut orfas, &mut primeira);
    if let Some(j) = janela {
        j.fechar();
    }

    // Arquivos (fora do repositório: o vídeo mostra a tela do dono).
    std::fs::write(pasta.join("video.h264"), &video)?;
    let mut csv = std::io::BufWriter::new(std::fs::File::create(pasta.join("quadros.csv"))?);
    writeln!(csv, "numero;t_presente_us;t_captura_us;t_entrada_us;t_entrada_fim_us;t_saida_us;bytes;completo;atualizacoes_juntadas")?;
    for (i, q) in quadros.iter().enumerate() {
        writeln!(
            csv,
            "{};{};{};{};{};{};{};{};{}",
            i,
            q.t_presente - inicio,
            q.t_captura - inicio,
            q.t_entrada - inicio,
            q.t_entrada_fim - inicio,
            q.t_saida.map(|t| (t - inicio).to_string()).unwrap_or_default(),
            q.bytes,
            q.completo as u8,
            q.acumulados
        )?;
    }
    csv.flush()?;

    // Contas.
    let entradas = quadros.len();
    diz(String::new());
    diz(format!("duração: {duracao_s:.1} s; entradas no compressor: {entradas} ({:.1} por segundo)", entradas as f64 / duracao_s));
    diz(format!("saídas antes de mandar esvaziar: {saidas_antes_do_dreno}; depois de esvaziar: {saidas} (esvaziou: {drenou}); saídas sem entrada correspondente: {orfas}"));
    diz(format!("quadros descartados porque o compressor não aceitava entrada: {sem_credito}; só o mouse mudou: {so_mouse}; esperas sem mudança na tela: {tempos}"));
    if let Some(p) = &primeira {
        diz(format!("primeira saída: unidades {} ; codec pelo SPS: {:?}; cabeçalho no tipo de saída: {} bytes", estat::tipos(p), estat::codec_do_sps(p), comp.cabecalho.len()));
    }
    let com_saida: Vec<&Reg> = quadros.iter().filter(|q| q.t_saida.is_some()).collect();
    if com_saida.is_empty() {
        diz("NENHUM quadro saiu do compressor.".into());
        std::fs::write(pasta.join("resumo.txt"), &resumo)?;
        return Err("nenhuma saída".into());
    }
    let estat_de = |nome: &str, v: Vec<i64>, diz: &mut dyn FnMut(String)| {
        let mut v = v;
        v.sort_unstable();
        diz(format!(
            "{nome}: mediana {:.2} ms; 95% em até {:.2} ms; 99% em até {:.2} ms; maior {:.2} ms; menor {:.2} ms",
            estat::mediana(&v) / 1000.0,
            estat::percentil(&v, 95.0) as f64 / 1000.0,
            estat::percentil(&v, 99.0) as f64 / 1000.0,
            *v.last().unwrap() as f64 / 1000.0,
            v[0] as f64 / 1000.0
        ));
        (estat::mediana(&v), estat::percentil(&v, 95.0))
    };
    let (med, p95) = estat_de("ATRASO captura -> quadro comprimido (todos os quadros, sem descartar o começo)", com_saida.iter().map(|q| q.t_saida.unwrap() - q.t_captura).collect(), &mut diz);
    estat_de("  parte: captura -> entrada entregue (cópia e conversão)", com_saida.iter().map(|q| q.t_entrada_fim - q.t_captura).collect(), &mut diz);
    estat_de("  parte: entrada entregue -> saída (compressão)", com_saida.iter().map(|q| q.t_saida.unwrap() - q.t_entrada_fim).collect(), &mut diz);
    estat_de("  informativo: imagem apresentada pelo Windows -> quadro comprimido", com_saida.iter().map(|q| q.t_saida.unwrap() - q.t_presente).collect(), &mut diz);
    diz(format!("  primeiro quadro: {:.2} ms", (com_saida[0].t_saida.unwrap() - com_saida[0].t_captura) as f64 / 1000.0));

    // Retenção: a saída do quadro N tem de vir antes da entrada do N+1.
    let mut depois_da_seguinte = 0;
    for par in quadros.windows(2) {
        match par[0].t_saida {
            Some(t) if t <= par[1].t_entrada => {}
            _ => depois_da_seguinte += 1,
        }
    }
    diz(format!("quadros cuja saída só veio depois da entrada do quadro seguinte (ou não veio): {depois_da_seguinte} de {}", entradas.saturating_sub(1)));
    let (fatias_p, fatias_b, fatias_i) = estat::contar_fatias(&video);
    diz(format!("fatias no vídeo gravado: {fatias_i} I, {fatias_p} P, {fatias_b} B"));
    let completos = quadros.iter().filter(|q| q.completo).count();
    let total: usize = quadros.iter().map(|q| q.bytes).sum();
    diz(format!("quadros completos: {completos}; tamanho total {:.1} MB; taxa média {:.0} kbit/s", total as f64 / 1e6, total as f64 * 8.0 / 1000.0 / duracao_s));

    // Critério do R5, escrito no plano antes da medição.
    let e_nvidia = comp.nome.to_uppercase().contains("NVIDIA");
    let nada_retido = saidas_antes_do_dreno == entradas && depois_da_seguinte == 0 && orfas == 0 && fatias_b == 0;
    let tempo_ok = med <= 20_000.0 && p95 <= 40_000;
    diz(String::new());
    diz(format!("R5 neste monitor ({}x{}):", w, h));
    diz(format!("  compressor da placa (o nome diz NVIDIA): {}", if e_nvidia { "sim" } else { "NÃO" }));
    diz(format!("  nada fica retido: {}", if nada_retido { "sim" } else { "NÃO" }));
    diz(format!("  mediana até 20 ms e 95% até 40 ms: {}", if tempo_ok { "sim" } else { "NÃO" }));
    diz(format!("  RESULTADO: {}", if e_nvidia && nada_retido && tempo_ok { "PASSOU" } else { "FALHOU" }));
    std::fs::write(pasta.join("resumo.txt"), &resumo)?;
    Ok(())
}
