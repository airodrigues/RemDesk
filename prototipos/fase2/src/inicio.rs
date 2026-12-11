//! Modo de inicialização do item G8 do Portão 0 (riscos R3 e R4): o que o
//! serviço de teste faz quando sobe junto com o Windows, antes de alguém
//! entrar na conta.
//!
//! - `comprimir_no_ambiente`: 5 s do compressor H.264 da placa no ambiente
//!   que está à vista (tela de login inclusive), realimentando a última
//!   imagem num ritmo fixo, porque a tela de login fica parada.
//! - `acordar_tela`: o pedido de "tela ligada" e um movimento de mouse de
//!   1 ponto, ida e volta (a técnica do R8). Nada de teclas.
//! - `servir_na_inicializacao`: espera o Tailscale ficar pronto, tentando a
//!   cada 2 s e anotando quanto demorou; pega o certificado com a conta do
//!   sistema; serve a página mínima só para o login do dono.
//!
//! Descartável; não é código de produto. Só mostra e encerra por tempo
//! (quem encerra é o serviço).

use crate::ambiente::{no_ambiente_a_vista, Anotar};
use crate::captura::{criar_dispositivo, listar_monitores, Duplicacao, Passo};
use crate::compressor::{Compressor, Config};
use crate::conversor::Conversor;
use crate::tailscale::{aceitador, quem_e, Ouvinte, Preparo, TAILSCALE};
use crate::{relogio, Res};
use axum::serve::Listener as _;
use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use windows::core::PWSTR;
use windows::Win32::Media::MediaFoundation::{MFStartup, MFSTARTUP_FULL, MF_VERSION};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::Power::{SetThreadExecutionState, ES_DISPLAY_REQUIRED};
use windows::Win32::System::RemoteDesktop::{WTSFreeMemory, WTSGetActiveConsoleSessionId, WTSQuerySessionInformationW, WTSSessionInfoEx, WTSUserName, WTSINFOEXW, WTS_CURRENT_SERVER_HANDLE, WTS_SESSIONSTATE_UNLOCK};
use windows::Win32::System::SystemInformation::{GetLocalTime, GetTickCount64};
use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_MOVE, MOUSEINPUT};

/// Segundos desde que o Windows ligou (a Inicialização Rápida está desligada
/// neste desktop, então desligar e ligar zera este contador).
pub fn ligado_ha_s() -> f64 {
    unsafe { GetTickCount64() as f64 / 1000.0 }
}

pub fn hora_local() -> String {
    let t = unsafe { GetLocalTime() };
    format!("{:02}:{:02}:{:02}", t.wHour, t.wMinute, t.wSecond)
}

/// Conta que entrou na sessão; `None` quando ninguém entrou (tela de login).
pub fn usuario_da_sessao(sessao: u32) -> Option<String> {
    unsafe {
        let mut p = PWSTR::null();
        let mut n = 0u32;
        WTSQuerySessionInformationW(Some(WTS_CURRENT_SERVER_HANDLE), sessao, WTSUserName, &mut p, &mut n).ok()?;
        let s = p.to_string().unwrap_or_default();
        WTSFreeMemory(p.0 as *mut _);
        (!s.is_empty()).then_some(s)
    }
}

/// Conta que entrou na sessão que está na tela (`None`: ninguém, ou nenhuma sessão na tela).
pub fn usuario_na_tela() -> Option<String> {
    let s = unsafe { WTSGetActiveConsoleSessionId() };
    if s == u32::MAX {
        return None;
    }
    usuario_da_sessao(s)
}

/// Conta da sessão e se ela está desbloqueada (`Some(false)`: bloqueada;
/// `None`: não deu para ler). O Windows pode abrir a conta sozinho depois de
/// ligar e deixá-la bloqueada no PIN (visto no G8): "há uma conta" não quer
/// dizer "o dono entrou".
pub fn desbloqueada(sessao: u32) -> Option<bool> {
    unsafe {
        let mut p = PWSTR::null();
        let mut n = 0u32;
        WTSQuerySessionInformationW(Some(WTS_CURRENT_SERVER_HANDLE), sessao, WTSSessionInfoEx, &mut p, &mut n).ok()?;
        let r = if n as usize >= std::mem::size_of::<WTSINFOEXW>() {
            let info = &*(p.0 as *const WTSINFOEXW);
            (info.Level == 1).then(|| info.Data.WTSInfoExLevel1.SessionFlags as u32 == WTS_SESSIONSTATE_UNLOCK)
        } else {
            None
        };
        WTSFreeMemory(p.0 as *mut _);
        r
    }
}

/// Conta e estado da sessão, para o registro: "airod (bloqueada)".
pub fn descrever_sessao(sessao: u32) -> String {
    match usuario_da_sessao(sessao) {
        None => "ninguém (tela de login)".into(),
        Some(u) => match desbloqueada(sessao) {
            Some(true) => format!("{u} (desbloqueada)"),
            Some(false) => format!("{u} (bloqueada)"),
            None => format!("{u} (estado do bloqueio desconhecido)"),
        },
    }
}

/// Conta que está usando o desktop: só se a sessão da tela está desbloqueada.
pub fn dono_usando() -> Option<String> {
    let s = unsafe { WTSGetActiveConsoleSessionId() };
    if s == u32::MAX || desbloqueada(s) != Some(true) {
        return None;
    }
    usuario_da_sessao(s)
}

/// Monitores que o Windows mostra agora, numa linha.
pub fn resumo_monitores() -> String {
    match listar_monitores() {
        Ok(l) if l.is_empty() => "nenhum monitor".into(),
        Ok(l) => l.iter().map(|m| format!("{} {}x{} em ({}, {})", m.nome, m.largura, m.altura, m.x, m.y)).collect::<Vec<_>>().join("; "),
        Err(e) => format!("não deu para listar ({e})"),
    }
}

/// A técnica do R8: pede ao Windows "tela ligada" (uma vez, sem prender) e
/// move o mouse 1 ponto e volta, no ambiente que está à vista. Nada de teclas.
pub fn acordar_tela(anotar: &Anotar) {
    anotar("acordar: pedido de tela ligada e movimento de mouse de 1 ponto, ida e volta".into());
    let r = no_ambiente_a_vista(|_| unsafe {
        SetThreadExecutionState(ES_DISPLAY_REQUIRED);
        let mov = |dx: i32| INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dy: 0, mouseData: 0, dwFlags: MOUSEEVENTF_MOVE, time: 0, dwExtraInfo: 0 } } };
        SendInput(&[mov(1), mov(-1)], std::mem::size_of::<INPUT>() as i32)
    });
    match r {
        Ok((nome, n)) => anotar(format!("acordar: feito no ambiente {nome}; o Windows aceitou {n} de 2 movimentos")),
        Err(e) => anotar(format!("acordar: falhou: {e}")),
    }
}

fn percentil(v: &[f64], p: f64) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    let i = ((v.len() - 1) as f64 * p).round() as usize;
    v[i]
}

/// Roda o compressor da placa por `segundos` no ambiente que está à vista e
/// anota o resultado. Devolve o nome do ambiente e se conseguiu uma imagem
/// da tela (`false`: nenhuma imagem em 3 s, provavelmente tela apagada).
/// Quantos quadros saíram comprimidos fica no registro.
pub fn comprimir_no_ambiente(segundos: u64, fps: u32, anotar: Anotar) -> Res<(String, bool)> {
    let (nome, r) = no_ambiente_a_vista(move |nome| comprimir_aqui(nome, segundos, fps, &anotar))?;
    Ok((nome, r?))
}

fn comprimir_aqui(nome: &str, segundos: u64, fps: u32, anotar: &Anotar) -> Res<bool> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
    }
    let lista = listar_monitores()?;
    let m = lista.iter().find(|m| m.x == 0 && m.y == 0).or(lista.first()).ok_or("nenhum monitor")?;
    let disp = criar_dispositivo(&m.adaptador)?;
    let dup = Duplicacao::nova(&disp, &m.saida).map_err(|e| format!("o Windows recusou capturar: {e}"))?;
    let (w, h) = (dup.largura, dup.altura);
    let mut conv = Conversor::novo(&disp, w, h, 8)?;
    let cfg = Config { largura: w, altura: h, fps, kbps: 20_000, gop: fps * 10, perfil: 100 };
    let (comp, rx) = Compressor::novo(&disp.device, &cfg)?;
    anotar(format!("compressão ({nome}): compressor escolhido: {}; listados pelo Windows: {:?}; {w}x{h} a {fps} quadros/s", comp.nome, comp.candidatos));

    // Primeira imagem, forçada: numa tela parada o Windows não avisa mudança.
    let t0 = Instant::now();
    let mut tem = false;
    while t0.elapsed() < Duration::from_secs(3) {
        if let Passo::Quadro(_) = dup.proximo_ex(&disp.ctx, 100, &conv.bgra, true)? {
            tem = true;
            break;
        }
    }
    if !tem {
        anotar(format!("compressão ({nome}): nenhuma imagem da tela em 3 s (tela apagada?); não comprimiu"));
        return Ok(false);
    }
    anotar(format!("compressão ({nome}): primeira imagem em {:.2} s", t0.elapsed().as_secs_f64()));
    let t1 = Instant::now();
    while comp.creditos() <= 0 && t1.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(1));
    }
    if comp.creditos() <= 0 {
        return Err("o compressor não pediu nenhuma entrada em 3 s".into());
    }

    // Realimenta a última imagem num ritmo fixo; troca por uma nova se a tela mudar.
    let intervalo = Duration::from_micros(1_000_000 / fps as u64);
    let passo_carimbo = 10_000_000 / fps as i64;
    let inicio = Instant::now();
    let fim = inicio + Duration::from_secs(segundos);
    let mut proximo = inicio;
    let mut entradas: HashMap<i64, i64> = HashMap::new();
    let (mut novos, mut sem_vaga, mut n_ent) = (0u32, 0u32, 0i64);
    let (mut saidas, mut completos, mut bytes) = (0u32, 0u32, 0usize);
    let mut lat: Vec<f64> = Vec::new();
    macro_rules! recolher {
        () => {
            while let Ok(s) = rx.try_recv() {
                saidas += 1;
                bytes += s.dados.len();
                if s.completo {
                    completos += 1;
                }
                if let Some(t) = entradas.get(&s.tempo_amostra) {
                    lat.push((s.t_saida_us - t) as f64 / 1000.0);
                }
            }
        };
    }
    while Instant::now() < fim {
        if let Passo::Quadro(_) = dup.proximo(&disp.ctx, 0, &conv.bgra)? {
            novos += 1;
        }
        if comp.creditos() > 0 {
            let nv12 = conv.converter()?;
            let carimbo = n_ent * passo_carimbo;
            entradas.insert(carimbo, relogio::agora_us());
            comp.entrar(&nv12, carimbo)?;
            n_ent += 1;
        } else {
            sem_vaga += 1;
        }
        recolher!();
        if comp.falhou() {
            return Err("o compressor avisou um erro".into());
        }
        proximo += intervalo;
        let agora = Instant::now();
        if proximo > agora {
            std::thread::sleep(proximo - agora);
        }
    }
    let t2 = Instant::now();
    while (saidas as i64) < n_ent && t2.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(5));
        recolher!();
    }
    let drenou = comp.drenar(2000);
    recolher!();
    lat.sort_by(|a, b| a.partial_cmp(b).unwrap());
    anotar(format!(
        "compressão ({nome}): {n_ent} quadros entraram em {segundos} s ({novos} imagens novas da tela; {sem_vaga} vezes sem vaga no compressor), {saidas} saíram ({completos} completos, {} KB); do quadro entrar até sair comprimido: mediana {:.1} ms, 95% até {:.1} ms, máximo {:.1} ms; esvaziou no fim: {}",
        bytes / 1024,
        percentil(&lat, 0.5),
        percentil(&lat, 0.95),
        lat.last().copied().unwrap_or(f64::NAN),
        if drenou { "sim" } else { "não" }
    ));
    Ok(true)
}

// ---------------- Tailscale e página ----------------

type Linha = Arc<dyn Fn(&str) + Send + Sync>;

async fn rodar(args: &[&str]) -> Res<String> {
    let s = tokio::process::Command::new(TAILSCALE).args(args).output().await?;
    if !s.status.success() {
        let erro = String::from_utf8_lossy(&s.stderr).trim().to_string();
        let saida = String::from_utf8_lossy(&s.stdout).trim().to_string();
        return Err(format!("código {:?}: {}", s.status.code(), if erro.is_empty() { saida } else { erro }).into());
    }
    Ok(String::from_utf8_lossy(&s.stdout).into_owned())
}

fn escapar(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Anota só quando a mensagem muda (as tentativas a cada 2 s não enchem o registro).
struct SoMudanca {
    ultima: String,
}

impl SoMudanca {
    fn anotar(&mut self, a: &Linha, s: String) {
        if s != self.ultima {
            a(&s);
            self.ultima = s;
        }
    }
}

fn t(inicio: Instant) -> String {
    format!("{:.1} s depois de o serviço subir (Windows ligado há {:.1} s)", inicio.elapsed().as_secs_f64(), ligado_ha_s())
}

/// Espera o Tailscale, pega o certificado com a conta do sistema e serve a
/// página mínima só para o login do dono. Nunca desiste: tenta até o
/// serviço encerrar por tempo.
pub async fn servir_na_inicializacao(pasta_cert: PathBuf, a: Linha, inicio: Instant) {
    // 1. Endereço.
    let mut m = SoMudanca { ultima: String::new() };
    let ip: Ipv4Addr = loop {
        match rodar(&["ip", "-4"]).await.and_then(|s| Ok(s.lines().next().ok_or("nenhum endereço")?.trim().parse::<Ipv4Addr>()?)) {
            Ok(ip) => break ip,
            Err(e) => m.anotar(&a, format!("Tailscale: ainda sem endereço ({e}); tentando a cada 2 s")),
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    };
    a(&format!("Tailscale: endereço {ip}, {}", t(inicio)));

    // 2. Estado "Running", nome e login do dono.
    let (nome, dono) = loop {
        match rodar(&["status", "--json"]).await.and_then(|s| Ok(serde_json::from_str::<serde_json::Value>(&s)?)) {
            Ok(st) => {
                let estado = st["BackendState"].as_str().unwrap_or("?").to_string();
                let nome = st["Self"]["DNSName"].as_str().unwrap_or("").trim_end_matches('.').to_string();
                let dono = st["Self"]["UserID"].as_u64().and_then(|u| st["User"][u.to_string()]["LoginName"].as_str().map(String::from)).unwrap_or_default();
                m.anotar(&a, format!("Tailscale: estado {estado}, nome {:?}, login do dono {}", nome, if dono.is_empty() { "ainda não" } else { "lido" }));
                if estado == "Running" && !nome.is_empty() && !dono.is_empty() {
                    break (nome, dono);
                }
            }
            Err(e) => m.anotar(&a, format!("Tailscale: status falhou ({e}); tentando a cada 2 s")),
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    };
    a(&format!("Tailscale: pronto (Running), nome {nome}, {}", t(inicio)));

    // 3. Certificado, com a conta do sistema, numa pasta fixa.
    let _ = std::fs::create_dir_all(&pasta_cert);
    let crt = pasta_cert.join(format!("{nome}.crt"));
    let key = pasta_cert.join(format!("{nome}.key"));
    if crt.exists() && key.exists() {
        a(&format!("certificado: reaproveitado de {} (pedido antes pela conta do sistema)", pasta_cert.display()));
    } else {
        loop {
            let t0 = Instant::now();
            match rodar(&["cert", "--cert-file", &crt.to_string_lossy(), "--key-file", &key.to_string_lossy(), &nome]).await {
                Ok(_) => {
                    a(&format!("certificado: obtido pela conta do sistema em {:.1} s, {}", t0.elapsed().as_secs_f64(), t(inicio)));
                    break;
                }
                Err(e) => m.anotar(&a, format!("certificado: falhou ({e}); tentando a cada 5 s")),
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    }
    let acc = match aceitador(&crt, &key) {
        Ok(x) => x,
        Err(e) => {
            a(&format!("certificado: não deu para carregar ({e}); a página não vai abrir"));
            return;
        }
    };

    // 4. Escuta só no endereço do Tailscale, porta 443.
    let p = Preparo { ip, nome: nome.clone(), dono, aceitador: acc };
    let mut ouvinte = loop {
        match Ouvinte::novo(&p, a.clone()).await {
            Ok(o) => break o,
            Err(e) => m.anotar(&a, format!("escuta: falhou ({e}); tentando a cada 2 s")),
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    };
    a(&format!("escuta: em {ip}:443, {}; página: https://{nome}/", t(inicio)));

    // 5. Atende (o Ouvinte já recusou, antes do HTTPS, quem não tem o login do dono).
    let mut numero: u64 = 0;
    loop {
        let (tls, quem) = ouvinte.accept().await;
        numero += 1;
        let (a, nome) = (a.clone(), nome.clone());
        tokio::spawn(async move {
            if let Err(e) = atender(numero, tls, quem, &a, &nome, inicio).await {
                a(&format!("conexão nº {numero} de {quem}: {e}"));
            }
        });
    }
}

async fn atender(numero: u64, mut tls: tokio_rustls::server::TlsStream<tokio::net::TcpStream>, quem: SocketAddr, a: &Linha, nome: &str, inicio: Instant) -> Res<()> {
    let mut buf = Vec::with_capacity(4096);
    let lido = tokio::time::timeout(Duration::from_secs(10), async {
        let mut pedaco = [0u8; 4096];
        loop {
            let n = tls.read(&mut pedaco).await?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&pedaco[..n]);
            if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.len() > 16 * 1024 {
                break;
            }
        }
        Ok::<_, std::io::Error>(())
    })
    .await;
    match lido {
        Err(_) => return Err("o pedido não chegou em 10 s".into()),
        Ok(Err(e)) => return Err(format!("erro ao ler o pedido: {e}").into()),
        Ok(Ok(())) => {}
    }
    let primeira = String::from_utf8_lossy(&buf).lines().next().unwrap_or("").to_string();
    let (codigo, corpo) = if primeira.starts_with("GET / ") {
        let (login, aparelho) = quem_e(quem).await.unwrap_or_else(|e| (format!("(whois falhou: {e})"), String::new()));
        let s = unsafe { WTSGetActiveConsoleSessionId() };
        let conta = (s != u32::MAX).then(|| descrever_sessao(s));
        a(&format!("página servida (nº {numero}) a {aparelho} ({login}), {}; conta aberta no desktop: {}", t(inicio), conta.as_deref().unwrap_or("nenhuma sessão na tela")));
        let linhas = [
            ("Login", login),
            ("Aparelho", aparelho),
            ("Servidor", nome.to_string()),
            ("Hora no desktop", hora_local()),
            ("Windows ligado há", format!("{:.0} s", ligado_ha_s())),
            ("Serviço de teste no ar há", format!("{:.0} s", inicio.elapsed().as_secs_f64())),
            ("Conta aberta no desktop", conta.unwrap_or_else(|| "nenhuma sessão na tela".into())),
        ];
        let tabela: String = linhas.iter().map(|(k, v)| format!("<tr><th>{}</th><td>{}</td></tr>", escapar(k), escapar(v))).collect();
        (
            200,
            format!(
                "<!doctype html><html lang=pt-BR><meta charset=utf-8><meta name=viewport content=\"width=device-width,initial-scale=1\">\
<title>RemDesk - teste G8</title><style>body{{font:16px system-ui,sans-serif;margin:1.5em;line-height:1.4}}th{{text-align:left;padding-right:1em;vertical-align:top}}td{{word-break:break-all}}</style>\
<h1>RemDesk: teste G8</h1><p>Protótipo de teste com a conta do sistema: só mostra quem você é para o Tailscale. Não controla nada.</p><table>{tabela}</table>"
            ),
        )
    } else {
        (404, "<!doctype html><meta charset=utf-8><p>não encontrado</p>".to_string())
    };
    let resposta = format!(
        "HTTP/1.1 {codigo} {}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Frame-Options: DENY\r\nConnection: close\r\n\r\n{corpo}",
        if codigo == 200 { "OK" } else { "Not Found" },
        corpo.len()
    );
    tls.write_all(resposta.as_bytes()).await?;
    tls.shutdown().await.ok();
    Ok(())
}
