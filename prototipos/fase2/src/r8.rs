//! Modo `--r8`: a captura continua quando os monitores dormem ou são
//! desligados no botão? (risco R8)
//!
//! Para cada monitor ativo no começo, abre uma janelinha com um número que
//! troca a cada 500 ms e registra cada quadro capturado e cada erro, com
//! hora e resolução, gravando linha a linha. O monitor é seguido pelo nome
//! do dispositivo (`\\.\DISPLAY1`), não pela ordem: desligar um monitor no
//! botão pode reordenar as telas.
//!
//! Não comprime nem serve nada: só captura.

use crate::captura::{criar_dispositivo, criar_textura, listar_monitores, Duplicacao, Passo};
use crate::janela::{canal_de_avisos, Janela, Modo};
use crate::{relogio, Res};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::Win32::Graphics::Direct3D11::{D3D11_BIND_RENDER_TARGET, D3D11_USAGE_DEFAULT};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::Diagnostics::Debug::Beep;
use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED};
use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_MOVE, MOUSEINPUT};

pub struct Opcoes {
    pub segundos: u64,
    pub saida: PathBuf,
    /// Segundo em que o protótipo pede ao Windows para apagar os monitores.
    /// **Só com autorização do dono.** `None` = não apaga por comando.
    pub apagar_aos: Option<u64>,
    /// Segundo em que o protótipo pede "tela ligada" e move o mouse 1 ponto.
    pub acordar_aos: Option<u64>,
    /// (segundo, quantos bipes): avisos sonoros das etapas para o dono.
    pub bipes: Vec<(u64, u32)>,
}

#[derive(Clone)]
struct Evento {
    t_us: i64,
    monitor: String,
    tipo: &'static str,
    largura: u32,
    altura: u32,
    detalhe: String,
}

struct Registro {
    inicio_us: i64,
    arquivo: std::fs::File,
    eventos: Vec<Evento>,
}

impl Registro {
    fn anotar(&mut self, monitor: &str, tipo: &'static str, largura: u32, altura: u32, detalhe: String) {
        let t_us = relogio::agora_us();
        let hora = relogio::epoca_ms_de(t_us);
        let _ = writeln!(self.arquivo, "{:.3};{:.0};{};{};{};{};{}", (t_us - self.inicio_us) as f64 / 1e6, hora, monitor, tipo, largura, altura, detalhe);
        let _ = self.arquivo.flush();
        if tipo != "quadro" {
            println!("[{:7.2} s] {monitor} {tipo} {detalhe}", (t_us - self.inicio_us) as f64 / 1e6);
        }
        self.eventos.push(Evento { t_us, monitor: monitor.into(), tipo, largura, altura, detalhe });
    }
}

type Reg = Arc<Mutex<Registro>>;

fn capturar(nome: String, fim_us: i64, reg: Reg) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let anotar = |tipo, w, h, d: String| reg.lock().unwrap().anotar(&nome, tipo, w, h, d);
    let mut ultimo_estado = String::new();
    let mut ultimo_quadro: Option<i64> = None;
    while relogio::agora_us() < fim_us {
        // (Re)cria a captura, procurando o monitor pelo nome.
        let tentativa = (|| -> Result<_, String> {
            let lista = listar_monitores().map_err(|e| format!("não listou os monitores: {e}"))?;
            let m = lista.into_iter().find(|m| m.nome == nome).ok_or_else(|| "o monitor não está na lista do Windows".to_string())?;
            let disp = criar_dispositivo(&m.adaptador).map_err(|e| format!("não criou o dispositivo: {e}"))?;
            let dup = Duplicacao::nova(&disp, &m.saida).map_err(|e| format!("não criou a captura: {} {}", e.code(), e.message()))?;
            let destino = criar_textura(&disp.device, dup.largura, dup.altura, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_USAGE_DEFAULT, D3D11_BIND_RENDER_TARGET.0 as u32, 0).map_err(|e| format!("não criou a textura: {e}"))?;
            Ok((disp, dup, destino))
        })();
        let (disp, dup, destino) = match tentativa {
            Ok(t) => t,
            Err(e) => {
                if e != ultimo_estado {
                    anotar("sem-captura", 0, 0, e.clone());
                    ultimo_estado = e;
                }
                std::thread::sleep(Duration::from_millis(250));
                continue;
            }
        };
        ultimo_estado.clear();
        anotar("captura-criada", dup.largura, dup.altura, String::new());
        while relogio::agora_us() < fim_us {
            match dup.proximo(&disp.ctx, 1000, &destino) {
                Ok(Passo::Quadro(info)) => {
                    let intervalo = ultimo_quadro.map(|t| (info.t_captura_us - t) as f64 / 1000.0);
                    ultimo_quadro = Some(info.t_captura_us);
                    anotar("quadro", dup.largura, dup.altura, intervalo.map(|i| format!("{i:.0} ms desde o anterior")).unwrap_or_default());
                }
                Ok(Passo::SoMouse) => anotar("so-mouse", dup.largura, dup.altura, String::new()),
                Ok(Passo::Tempo) => anotar("sem-quadro-em-1s", dup.largura, dup.altura, String::new()),
                Err(e) => {
                    anotar("erro-da-captura", dup.largura, dup.altura, format!("{} {}", e.code(), e.message()));
                    break;
                }
            }
        }
    }
}

pub fn rodar(op: Opcoes) -> Res<()> {
    std::fs::create_dir_all(&op.saida)?;
    let mut arquivo = std::fs::File::create(op.saida.join("r8.csv"))?;
    writeln!(arquivo, "t_s;hora_ms;monitor;evento;largura;altura;detalhe")?;
    let inicio_us = relogio::agora_us();
    let fim_us = inicio_us + op.segundos as i64 * 1_000_000;
    let reg: Reg = Arc::new(Mutex::new(Registro { inicio_us, arquivo, eventos: Vec::new() }));
    let geral = |tipo, d: String| reg.lock().unwrap().anotar("-", tipo, 0, 0, d);

    // O que o Windows avisa (tela apagada/ligada, mudança de monitores).
    let avisos = canal_de_avisos();
    {
        let reg = reg.clone();
        std::thread::spawn(move || {
            while let Ok((_, texto)) = avisos.recv() {
                reg.lock().unwrap().anotar("-", "aviso-do-windows", 0, 0, texto);
            }
        });
    }

    let monitores = listar_monitores()?;
    let mut janelas = Vec::new();
    let mut threads = Vec::new();
    for m in &monitores {
        geral("monitor-no-inicio", format!("{} {}x{} em ({}, {})", m.nome, m.largura, m.altura, m.x, m.y));
        janelas.push(Janela::abrir(m.x, m.y, m.largura as i32, m.altura as i32, Modo::Contador));
        let (nome, reg) = (m.nome.clone(), reg.clone());
        threads.push(std::thread::spawn(move || capturar(nome, fim_us, reg)));
    }
    drop(monitores);

    let mut bipes = op.bipes.clone();
    let (mut apagar, mut acordar) = (op.apagar_aos, op.acordar_aos);
    while relogio::agora_us() < fim_us {
        let s = ((relogio::agora_us() - inicio_us) / 1_000_000) as u64;
        if let Some(i) = bipes.iter().position(|(quando, _)| s >= *quando) {
            let (_, n) = bipes.remove(i);
            geral("bipe", format!("{n} bipe(s)"));
            for _ in 0..n {
                unsafe {
                    let _ = Beep(880, 180);
                }
                std::thread::sleep(Duration::from_millis(120));
            }
        }
        if apagar.is_some_and(|q| s >= q) {
            apagar = None;
            geral("comando", "pedido ao Windows: apagar os monitores".into());
            if let Some(j) = janelas.first() {
                j.apagar_monitores();
            }
        }
        if acordar.is_some_and(|q| s >= q) {
            acordar = None;
            geral("comando", "pedido ao Windows: tela ligada, e movimento de mouse de 1 ponto".into());
            unsafe {
                SetThreadExecutionState(ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED);
                let entrada = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 1, dy: 0, mouseData: 0, dwFlags: MOUSEEVENTF_MOVE, time: 0, dwExtraInfo: 0 } } };
                SendInput(&[entrada], std::mem::size_of::<INPUT>() as i32);
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    unsafe {
        SetThreadExecutionState(ES_CONTINUOUS);
    }
    for t in threads {
        let _ = t.join();
    }
    for j in janelas {
        j.fechar();
    }

    // Resumo: por monitor, resoluções vistas e os maiores intervalos sem quadro.
    let r = reg.lock().unwrap();
    let mut texto = String::new();
    let mut diz = |s: String| {
        println!("{s}");
        texto.push_str(&s);
        texto.push('\n');
    };
    diz(String::new());
    diz("RESUMO (limite do plano: intervalo entre quadros de até 3 s)".into());
    let mut nomes: Vec<String> = r.eventos.iter().filter(|e| e.monitor != "-").map(|e| e.monitor.clone()).collect();
    nomes.sort();
    nomes.dedup();
    for nome in nomes {
        let quadros: Vec<&Evento> = r.eventos.iter().filter(|e| e.monitor == nome && e.tipo == "quadro").collect();
        let mut resolucoes: Vec<String> = quadros.iter().map(|e| format!("{}x{}", e.largura, e.altura)).collect();
        resolucoes.sort();
        resolucoes.dedup();
        diz(format!("{nome}: {} quadros; resoluções vistas: {:?}", quadros.len(), resolucoes));
        let mut marcos: Vec<i64> = vec![inicio_us];
        marcos.extend(quadros.iter().map(|e| e.t_us));
        marcos.push(fim_us);
        let mut maior = 0i64;
        for par in marcos.windows(2) {
            let d = par[1] - par[0];
            maior = maior.max(d);
            if d > 1_500_000 {
                diz(format!("  sem quadro por {:.1} s, de {:.1} s a {:.1} s", d as f64 / 1e6, (par[0] - inicio_us) as f64 / 1e6, (par[1] - inicio_us) as f64 / 1e6));
            }
        }
        diz(format!("  maior intervalo sem quadro: {:.2} s", maior as f64 / 1e6));
        let erros = r.eventos.iter().filter(|e| e.monitor == nome && (e.tipo == "erro-da-captura" || e.tipo == "sem-captura")).count();
        diz(format!("  erros e falhas ao recriar a captura: {erros}"));
    }
    for e in r.eventos.iter().filter(|e| e.monitor == "-" || matches!(e.tipo, "erro-da-captura" | "sem-captura" | "captura-criada")) {
        diz(format!("  [{:7.2} s] {} {} {}", (e.t_us - inicio_us) as f64 / 1e6, e.monitor, e.tipo, e.detalhe));
    }
    std::fs::write(op.saida.join("r8-resumo.txt"), &texto)?;
    Ok(())
}
