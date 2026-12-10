//! Protótipo do item G3 do Portão 0 (fase 2): certificado do Tailscale, escuta só no
//! endereço do Tailscale e identidade de quem chega. Descartável; não é código de produto.
//!
//! Uso:
//!   proto-rede [--porta 443] [--minutos 30] [--pasta <pasta do certificado>] [--saida <pasta do registro>]
//!
//! - Lê o endereço IPv4 deste computador no Tailscale e o nome dele.
//! - Pede o certificado ao Tailscale só se os arquivos ainda não existem na pasta
//!   (padrão: %LOCALAPPDATA%\RemDeskProto). A chave nunca é mostrada.
//! - Escuta só em <endereço do Tailscale>:<porta>.
//! - Registra toda conexão aceita ANTES do HTTPS (hora e endereço de quem chegou).
//! - Para cada pedido, pergunta ao Tailscale quem é o aparelho (`tailscale whois`) e responde
//!   uma página com o login e o nome do aparelho. Só mostra; não aceita comando nenhum.
//! - Encerra sozinho no tempo dado (no máximo 30 minutos).

use std::io::Write as _;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::process::Command;
use tokio_rustls::TlsAcceptor;

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const TAILSCALE: &str = r"C:\Program Files\Tailscale\tailscale.exe";

struct Registro {
    arquivo: Mutex<std::fs::File>,
}

impl Registro {
    fn linha(&self, texto: &str) {
        let l = format!("[{}] {}", hora_local(), texto);
        println!("{l}");
        let mut f = self.arquivo.lock().unwrap();
        let _ = writeln!(f, "{l}");
        let _ = f.flush();
    }
}

fn hora_local() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds)
}

fn escapar(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

/// Faixa de endereços IPv4 do Tailscale: 100.64.0.0/10.
fn e_tailscale(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 100 && (o[1] & 0xC0) == 64
}

async fn rodar(args: &[&str]) -> Res<String> {
    let saida = Command::new(TAILSCALE).args(args).output().await?;
    if !saida.status.success() {
        return Err(format!(
            "tailscale {} saiu com código {:?}: {}",
            args.first().unwrap_or(&""),
            saida.status.code(),
            String::from_utf8_lossy(&saida.stderr).trim()
        )
        .into());
    }
    Ok(String::from_utf8_lossy(&saida.stdout).into_owned())
}

struct Args {
    porta: u16,
    minutos: u64,
    pasta: Option<PathBuf>,
    saida: Option<PathBuf>,
}

fn ler_args() -> Res<Args> {
    let mut a = Args { porta: 443, minutos: 30, pasta: None, saida: None };
    let v: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < v.len() {
        let valor = |nome: &str| -> Res<String> { v.get(i + 1).cloned().ok_or_else(|| format!("{nome} pede um valor").into()) };
        match v[i].as_str() {
            "--porta" => a.porta = valor("--porta")?.parse()?,
            "--minutos" => a.minutos = valor("--minutos")?.parse()?,
            "--pasta" => a.pasta = Some(valor("--pasta")?.into()),
            "--saida" => a.saida = Some(valor("--saida")?.into()),
            outro => return Err(format!("argumento desconhecido: {outro}").into()),
        }
        i += 2;
    }
    if a.minutos == 0 || a.minutos > 30 {
        return Err("--minutos vai de 1 a 30".into());
    }
    Ok(a)
}

fn main() {
    if let Err(e) = principal() {
        eprintln!("erro: {e}");
        std::process::exit(1);
    }
}

fn principal() -> Res<()> {
    let args = ler_args()?;
    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(servir(args))
}

async fn servir(args: Args) -> Res<()> {
    let pasta = match &args.pasta {
        Some(p) => p.clone(),
        None => PathBuf::from(std::env::var("LOCALAPPDATA")?).join("RemDeskProto"),
    };
    std::fs::create_dir_all(&pasta)?;
    let pasta_saida = args.saida.clone().unwrap_or_else(|| pasta.clone());
    std::fs::create_dir_all(&pasta_saida)?;
    let reg = Arc::new(Registro { arquivo: Mutex::new(std::fs::OpenOptions::new().create(true).append(true).open(pasta_saida.join("rede.log"))?) });

    // Encerra sozinho, aconteça o que acontecer.
    let limite = args.minutos;
    let reg_fim = reg.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(limite * 60));
        reg_fim.linha(&format!("tempo esgotado ({limite} min): encerrando"));
        std::process::exit(0);
    });

    // Endereço e nome no Tailscale, lidos na hora.
    let ip: Ipv4Addr = rodar(&["ip", "-4"]).await?.lines().next().ok_or("tailscale ip -4 não devolveu nada")?.trim().parse()?;
    if !e_tailscale(ip) {
        return Err(format!("o endereço {ip} não está na faixa do Tailscale").into());
    }
    let status: serde_json::Value = serde_json::from_str(&rodar(&["status", "--json"]).await?)?;
    let nome = status["Self"]["DNSName"].as_str().ok_or("status sem Self.DNSName")?.trim_end_matches('.').to_string();
    let dominios: Vec<String> = status["CertDomains"].as_array().map(|v| v.iter().filter_map(|d| d.as_str().map(String::from)).collect()).unwrap_or_default();
    if !dominios.iter().any(|d| d == &nome) {
        return Err(format!("o Tailscale não oferece certificado para {nome} (CertDomains: {dominios:?})").into());
    }
    reg.linha(&format!("Tailscale: endereço {ip}, nome {nome}"));

    // Certificado: pede só se ainda não existe.
    let crt = pasta.join(format!("{nome}.crt"));
    let key = pasta.join(format!("{nome}.key"));
    if crt.exists() && key.exists() {
        reg.linha("certificado já existe na pasta; não pede de novo");
    } else {
        reg.linha("pedindo o certificado ao Tailscale (pode levar até 1 minuto)…");
        let t0 = std::time::Instant::now();
        rodar(&["cert", "--cert-file", &crt.to_string_lossy(), "--key-file", &key.to_string_lossy(), &nome]).await?;
        reg.linha(&format!("certificado recebido em {:.1} s", t0.elapsed().as_secs_f64()));
    }
    let cadeia = carregar_cadeia(&crt)?;
    reg.linha(&format!("certificados na cadeia: {} (o esperado é 2 ou mais: o da máquina e o intermediário)", cadeia.len()));
    let chave = PrivateKeyDer::from_pem_file(&key).map_err(|e| format!("não consegui ler a chave: {e}"))?;

    #[allow(deprecated)] // o ring não tem troca de chaves pós-quântica; ver o registro do G3
    let provedor = Arc::new(rustls::crypto::ring::default_provider());
    let mut cfg = rustls::ServerConfig::builder_with_provider(provedor)
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(cadeia, chave)?;
    cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
    let aceitador = TlsAcceptor::from(Arc::new(cfg));

    let ouvinte = TcpListener::bind(SocketAddr::new(IpAddr::V4(ip), args.porta)).await.map_err(|e| format!("não consegui escutar em {ip}:{}: {e}", args.porta))?;
    reg.linha(&format!("escutando só em {ip}:{} por até {} min; abra https://{nome}{}/", args.porta, args.minutos, if args.porta == 443 { String::new() } else { format!(":{}", args.porta) }));

    let mut numero: u64 = 0;
    loop {
        let (soquete, quem) = match ouvinte.accept().await {
            Ok(x) => x,
            Err(e) => {
                reg.linha(&format!("erro ao aceitar: {e}"));
                continue;
            }
        };
        numero += 1;
        // Registrado antes do HTTPS: é o que a prova do G4 lê.
        reg.linha(&format!("conexão aceita nº {numero} de {quem}"));
        let _ = soquete.set_nodelay(true);
        let aceitador = aceitador.clone();
        let reg = reg.clone();
        let nome = nome.clone();
        tokio::spawn(async move {
            if let Err(e) = atender(numero, soquete, quem, aceitador, &reg, &nome).await {
                reg.linha(&format!("conexão nº {numero} de {quem}: {e}"));
            }
        });
    }
}

fn carregar_cadeia(crt: &Path) -> Res<Vec<CertificateDer<'static>>> {
    let mut v = Vec::new();
    for c in CertificateDer::pem_file_iter(crt).map_err(|e| format!("não consegui ler o certificado: {e}"))? {
        v.push(c.map_err(|e| format!("certificado ilegível: {e}"))?);
    }
    if v.is_empty() {
        return Err("o arquivo do certificado está vazio".into());
    }
    Ok(v)
}

async fn atender(numero: u64, soquete: tokio::net::TcpStream, quem: SocketAddr, aceitador: TlsAcceptor, reg: &Registro, nome: &str) -> Res<()> {
    let mut tls = tokio::time::timeout(Duration::from_secs(10), aceitador.accept(soquete)).await.map_err(|_| "HTTPS não completou em 10 s")?.map_err(|e| format!("HTTPS falhou: {e}"))?;
    let sni = tls.get_ref().1.server_name().unwrap_or("(sem nome)").to_string();
    reg.linha(&format!("conexão nº {numero}: HTTPS ok (nome pedido: {sni})"));

    // Lê só o cabeçalho do pedido (até 16 KB, até 10 s).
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
        Err(_) => return Err("pedido não chegou em 10 s".into()),
        Ok(Err(e)) => return Err(format!("erro ao ler o pedido: {e}").into()),
        Ok(Ok(())) => {}
    }
    let texto = String::from_utf8_lossy(&buf);
    let primeira = texto.lines().next().unwrap_or("").to_string();
    let host = texto.lines().find_map(|l| l.strip_prefix("Host: ").or_else(|| l.strip_prefix("host: "))).unwrap_or("").to_string();
    reg.linha(&format!("conexão nº {numero}: pedido \"{primeira}\", Host \"{host}\""));
    if primeira.is_empty() {
        return Ok(());
    }

    let (codigo, corpo) = if primeira.starts_with("GET / ") {
        (200, pagina(numero, quem, nome, &sni, reg).await)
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

async fn pagina(numero: u64, quem: SocketAddr, nome: &str, sni: &str, reg: &Registro) -> String {
    let consulta = quem.to_string();
    let (linhas, aviso) = match rodar(&["whois", "--json", &consulta]).await {
        Ok(json) => match serde_json::from_str::<serde_json::Value>(&json) {
            Ok(w) => {
                let login = w["UserProfile"]["LoginName"].as_str().unwrap_or("(sem login)").to_string();
                let aparelho = w["Node"]["Name"].as_str().unwrap_or("(sem nome)").trim_end_matches('.').to_string();
                let id = w["Node"]["StableID"].as_str().unwrap_or("(sem identificador)").to_string();
                let tags = match w["Node"].get("Tags") {
                    None => "nenhuma (a chave não existe)".to_string(),
                    Some(t) => t.to_string(),
                };
                reg.linha(&format!("conexão nº {numero}: whois de {quem}: aparelho {aparelho}, identificador {id}, tags {tags}, login informado"));
                (vec![("Login", login), ("Aparelho", aparelho), ("Identificador estável", id), ("Tags", tags)], String::new())
            }
            Err(e) => (Vec::new(), format!("a resposta do Tailscale não é JSON: {e}")),
        },
        Err(e) => {
            reg.linha(&format!("conexão nº {numero}: whois de {quem} falhou: {e}"));
            (Vec::new(), format!("o Tailscale não reconheceu esse endereço: {e}"))
        }
    };
    let mut tabela = String::new();
    for (k, v) in &linhas {
        tabela.push_str(&format!("<tr><th>{}</th><td>{}</td></tr>", escapar(k), escapar(v)));
    }
    format!(
        "<!doctype html><html lang=pt-BR><meta charset=utf-8><meta name=viewport content=\"width=device-width,initial-scale=1\">\
<title>RemDesk - teste de identidade</title>\
<style>body{{font:16px system-ui,sans-serif;margin:1.5em;line-height:1.4}}th{{text-align:left;padding-right:1em;vertical-align:top}}td{{word-break:break-all}}.av{{color:#b00}}</style>\
<h1>RemDesk: teste de identidade</h1>\
<p>Protótipo de teste: só mostra quem você é para o Tailscale. Não controla nada.</p>\
<table><tr><th>Servidor</th><td>{}</td></tr><tr><th>Nome pedido</th><td>{}</td></tr><tr><th>Você chegou de</th><td>{}</td></tr><tr><th>Conexão nº</th><td>{}</td></tr><tr><th>Hora no desktop</th><td>{}</td></tr>{}</table>{}",
        escapar(nome),
        escapar(sni),
        escapar(&quem.to_string()),
        numero,
        escapar(&hora_local()),
        tabela,
        if aviso.is_empty() { String::new() } else { format!("<p class=av>{}</p>", escapar(&aviso)) }
    )
}
