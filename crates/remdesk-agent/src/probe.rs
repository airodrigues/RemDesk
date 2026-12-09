//! Sonda: descobre se uma máquina está ligada.

use std::net::Ipv4Addr;
use std::process::Stdio;
use std::time::Duration;

use tokio::process::Command;

/// Limite total de uma sonda, incluindo o tempo de iniciar o processo.
const PROBE_DEADLINE: Duration = Duration::from_secs(3);

/// Forma de perguntar se uma máquina está no ar.
///
/// É uma abstração porque a técnica muda: hoje é ping; na fase 2 o próprio
/// programa do desktop avisará que está ligado.
#[async_trait::async_trait]
pub trait Probe: Send + Sync {
    /// Devolve `true` se a máquina respondeu.
    async fn is_up(&self, ip: Ipv4Addr) -> bool;
}

/// Qual programa `ping` está disponível, já que os argumentos mudam.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PingFlavor {
    Windows,
    Android,
    Unix,
}

impl PingFlavor {
    /// O sabor do sistema em que este código foi compilado.
    pub fn current() -> Self {
        if cfg!(target_os = "windows") {
            PingFlavor::Windows
        } else if cfg!(target_os = "android") {
            PingFlavor::Android
        } else {
            PingFlavor::Unix
        }
    }
}

/// Programa e argumentos para um único ping com espera de 1 segundo.
pub fn ping_command(flavor: PingFlavor, ip: Ipv4Addr) -> (&'static str, Vec<String>) {
    let ip = ip.to_string();
    let (program, args): (&'static str, [&str; 4]) = match flavor {
        PingFlavor::Windows => ("ping", ["-n", "1", "-w", "1000"]),
        PingFlavor::Android => ("/system/bin/ping", ["-c", "1", "-W", "1"]),
        PingFlavor::Unix => ("ping", ["-c", "1", "-W", "1"]),
    };
    let mut args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    args.push(ip);
    (program, args)
}

/// Interpreta o resultado do `ping`.
///
/// No Windows o código de saída não basta: "host de destino inacessível" sai
/// com código 0. Uma resposta de verdade sempre traz `TTL=`.
pub fn ping_succeeded(flavor: PingFlavor, exit_ok: bool, stdout: &str) -> bool {
    match flavor {
        PingFlavor::Windows => exit_ok && stdout.contains("TTL="),
        PingFlavor::Android | PingFlavor::Unix => exit_ok,
    }
}

/// Sonda que executa o `ping` do sistema. Não exige privilégios.
pub struct PingProbe;

#[async_trait::async_trait]
impl Probe for PingProbe {
    async fn is_up(&self, ip: Ipv4Addr) -> bool {
        let flavor = PingFlavor::current();
        let (program, args) = ping_command(flavor, ip);
        let mut command = Command::new(program);
        command
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            // CREATE_NO_WINDOW: não pisca uma janela de console a cada sonda.
            command.creation_flags(0x0800_0000);
        }
        match tokio::time::timeout(PROBE_DEADLINE, command.output()).await {
            Ok(Ok(output)) => ping_succeeded(
                flavor,
                output.status.success(),
                &String::from_utf8_lossy(&output.stdout),
            ),
            // Não conseguiu executar, ou estourou o limite: conta como sem resposta.
            Ok(Err(_)) | Err(_) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;
    use std::time::Duration;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn comando_por_sistema() {
        let ip: Ipv4Addr = "192.0.2.10".parse().unwrap();
        assert_eq!(
            ping_command(PingFlavor::Windows, ip),
            ("ping", args(&["-n", "1", "-w", "1000", "192.0.2.10"]))
        );
        assert_eq!(
            ping_command(PingFlavor::Android, ip),
            ("/system/bin/ping", args(&["-c", "1", "-W", "1", "192.0.2.10"]))
        );
        assert_eq!(
            ping_command(PingFlavor::Unix, ip),
            ("ping", args(&["-c", "1", "-W", "1", "192.0.2.10"]))
        );
    }

    #[test]
    fn windows_exige_ttl_na_saida() {
        // No Windows, "host de destino inacessível" sai com código 0.
        assert!(!ping_succeeded(
            PingFlavor::Windows,
            true,
            "Resposta de 192.0.2.1: Host de destino inacessivel."
        ));
        assert!(ping_succeeded(
            PingFlavor::Windows,
            true,
            "Resposta de 192.0.2.10: bytes=32 tempo<1ms TTL=128"
        ));
        assert!(!ping_succeeded(PingFlavor::Windows, false, "TTL=128"));
    }

    #[test]
    fn unix_e_android_confiam_no_codigo_de_saida() {
        assert!(ping_succeeded(PingFlavor::Unix, true, ""));
        assert!(!ping_succeeded(PingFlavor::Android, false, ""));
    }

    #[tokio::test]
    async fn loopback_responde() {
        assert!(PingProbe.is_up(Ipv4Addr::LOCALHOST).await);
    }

    #[tokio::test]
    async fn endereco_de_documentacao_nao_responde() {
        let t = std::time::Instant::now();
        assert!(!PingProbe.is_up("192.0.2.1".parse().unwrap()).await);
        assert!(t.elapsed() < Duration::from_secs(4));
    }
}
