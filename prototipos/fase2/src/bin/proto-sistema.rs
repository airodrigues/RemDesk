//! proto-sistema: protótipo descartável do item G7 do Portão 0 (riscos R1 e R2).
//!
//!   proto-sistema servico
//!       papel de serviço do Windows (só o Gerenciador de Serviços chama assim):
//!       descobre a sessão que está na tela, lança nela o ajudante com a conta do
//!       sistema e encerra quando o ajudante sair. Encerra à força em 7 minutos.
//!   proto-sistema ajudante [--saida <pasta>] [--segundos 360] [--so-capturar]
//!       segue o roteiro fixo do G7.3 (tela bloqueada, depois UAC) e encerra
//!       sozinho em no máximo 6 minutos. Com --so-capturar não digita nem mexe
//!       no mouse: só acompanha o ambiente à vista e grava imagens (ensaio).
//!
//!   proto-sistema servico-inicio
//!       modo de inicialização do G8 (riscos R3 e R4): instalado para subir
//!       junto com o Windows. Lança o ajudante-inicio na sessão da tela
//!       (relançando se ele cair), espera o Tailscale, pega o certificado
//!       com a conta do sistema e serve a página mínima só para o login do
//!       dono. Encerra 10 minutos depois de subir ou 3 minutos depois de
//!       alguém entrar na conta; se já havia alguém na conta ao subir
//!       (ensaio), encerra em 6 minutos. Ao subir com ninguém na conta, volta
//!       o próprio início para manual (um único reinício).
//!   proto-sistema ajudante-inicio [--saida <pasta>] [--segundos 600]
//!       grava imagens do ambiente à vista a cada 2 s, roda 5 s do
//!       compressor da placa uma vez em cada ambiente, e encerra quando
//!       alguém entra na conta (ou pelo tempo). Não digita nada; o único
//!       movimento é o "acordar a tela" (mouse 1 ponto, ida e volta), e só
//!       se não vier imagem nenhuma.
//!
//! O G7 não abre porta. O G8 escuta só no endereço do Tailscale, porta 443,
//! e recusa antes do HTTPS quem não tem o login do dono. Nenhum dos dois lê
//! arquivo de comando ou o teclado. Nunca envia Enter.

use remdesk_proto_fase2::ambiente::{ambiente_a_vista, iniciar_captura, no_ambiente_a_vista, Anotar, Controle};
use remdesk_proto_fase2::captura::listar_monitores;
use remdesk_proto_fase2::inicio::{acordar_tela, comprimir_no_ambiente, desbloqueada, descrever_sessao, dono_usando, ligado_ha_s, resumo_monitores, servir_na_inicializacao, usuario_da_sessao};
use remdesk_proto_fase2::injetar::{self, botao_esquerdo, clicar_aqui, digitar_posicao, digitar_texto, frase_por_posicao, mover_mouse, posicao_mouse, tocar, BACKSPACE, CTRL};
use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Security::*;
use windows::Win32::System::Console::SetConsoleOutputCP;
use windows::Win32::System::Diagnostics::Debug::Beep;
use windows::Win32::System::RemoteDesktop::{ProcessIdToSessionId, WTSGetActiveConsoleSessionId};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};

const NOME_SERVICO: &str = "RemDeskProto";
const PASTA_DADOS: &str = r"C:\ProgramData\RemDeskProto";
/// Limite do ajudante (o plano manda 6 minutos).
const LIMITE_AJUDANTE_S: u64 = 360;
/// Limite do serviço: um pouco mais, para o ajudante encerrar primeiro.
const LIMITE_SERVICO_S: u64 = 420;
/// G8: limites do modo de inicialização.
const INICIO_SEM_LOGIN_S: u64 = 600;
const INICIO_DEPOIS_DO_LOGIN_S: u64 = 180;
const INICIO_ENSAIO_S: u64 = 360;
const INICIO_FORCA_S: u64 = 660;
const TEXTO: &str = "Teste-ação-123";
const TECLAS: &str = "Teste-acao-123";

// ---------------- registro ----------------

struct Reg {
    inicio: Instant,
    arq: Mutex<std::fs::File>,
}

fn hora_local() -> String {
    let t = unsafe { GetLocalTime() };
    format!("{:02}:{:02}:{:02}.{:03}", t.wHour, t.wMinute, t.wSecond, t.wMilliseconds)
}

impl Reg {
    fn novo(caminho: PathBuf) -> std::io::Result<Arc<Self>> {
        let arq = std::fs::OpenOptions::new().create(true).append(true).open(caminho)?;
        Ok(Arc::new(Self { inicio: Instant::now(), arq: Mutex::new(arq) }))
    }
    fn anotar(&self, s: &str) {
        let linha = format!("[{:7.2} s  {}] {s}", self.inicio.elapsed().as_secs_f64(), hora_local());
        // Nunca `println!`: se a saída fechar, ele entra em pânico e a thread do limite de tempo morre junto.
        let _ = writeln!(std::io::stdout(), "{linha}");
        let mut f = self.arq.lock().unwrap();
        let _ = writeln!(f, "{linha}");
        let _ = f.flush();
    }
}

fn bip(n: u32, freq: u32, dur: u32) {
    for _ in 0..n {
        unsafe {
            let _ = Beep(freq, dur);
        }
        std::thread::sleep(Duration::from_millis(120));
    }
}

fn conta_atual() -> String {
    let saida = std::process::Command::new("whoami").output();
    match saida {
        Ok(o) => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        Err(_) => "?".into(),
    }
}

fn sessao_atual() -> u32 {
    let mut s = u32::MAX;
    unsafe {
        let _ = ProcessIdToSessionId(GetCurrentProcessId(), &mut s);
    }
    s
}

// ---------------- serviço ----------------

windows_service::define_windows_service!(ffi_servico, servico_main);

fn servico_main(_args: Vec<OsString>) {
    let _ = std::fs::create_dir_all(PASTA_DADOS);
    let Ok(reg) = Reg::novo(PathBuf::from(PASTA_DADOS).join("servico.log")) else { return };
    if let Err(e) = rodar_servico(&reg) {
        reg.anotar(&format!("serviço: erro: {e}"));
    }
}

fn rodar_servico(reg: &Arc<Reg>) -> Result<(), Box<dyn std::error::Error>> {
    com_servico(reg, LIMITE_SERVICO_S, |reg, rx| {
        reg.anotar(&format!("serviço: no ar como {}, sessão {}", conta_atual(), sessao_atual()));
        if let Err(e) = lancar_ajudante(reg, rx) {
            reg.anotar(&format!("serviço: não lançou o ajudante: {e}"));
        }
    })
}

/// Registra o serviço no Windows, roda `corpo` e marca o serviço como parado.
/// Encerra o processo à força em `limite_s`, aconteça o que acontecer.
fn com_servico(reg: &Arc<Reg>, limite_s: u64, corpo: impl FnOnce(&Arc<Reg>, &std::sync::mpsc::Receiver<()>)) -> Result<(), Box<dyn std::error::Error>> {
    use windows_service::service::*;
    use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let handler = move |ev| match ev {
        ServiceControl::Stop => {
            let _ = tx.send(());
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    };
    let status = service_control_handler::register(NOME_SERVICO, handler)?;
    let estado = |s: ServiceState, aceita: ServiceControlAccept| ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: s,
        controls_accepted: aceita,
        exit_code: ServiceExitCode::Win32(0),
        checkpoint: 0,
        wait_hint: Duration::from_secs(5),
        process_id: None,
    };
    status.set_service_status(estado(ServiceState::Running, ServiceControlAccept::STOP))?;
    // Vigia do limite: encerra o processo de qualquer jeito.
    let r2 = reg.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(limite_s));
        r2.anotar("serviço: limite de tempo; encerrando à força");
        std::process::exit(3);
    });
    corpo(reg, &rx);
    reg.anotar("serviço: encerrando");
    status.set_service_status(estado(ServiceState::Stopped, ServiceControlAccept::empty()))?;
    Ok(())
}

/// Lança o ajudante na sessão que está na tela, com a conta do sistema
/// (cópia do próprio token do serviço, trocada de sessão), e espera ele sair.
fn lancar_ajudante(reg: &Arc<Reg>, parar: &std::sync::mpsc::Receiver<()>) -> Result<(), Box<dyn std::error::Error>> {
    let inicio = Instant::now();
    let sessao = loop {
        let s = unsafe { WTSGetActiveConsoleSessionId() };
        if s != u32::MAX {
            break s;
        }
        if inicio.elapsed() > Duration::from_secs(60) {
            return Err("nenhuma sessão na tela em 60 s".into());
        }
        std::thread::sleep(Duration::from_secs(2));
    };
    reg.anotar(&format!("serviço: sessão na tela: {sessao}"));
    let (processo, pid) = lancar_na_sessao(sessao, &format!("ajudante --saida \"{PASTA_DADOS}\""))?;
    reg.anotar(&format!("serviço: ajudante lançado (processo {pid}) na sessão {sessao}"));
    unsafe {
        loop {
            if WaitForSingleObject(processo, 500) == WAIT_OBJECT_0 {
                let mut cod = 0u32;
                let _ = GetExitCodeProcess(processo, &mut cod);
                reg.anotar(&format!("serviço: ajudante saiu com código {cod}"));
                break;
            }
            if parar.try_recv().is_ok() {
                reg.anotar("serviço: pedido de parada; encerrando o ajudante");
                let _ = TerminateProcess(processo, 4);
                break;
            }
        }
        let _ = CloseHandle(processo);
    }
    Ok(())
}

/// Lança este mesmo programa, com `args`, na sessão `sessao`, com a conta do
/// sistema (cópia do próprio token do serviço, trocada de sessão).
/// Devolve o processo (quem chama fecha) e o número dele.
fn lancar_na_sessao(sessao: u32, args: &str) -> Result<(HANDLE, u32), Box<dyn std::error::Error>> {
    unsafe {
        let mut meu = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY | TOKEN_ADJUST_DEFAULT | TOKEN_ADJUST_SESSIONID, &mut meu)?;
        let mut copia = HANDLE::default();
        let r = DuplicateTokenEx(meu, TOKEN_ACCESS_MASK(0x0200_0000), None, SecurityImpersonation, TokenPrimary, &mut copia); // MAXIMUM_ALLOWED
        let _ = CloseHandle(meu);
        r?;
        SetTokenInformation(copia, TokenSessionId, &sessao as *const u32 as *const _, 4)?;
        let exe = std::env::current_exe()?;
        let mut linha: Vec<u16> = format!("\"{}\" {args}", exe.display()).encode_utf16().chain([0]).collect();
        let mut mesa: Vec<u16> = "winsta0\\default".encode_utf16().chain([0]).collect();
        let si = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, lpDesktop: PWSTR(mesa.as_mut_ptr()), ..Default::default() };
        let mut pi = PROCESS_INFORMATION::default();
        let r = CreateProcessAsUserW(Some(copia), PCWSTR::null(), Some(PWSTR(linha.as_mut_ptr())), None, None, false, CREATE_NEW_CONSOLE, None, PCWSTR::null(), &si, &mut pi);
        let _ = CloseHandle(copia);
        r?;
        let _ = CloseHandle(pi.hThread);
        Ok((pi.hProcess, pi.dwProcessId))
    }
}

// ---------------- ajudante ----------------

struct ArgsAjudante {
    saida: PathBuf,
    segundos: u64,
    so_capturar: bool,
}

fn ler_args_ajudante(mut it: impl Iterator<Item = String>, limite: u64) -> Result<ArgsAjudante, String> {
    let mut a = ArgsAjudante { saida: PathBuf::from(PASTA_DADOS), segundos: limite, so_capturar: false };
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--saida" => a.saida = PathBuf::from(it.next().ok_or("falta o valor de --saida")?),
            "--segundos" => a.segundos = it.next().ok_or("falta o valor de --segundos")?.parse().map_err(|_| "--segundos inválido")?,
            "--so-capturar" => a.so_capturar = true,
            outro => return Err(format!("opção desconhecida: {outro}")),
        }
    }
    a.segundos = a.segundos.min(limite);
    Ok(a)
}

/// Mantém uma captura rodando no ambiente à vista (refaz quando ele muda).
struct Vigia {
    saida: PathBuf,
    reg: Arc<Reg>,
    anotar: Anotar,
    atual: Option<(std::thread::JoinHandle<()>, Arc<Controle>)>,
    ultimo: Option<Option<String>>,
    troca: Instant,
    ultimo_inicio: Instant,
    classe_ant: Classe,
    estavel: Classe,
}

/// Como o ambiente à vista foi lido. `Desconhecida` é "não deu para ler".
#[derive(Clone, Copy, PartialEq, Debug)]
enum Classe {
    Normal,
    Segura,
    Desconhecida,
}

fn classe_de(nome: &Option<String>) -> Classe {
    match nome.as_deref() {
        Some("Default") => Classe::Normal,
        Some(_) => Classe::Segura,
        None => Classe::Desconhecida,
    }
}

impl Vigia {
    fn novo(saida: PathBuf, reg: Arc<Reg>) -> Self {
        let r = reg.clone();
        let anotar: Anotar = Arc::new(move |s: String| r.anotar(&s));
        Self { saida, reg, anotar, atual: None, ultimo: None, troca: Instant::now(), ultimo_inicio: Instant::now() - Duration::from_secs(10), classe_ant: Classe::Desconhecida, estavel: Classe::Desconhecida }
    }

    /// Confere o ambiente à vista e mantém (ou para) a captura. Devolve o nome.
    fn passo(&mut self, capturar: bool) -> Option<String> {
        let nome = ambiente_a_vista();
        if self.ultimo.as_ref() != Some(&nome) {
            self.reg.anotar(&format!("ambiente à vista: {}", nome.as_deref().unwrap_or("(sem acesso; tela segura)")));
            self.troca = Instant::now();
            self.ultimo = Some(nome.clone());
        }
        // Só vale a leitura que se repete duas vezes seguidas; "não deu para ler" não muda nada.
        let c = classe_de(&nome);
        if c == self.classe_ant && c != Classe::Desconhecida {
            self.estavel = c;
        }
        self.classe_ant = c;
        if let Some((h, _)) = &self.atual {
            if h.is_finished() {
                self.atual = None;
            }
        }
        if !capturar {
            self.parar();
        } else if self.atual.is_none() && nome.is_some() && self.ultimo_inicio.elapsed() >= Duration::from_secs(1) {
            let ctl = Controle::novo();
            self.ultimo_inicio = Instant::now();
            let h = iniciar_captura(self.saida.clone(), self.reg.inicio, self.troca, ctl.clone(), self.anotar.clone());
            self.atual = Some((h, ctl));
        }
        nome
    }

    fn parar(&mut self) {
        if let Some((h, ctl)) = self.atual.take() {
            ctl.parar.store(true, Ordering::SeqCst);
            let _ = h.join();
        }
    }

    fn ctl(&self) -> Option<Arc<Controle>> {
        self.atual.as_ref().map(|(_, c)| c.clone())
    }

    fn pedir_imagem(&self, rotulo: &str) {
        if let Some(c) = self.ctl() {
            c.pedir_imagem(rotulo);
        }
    }

    fn quadros(&self) -> u64 {
        self.ctl().map(|c| c.quadros.load(Ordering::SeqCst)).unwrap_or(0)
    }

    fn intervalo(&self, ms: u64) {
        if let Some(c) = self.ctl() {
            c.intervalo_ms.store(ms, Ordering::SeqCst);
        }
    }

    /// Espera `ms` mantendo a captura; devolve `false` se a área de trabalho
    /// normal voltou (o roteiro da tela segura tem de parar).
    fn esperar(&mut self, ms: u64) -> bool {
        let fim = Instant::now() + Duration::from_millis(ms);
        loop {
            self.passo(true);
            if self.estavel == Classe::Normal {
                return false;
            }
            if Instant::now() >= fim {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Roda `f` no ambiente à vista **só se ele não for a área de trabalho
/// normal** (nada do roteiro pode cair em um programa do dono).
fn na_tela_segura<R: Send + 'static>(reg: &Reg, o_que: &str, f: impl FnOnce() -> R + Send + 'static) -> Option<R> {
    match no_ambiente_a_vista(move |nome| if nome == "Default" { None } else { Some(f()) }) {
        Ok((nome, Some(r))) => {
            reg.anotar(&format!("{o_que}: feito no ambiente {nome}"));
            Some(r)
        }
        Ok((nome, None)) => {
            reg.anotar(&format!("{o_que}: NÃO feito, o ambiente à vista é {nome}"));
            None
        }
        Err(e) => {
            reg.anotar(&format!("{o_que}: NÃO feito: {e}"));
            None
        }
    }
}

#[derive(Clone, Copy)]
struct Tela {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

fn conferir_mouse(reg: &Reg, tela: Tela, etiqueta: &str) {
    let (cx, cy) = (tela.x + tela.w / 2, tela.y + tela.h / 2);
    // Termina no alto da tela, longe de qualquer botão.
    let pontos = [(cx, cy), (cx - 300, cy - 150), (cx + 300, cy + 150), (cx, tela.y + tela.h * 8 / 100)];
    let r = na_tela_segura(reg, &format!("{etiqueta}: mover o ponteiro"), move || {
        pontos
            .iter()
            .map(|&(x, y)| {
                let aceito = mover_mouse(x, y);
                std::thread::sleep(Duration::from_millis(300));
                (x, y, aceito, posicao_mouse())
            })
            .collect::<Vec<_>>()
    });
    for (x, y, aceito, lido) in r.unwrap_or_default() {
        let ok = matches!(lido, Some((lx, ly)) if (lx - x).abs() <= 2 && (ly - y).abs() <= 2);
        reg.anotar(&format!("  ponteiro para ({x}, {y}): SendInput aceitou {aceito}; posição lida {lido:?}; {}", if ok { "CONFERE" } else { "NÃO CONFERE" }));
    }
}

fn janela_do_olho(v: &mut Vigia, tela: Tela, rotulo: &str) -> bool {
    // O próprio ajudante aperta e segura o "olho" do campo (posição medida na imagem da
    // tela bloqueada deste desktop em 2026-12-11: 55,1% da largura e 61,4% da altura).
    let (x, y) = (tela.x + tela.w * 551 / 1000, tela.y + tela.h * 614 / 1000);
    let reg = v.reg.clone();
    let r = na_tela_segura(&reg, &format!("{rotulo}: apertar e segurar o olho em ({x}, {y})"), move || {
        mover_mouse(x, y);
        std::thread::sleep(Duration::from_millis(200));
        botao_esquerdo(true)
    });
    if let Some(a) = r {
        reg.anotar(&format!("  botão apertado: {a} de 1 evento aceito"));
    }
    let ok = v.esperar(1200);
    if ok {
        v.pedir_imagem(rotulo);
    }
    let ok = ok && v.esperar(1500);
    let r = na_tela_segura(&reg, &format!("{rotulo}: soltar o olho"), || botao_esquerdo(false));
    if let Some(a) = r {
        reg.anotar(&format!("  botão solto: {a} de 1 evento aceito"));
    }
    ok && v.esperar(500)
}

fn apagar_campo(v: &mut Vigia, rotulo: &str) -> bool {
    let r = na_tela_segura(&v.reg, "apagar o campo (30 x Backspace)", || tocar(BACKSPACE, 30, 15));
    if let Some(a) = r {
        v.reg.anotar(&format!("  Backspace: {} de {} eventos aceitos", a.aceitos, a.enviados));
    }
    if !v.esperar(800) {
        return false;
    }
    v.pedir_imagem(rotulo);
    v.esperar(700)
}

/// Passo 1 do G7.3: a tela bloqueada. Devolve quando acabou ou quando a área
/// de trabalho voltou antes da hora. `true` se alguma tecla foi enviada.
fn roteiro_bloqueio(v: &mut Vigia, tela: Tela) -> (bool, bool) {
    let reg = v.reg.clone();
    reg.anotar("=== PASSO 1: tela bloqueada percebida; o roteiro começa (não toque no desktop até os 3 bipes longos) ===");
    bip(1, 880, 300);
    let mut digitou = false;
    let ok = (|| {
        if !v.esperar(3000) {
            return false;
        }
        conferir_mouse(&reg, tela, "bloqueio");
        v.pedir_imagem("bloqueio-mouse");
        if !v.esperar(1000) {
            return false;
        }
        // Fazer o campo de senha aparecer: primeiro uma tecla (Ctrl, que não digita nada).
        let q0 = v.quadros();
        let r = na_tela_segura(&reg, "tecla Ctrl para o campo aparecer", || tocar(CTRL, 1, 50));
        digitou = true;
        if let Some(a) = r {
            reg.anotar(&format!("  Ctrl: {} de {} eventos aceitos", a.aceitos, a.enviados));
        }
        if !v.esperar(2500) {
            return false;
        }
        let mudou = v.quadros().saturating_sub(q0);
        reg.anotar(&format!("  quadros novos depois do Ctrl: {mudou}"));
        if mudou < 5 {
            // A tela quase não mudou: a cortina não subiu. Um clique no alto da tela a levanta
            // (ali não há botão nenhum).
            let (x, y) = (tela.x + tela.w / 2, tela.y + tela.h * 8 / 100);
            na_tela_segura(&reg, &format!("clique no alto da tela ({x}, {y}) para a cortina subir"), move || {
                mover_mouse(x, y);
                std::thread::sleep(Duration::from_millis(200));
                clicar_aqui()
            });
            if !v.esperar(2500) {
                return false;
            }
        }
        v.pedir_imagem("campo");
        if !v.esperar(1000) {
            return false;
        }
        // Frase como TEXTO.
        let r = na_tela_segura(&reg, &format!("digitar como texto {TEXTO:?}"), || digitar_texto(TEXTO, 60, || true));
        if let Some(a) = r {
            reg.anotar(&format!("  texto: {} de {} eventos aceitos", a.aceitos, a.enviados));
        }
        if !v.esperar(800) {
            return false;
        }
        v.pedir_imagem("texto");
        if !janela_do_olho(v, tela, "olho-texto") || !apagar_campo(v, "apagado-1") {
            return false;
        }
        // Frase como TECLAS, pela posição.
        let teclas = frase_por_posicao(TECLAS).expect("frase do roteiro");
        let r = na_tela_segura(&reg, &format!("digitar como teclas, pela posição, {TECLAS:?}"), move || digitar_posicao(&teclas, 60));
        if let Some(a) = r {
            reg.anotar(&format!("  teclas: {} de {} eventos aceitos", a.aceitos, a.enviados));
        }
        if !v.esperar(800) {
            return false;
        }
        v.pedir_imagem("teclas");
        janela_do_olho(v, tela, "olho-teclas") && apagar_campo(v, "apagado-2")
    })();
    v.parar();
    if ok {
        reg.anotar("=== Roteiro do bloqueio terminado. Captura e digitação PARADAS até a área de trabalho voltar. PASSO 2: desbloqueie com a sua senha. ===");
    } else if digitou {
        reg.anotar("=== A área de trabalho voltou antes do fim do roteiro do bloqueio; roteiro interrompido. ===");
    } else {
        reg.anotar("=== A área de trabalho voltou antes de qualquer tecla; o roteiro do bloqueio espera um novo Win+L. ===");
        return (false, false);
    }
    bip(3, 440, 600);
    (ok, digitou)
}

/// Passo 3 do G7.3: a UAC.
fn roteiro_uac(v: &mut Vigia, tela: Tela) {
    let reg = v.reg.clone();
    reg.anotar("=== PASSO 3: tela segura de novo (a UAC); o roteiro começa ===");
    bip(1, 880, 300);
    if !v.esperar(2000) {
        reg.anotar("a UAC fechou antes do roteiro");
        return;
    }
    conferir_mouse(&reg, tela, "UAC");
    v.pedir_imagem("uac-mouse");
    // O ajudante põe o ponteiro em cima de "Não" (posição medida na imagem da UAC deste
    // desktop em 2026-12-11: 54,1% da largura e 60,8% da altura).
    let (x, y) = (tela.x + tela.w * 541 / 1000, tela.y + tela.h * 608 / 1000);
    na_tela_segura(&reg, &format!("ponteiro em cima de \"Não\" ({x}, {y})"), move || mover_mouse(x, y));
    if !v.esperar(1500) {
        reg.anotar("a UAC fechou antes do clique");
        return;
    }
    v.pedir_imagem("uac-antes-do-clique");
    if !v.esperar(600) {
        return;
    }
    let r = na_tela_segura(&reg, "clique onde o ponteiro está", || {
        let pos = posicao_mouse();
        (pos, clicar_aqui())
    });
    if let Some((pos, aceitos)) = r {
        reg.anotar(&format!("  clique em {pos:?}: {aceitos} de 2 eventos aceitos"));
    }
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(20) {
        if !v.esperar(100) {
            reg.anotar(&format!("=== a UAC fechou {:.2} s depois do clique ===", t.elapsed().as_secs_f64()));
            return;
        }
    }
    reg.anotar("=== a UAC NÃO fechou em 20 s depois do clique ===");
}

#[derive(PartialEq, Debug, Clone, Copy)]
enum Fase {
    EsperaBloqueio,
    EsperaDesbloqueio,
    EsperaUac,
    Fim,
}

fn ajudante(a: ArgsAjudante) -> i32 {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = SetConsoleOutputCP(65001);
    }
    if let Err(e) = std::fs::create_dir_all(&a.saida) {
        eprintln!("não criou {}: {e}", a.saida.display());
        return 1;
    }
    let reg = match Reg::novo(a.saida.join("ajudante.log")) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("não abriu o registro: {e}");
            return 1;
        }
    };
    // Limite de tempo, aconteça o que acontecer.
    let r2 = reg.clone();
    let segundos = a.segundos;
    let injeta = !a.so_capturar;
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(segundos));
        r2.anotar(&format!("tempo esgotado ({segundos} s); encerrando"));
        if injeta {
            // Nenhuma tecla pode ficar presa no desktop.
            let _ = no_ambiente_a_vista(|_| injetar::tecla_posicao(injetar::SHIFT, false));
        }
        std::process::exit(3);
    });
    reg.anotar(&format!("ajudante no ar como {}, sessão {}, limite {} s, {}", conta_atual(), sessao_atual(), a.segundos, if a.so_capturar { "SÓ CAPTURA (ensaio)" } else { "roteiro do G7.3" }));
    let tela = match listar_monitores() {
        Ok(l) => match l.iter().find(|m| m.x == 0 && m.y == 0).or(l.first()) {
            Some(m) => {
                reg.anotar(&format!("monitor principal: {} {}x{} em ({}, {})", m.nome, m.largura, m.altura, m.x, m.y));
                Tela { x: m.x, y: m.y, w: m.largura as i32, h: m.altura as i32 }
            }
            None => {
                reg.anotar("nenhum monitor");
                return 1;
            }
        },
        Err(e) => {
            reg.anotar(&format!("não listou os monitores: {e}"));
            return 1;
        }
    };
    let mut v = Vigia::novo(a.saida.clone(), reg.clone());
    if a.so_capturar {
        loop {
            v.passo(true);
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    reg.anotar("PASSO 1: aperte Win+L para bloquear a tela.");
    bip(1, 660, 200);
    let mut fase = Fase::EsperaBloqueio;
    let mut fim_em: Option<Instant> = None;
    loop {
        v.passo(fase != Fase::EsperaDesbloqueio);
        let seguro = v.estavel == Classe::Segura;
        let normal = v.estavel == Classe::Normal;
        match fase {
            Fase::EsperaBloqueio if seguro => {
                let (_, digitou) = roteiro_bloqueio(&mut v, tela);
                if digitou {
                    fase = Fase::EsperaDesbloqueio;
                } else {
                    reg.anotar("PASSO 1 de novo: aperte Win+L para bloquear a tela.");
                }
            }
            Fase::EsperaDesbloqueio if normal => {
                reg.anotar("Área de trabalho de volta; captura religada.");
                reg.anotar("PASSO 3: abra o Bloco de Notas com \"Executar como administrador\" (deve aparecer a janela de permissão).");
                bip(1, 660, 200);
                fase = Fase::EsperaUac;
            }
            Fase::EsperaUac if seguro => {
                roteiro_uac(&mut v, tela);
                fase = Fase::Fim;
                fim_em = Some(Instant::now() + Duration::from_secs(8));
                reg.anotar("FIM do roteiro. O ajudante encerra em 8 s.");
                bip(1, 1320, 600);
            }
            Fase::Fim if fim_em.is_some_and(|t| Instant::now() >= t) => {
                v.parar();
                reg.anotar("ajudante encerrado");
                return 0;
            }
            _ => {}
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

// ---------------- G8: modo de inicialização ----------------

windows_service::define_windows_service!(ffi_inicio, inicio_main);

fn carimbo_data() -> String {
    let t = unsafe { GetLocalTime() };
    format!("{:04}-{:02}-{:02}_{:02}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

fn inicio_main(_args: Vec<OsString>) {
    let pasta = PathBuf::from(PASTA_DADOS).join(format!("inicio-{}", carimbo_data()));
    let _ = std::fs::create_dir_all(&pasta);
    let Ok(reg) = Reg::novo(pasta.join("servico.log")) else { return };
    let p2 = pasta.clone();
    if let Err(e) = com_servico(&reg, INICIO_FORCA_S, move |reg, rx| corpo_inicio(reg, rx, p2)) {
        reg.anotar(&format!("serviço: erro: {e}"));
    }
}

fn corpo_inicio(reg: &Arc<Reg>, parar: &std::sync::mpsc::Receiver<()>, pasta: PathBuf) {
    let t0 = Instant::now();
    let sessao0 = unsafe { WTSGetActiveConsoleSessionId() };
    let conta0 = if sessao0 == u32::MAX { "nenhuma sessão".to_string() } else { descrever_sessao(sessao0) };
    // Ensaio só se o dono está usando o desktop (sessão desbloqueada). Uma
    // conta que o Windows abriu sozinho e deixou bloqueada é o teste de verdade.
    let ensaio = sessao0 != u32::MAX && desbloqueada(sessao0) == Some(true);
    reg.anotar(&format!(
        "serviço (inicialização): no ar como {}; Windows ligado há {:.1} s; sessão na tela: {}; conta aberta: {}; {}",
        conta_atual(),
        ligado_ha_s(),
        if sessao0 == u32::MAX { "nenhuma".to_string() } else { sessao0.to_string() },
        conta0,
        if ensaio { "ENSAIO (o dono está usando o desktop): encerra em 6 min" } else { "encerra em 10 min, ou 3 min depois de o dono desbloquear a sessão" }
    ));
    reg.anotar(&format!("serviço: monitores: {}", resumo_monitores()));
    if !ensaio {
        // Um único reinício: a próxima subida do Windows não roda isto de novo.
        let r = std::process::Command::new("sc.exe").args(["config", NOME_SERVICO, "start=", "demand"]).output();
        reg.anotar(&format!(
            "serviço: início do serviço voltado para manual: {}",
            match r {
                Ok(o) => format!("código {:?}", o.status.code()),
                Err(e) => format!("falhou: {e}"),
            }
        ));
    }

    // Tailscale, certificado e página, em paralelo.
    let r2 = reg.clone();
    let linha: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(move |s: &str| r2.anotar(s));
    let cert = PathBuf::from(PASTA_DADOS).join("cert");
    std::thread::spawn(move || match tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() {
        Ok(rt) => rt.block_on(servir_na_inicializacao(cert, linha, t0)),
        Err(e) => linha(&format!("tokio: {e}")),
    });

    let mut fim = t0 + Duration::from_secs(if ensaio { INICIO_ENSAIO_S } else { INICIO_SEM_LOGIN_S });
    let mut login_visto = ensaio;
    let mut ajudante: Option<(HANDLE, u32)> = None;
    let mut relancar = true;
    let mut proxima = Instant::now();
    let mut ult_login = Instant::now() - Duration::from_secs(10);
    let mut erro_ant = String::new();
    let mut conta_ant = conta0.clone();
    loop {
        if parar.try_recv().is_ok() {
            reg.anotar("serviço: pedido de parada");
            break;
        }
        if Instant::now() >= fim {
            reg.anotar("serviço: tempo do teste esgotado");
            break;
        }
        if ult_login.elapsed() >= Duration::from_secs(2) {
            ult_login = Instant::now();
            let s = unsafe { WTSGetActiveConsoleSessionId() };
            let d = if s == u32::MAX { "nenhuma sessão".to_string() } else { descrever_sessao(s) };
            if d != conta_ant {
                reg.anotar(&format!("serviço: sessão na tela: {d}, {:.1} s depois de o serviço subir (Windows ligado há {:.1} s)", t0.elapsed().as_secs_f64(), ligado_ha_s()));
                conta_ant = d;
            }
            if let Some(u) = dono_usando().filter(|_| !login_visto) {
                login_visto = true;
                let novo = Instant::now() + Duration::from_secs(INICIO_DEPOIS_DO_LOGIN_S);
                if novo < fim {
                    fim = novo;
                }
                reg.anotar(&format!("serviço: o dono desbloqueou a sessão ({u}), {:.1} s depois de o serviço subir (Windows ligado há {:.1} s); encerra em até 3 min", t0.elapsed().as_secs_f64(), ligado_ha_s()));
            }
        }
        if let Some((h, pid)) = ajudante {
            if unsafe { WaitForSingleObject(h, 0) } == WAIT_OBJECT_0 {
                let mut cod = 0u32;
                unsafe {
                    let _ = GetExitCodeProcess(h, &mut cod);
                    let _ = CloseHandle(h);
                }
                ajudante = None;
                if cod == 0 {
                    relancar = false;
                    reg.anotar(&format!("serviço: o ajudante (processo {pid}) terminou o trabalho (código 0); não relança"));
                } else {
                    reg.anotar(&format!("serviço: o ajudante (processo {pid}) saiu com código {cod}; relança em 2 s"));
                    proxima = Instant::now() + Duration::from_secs(2);
                }
            }
        } else if relancar && Instant::now() >= proxima && fim.saturating_duration_since(Instant::now()) > Duration::from_secs(5) {
            proxima = Instant::now() + Duration::from_secs(2);
            let s = unsafe { WTSGetActiveConsoleSessionId() };
            if s == u32::MAX {
                let e = "serviço: nenhuma sessão na tela ainda; tentando a cada 2 s".to_string();
                if e != erro_ant {
                    reg.anotar(&e);
                    erro_ant = e;
                }
            } else {
                let resta = fim.saturating_duration_since(Instant::now()).as_secs().max(1);
                match lancar_na_sessao(s, &format!("ajudante-inicio --saida \"{}\" --segundos {resta}", pasta.display())) {
                    Ok((h, pid)) => {
                        ajudante = Some((h, pid));
                        erro_ant.clear();
                        reg.anotar(&format!("serviço: ajudante lançado (processo {pid}) na sessão {s}, {:.1} s depois de o serviço subir (Windows ligado há {:.1} s)", t0.elapsed().as_secs_f64(), ligado_ha_s()));
                    }
                    Err(e) => {
                        let e = format!("serviço: não lançou o ajudante na sessão {s}: {e}; tentando a cada 2 s");
                        if e != erro_ant {
                            reg.anotar(&e);
                            erro_ant = e;
                        }
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    if let Some((h, pid)) = ajudante {
        unsafe {
            let _ = TerminateProcess(h, 4);
            let _ = CloseHandle(h);
        }
        reg.anotar(&format!("serviço: ajudante (processo {pid}) encerrado"));
    }
}

/// Ajudante do G8: imagens a cada 2 s, 5 s de compressão por ambiente, e
/// encerra quando o dono desbloqueia a sessão. Nunca chega aos roteiros do G7.
fn ajudante_inicio(a: ArgsAjudante) -> i32 {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = SetConsoleOutputCP(65001);
    }
    if std::fs::create_dir_all(&a.saida).is_err() {
        return 1;
    }
    let Ok(reg) = Reg::novo(a.saida.join("ajudante.log")) else { return 1 };
    let r2 = reg.clone();
    let segundos = a.segundos;
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(segundos));
        r2.anotar(&format!("tempo esgotado ({segundos} s); encerrando"));
        std::process::exit(3);
    });
    let sessao = sessao_atual();
    let mut conta_ant = descrever_sessao(sessao);
    reg.anotar(&format!(
        "ajudante (inicialização) no ar como {}, sessão {sessao}; Windows ligado há {:.1} s; limite {segundos} s; conta aberta: {conta_ant}",
        conta_atual(),
        ligado_ha_s(),
    ));
    let ja_desbloqueada = desbloqueada(sessao) == Some(true);
    let mut v = Vigia::novo(a.saida.clone(), reg.clone());
    let mut comprimidos: Vec<String> = Vec::new();
    let mut acordou = false;
    let mut mon_ant = String::new();
    let longe = Instant::now() - Duration::from_secs(60);
    let (mut ult_mon, mut ult_rel, mut ult_login) = (longe, Instant::now(), longe);
    let mut quadros_ant = 0u64;
    loop {
        if ult_login.elapsed() >= Duration::from_secs(1) {
            ult_login = Instant::now();
            let d = descrever_sessao(sessao);
            if d != conta_ant {
                reg.anotar(&format!("sessão: {d}; Windows ligado há {:.1} s", ligado_ha_s()));
                conta_ant = d;
            }
            // Para só quando o dono desbloqueia (ou já estava desbloqueada no
            // ensaio, aí segue até o tempo): nada é gravado da área de trabalho dele.
            if !ja_desbloqueada && desbloqueada(sessao) == Some(true) {
                let u = usuario_da_sessao(sessao).unwrap_or_default();
                reg.anotar(&format!("o dono desbloqueou a sessão ({u}); Windows ligado há {:.1} s; o ajudante para de capturar e encerra", ligado_ha_s()));
                v.parar();
                return 0;
            }
        }
        let nome = v.passo(true);
        if ult_mon.elapsed() >= Duration::from_secs(2) {
            ult_mon = Instant::now();
            let m = resumo_monitores();
            if m != mon_ant {
                reg.anotar(&format!("monitores: {m}"));
                mon_ant = m;
            }
        }
        if ult_rel.elapsed() >= Duration::from_secs(10) {
            ult_rel = Instant::now();
            let q = v.quadros();
            reg.anotar(&format!("ambiente {}; imagens novas da tela nos últimos 10 s: {}", nome.as_deref().unwrap_or("(sem acesso)"), q.saturating_sub(quadros_ant)));
            quadros_ant = q;
        }
        if let Some(n) = &nome {
            if v.estavel != Classe::Desconhecida && v.troca.elapsed() >= Duration::from_secs(3) && !comprimidos.contains(n) {
                v.parar();
                match comprimir_no_ambiente(5, 30, v.anotar.clone()) {
                    Ok((nm, true)) => comprimidos.push(nm),
                    Ok((nm, false)) if !acordou => {
                        acordou = true;
                        acordar_tela(&v.anotar);
                        std::thread::sleep(Duration::from_secs(2));
                        let _ = nm;
                    }
                    Ok((nm, false)) => {
                        reg.anotar(&format!("compressão ({nm}): sem imagem nem depois de acordar a tela; não tenta de novo neste ambiente"));
                        comprimidos.push(nm);
                    }
                    Err(e) => {
                        reg.anotar(&format!("compressão ({n}): erro: {e}; não tenta de novo neste ambiente"));
                        comprimidos.push(n.clone());
                    }
                }
                quadros_ant = 0;
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn main() {
    let mut it = std::env::args().skip(1);
    match it.next().as_deref() {
        Some("servico") => {
            if let Err(e) = windows_service::service_dispatcher::start(NOME_SERVICO, ffi_servico) {
                eprintln!("este modo só roda como serviço do Windows: {e}");
                std::process::exit(1);
            }
        }
        Some("ajudante") => match ler_args_ajudante(it, LIMITE_AJUDANTE_S) {
            Ok(a) => std::process::exit(ajudante(a)),
            Err(e) => {
                eprintln!("erro: {e}");
                std::process::exit(1);
            }
        },
        Some("servico-inicio") => {
            if let Err(e) = windows_service::service_dispatcher::start(NOME_SERVICO, ffi_inicio) {
                eprintln!("este modo só roda como serviço do Windows: {e}");
                std::process::exit(1);
            }
        }
        Some("estado-sessao") => {
            // Diagnóstico: conta e bloqueio da sessão na tela, sem mexer em nada.
            let s = unsafe { WTSGetActiveConsoleSessionId() };
            println!("sessão na tela: {s}; {}", descrever_sessao(s));
        }
        Some("ensaio-rede") => {
            // Só para o agente ensaiar, como programa comum, a parte de rede do G8.
            let mut pasta = None;
            let mut segundos = 60u64;
            while let Some(arg) = it.next() {
                match arg.as_str() {
                    "--cert" => pasta = it.next().map(PathBuf::from),
                    "--segundos" => segundos = it.next().and_then(|s| s.parse().ok()).unwrap_or(60).min(300),
                    _ => {}
                }
            }
            let Some(pasta) = pasta else {
                eprintln!("uso: proto-sistema ensaio-rede --cert <pasta fora do repositório> [--segundos 60]");
                std::process::exit(1);
            };
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(segundos));
                std::process::exit(0);
            });
            let inicio = Instant::now();
            let linha: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(move |s: &str| {
                let _ = writeln!(std::io::stdout(), "[{:6.1} s] {s}", inicio.elapsed().as_secs_f64());
            });
            let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("tokio");
            rt.block_on(servir_na_inicializacao(pasta, linha, inicio));
        }
        Some("ajudante-inicio") => match ler_args_ajudante(it, INICIO_FORCA_S) {
            Ok(a) => std::process::exit(ajudante_inicio(a)),
            Err(e) => {
                eprintln!("erro: {e}");
                std::process::exit(1);
            }
        },
        _ => {
            eprintln!("uso: proto-sistema servico | servico-inicio | ajudante [--saida <pasta>] [--segundos 360] [--so-capturar] | ajudante-inicio [--saida <pasta>] [--segundos 600]");
            std::process::exit(1);
        }
    }
}
