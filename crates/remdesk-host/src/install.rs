//! `remdesk install` e `remdesk uninstall`: o serviço do Windows (rodados como administrador).
//!
//! Instalar copia o programa para `C:\Program Files\RemDesk\` (pasta em que só administradores
//! escrevem: o serviço roda com a conta do sistema e nunca pode executar um arquivo que outra
//! conta consiga trocar), cria `C:\ProgramData\RemDesk\` legível só pelo sistema e pelos
//! administradores, grava a configuração com o nome e o login lidos do Tailscale (mostrados
//! para o dono confirmar), copia o resumo da senha do programa comum se ele existir, e cria o
//! serviço com início automático e reinício se cair. Sem regra de firewall (ajuste 6 do G9.3).
//! Reinstalar troca só o programa e mantém a configuração, a senha e o certificado.

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use remdesk_host_core::config::HostConfig;
use windows_service::service::{
    ServiceAccess, ServiceAction, ServiceActionType, ServiceErrorControl, ServiceFailureActions,
    ServiceFailureResetPeriod, ServiceInfo, ServiceStartType, ServiceState, ServiceType,
};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};

use crate::service::SERVICE_NAME;

const PASSWORD_FILE: &str = "senha.txt";

/// O nome da máquina e o login do dono, lidos do `tailscale status --json`.
pub fn identity_from_status(json: &str) -> Result<(String, String), String> {
    let v: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("resposta do Tailscale ilegível: {e}"))?;
    if v["BackendState"].as_str() != Some("Running") {
        return Err("o Tailscale deste desktop não está conectado".into());
    }
    let name = v["Self"]["DNSName"]
        .as_str()
        .map(|s| s.trim_end_matches('.').to_string())
        .filter(|s| !s.is_empty())
        .ok_or("o Tailscale não informou o nome desta máquina")?;
    let uid = v["Self"]["UserID"]
        .as_u64()
        .ok_or("o Tailscale não informou o dono desta máquina")?;
    let login = v["User"][uid.to_string()]["LoginName"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("o Tailscale não informou o login do dono")?
        .to_string();
    Ok((name, login))
}

/// O texto da configuração do serviço.
pub fn config_json(name: &str, login: &str) -> Result<String, String> {
    let text = serde_json::json!({ "name": name, "owner_login": login }).to_string();
    // a mesma conferência que o serviço faz ao ler
    HostConfig::from_json(&text).map_err(|e| format!("configuração inválida: {e:?}"))?;
    Ok(text)
}

fn program_files() -> PathBuf {
    PathBuf::from(std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into()))
        .join("RemDesk")
}

fn program_data() -> PathBuf {
    PathBuf::from(std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".into()))
        .join("RemDesk")
}

fn is_admin() -> bool {
    use windows::Win32::UI::Shell::IsUserAnAdmin;
    // SAFETY: sem argumentos; só consulta o token deste processo.
    unsafe { IsUserAnAdmin() }.as_bool()
}

fn ask_yes(question: &str) -> bool {
    // linha inteira: a pergunta aparece mesmo com a saída passando por outro programa
    println!("{question} Digite s e Enter para sim, n para não:");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).is_ok()
        && matches!(line.trim().to_lowercase().as_str(), "s" | "sim")
}

fn manager() -> Result<ServiceManager, String> {
    ServiceManager::local_computer(
        None::<&str>,
        ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
    )
    .map_err(|e| format!("não consegui abrir o gerenciador de serviços: {e}"))
}

/// Para o serviço, se existir e estiver rodando, e espera até 30 s.
fn stop_if_running(m: &ServiceManager) -> Result<bool, String> {
    let Ok(s) = m.open_service(
        SERVICE_NAME,
        ServiceAccess::QUERY_STATUS | ServiceAccess::STOP,
    ) else {
        return Ok(false);
    };
    let st = s.query_status().map_err(|e| e.to_string())?;
    if st.current_state != ServiceState::Stopped {
        println!("Parando o serviço…");
        let _ = s.stop();
        let t0 = Instant::now();
        while s.query_status().map_err(|e| e.to_string())?.current_state != ServiceState::Stopped {
            if t0.elapsed() > Duration::from_secs(30) {
                return Err("o serviço não parou em 30 s".into());
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }
    Ok(true)
}

/// Pasta só do sistema e dos administradores, sem herdar permissões da pasta de cima.
fn lock_down(dir: &Path) -> Result<(), String> {
    let out = std::process::Command::new("icacls")
        .arg(dir)
        .args([
            "/inheritance:r",
            "/grant:r",
            "*S-1-5-18:(OI)(CI)F",
            "*S-1-5-32-544:(OI)(CI)F",
        ])
        .output()
        .map_err(|e| format!("não consegui rodar o icacls: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "o icacls recusou as permissões de {}: {}",
            dir.display(),
            String::from_utf8_lossy(&out.stdout).trim()
        ));
    }
    Ok(())
}

pub fn install() -> Result<(), String> {
    if !is_admin() {
        return Err("rode como administrador".into());
    }
    let status = std::process::Command::new(crate::tailscale::TAILSCALE_EXE)
        .args(["status", "--json"])
        .output()
        .map_err(|e| format!("não consegui rodar o Tailscale: {e}"))?;
    let (name, login) = identity_from_status(&String::from_utf8_lossy(&status.stdout))?;

    let m = manager()?;
    let existed = m
        .open_service(SERVICE_NAME, ServiceAccess::QUERY_STATUS)
        .is_ok();
    let data = program_data();
    let cfg = data.join("config.json");
    // a pergunta vem antes de qualquer mudança
    let new_config = if existed && cfg.exists() {
        None
    } else {
        println!("Máquina: {name}");
        println!("Dono (login do Tailscale): {login}");
        if !ask_yes("Confirma esse dono?") {
            return Err("instalação cancelada; nada foi mudado".into());
        }
        Some(config_json(&name, &login)?)
    };
    stop_if_running(&m)?;

    // o programa
    let bin_dir = program_files();
    std::fs::create_dir_all(&bin_dir)
        .map_err(|e| format!("não consegui criar {}: {e}", bin_dir.display()))?;
    let exe = bin_dir.join("remdesk.exe");
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    std::fs::copy(&me, &exe).map_err(|e| format!("não consegui copiar o programa: {e}"))?;
    println!("Programa copiado para {}", exe.display());

    // os dados. Numa instalação nova a pasta é recriada do zero: qualquer conta do Windows pode
    // criar uma pasta em C:\ProgramData, deixar nela uma configuração ou uma senha e continuar
    // dona dela (seção 10). Só a reinstalação, com o serviço já instalado, mantém o que há.
    if !existed && data.exists() {
        std::fs::remove_dir_all(&data)
            .map_err(|e| format!("não consegui apagar a pasta antiga {}: {e}", data.display()))?;
        println!("Pasta antiga apagada: {}", data.display());
    }
    std::fs::create_dir_all(&data)
        .map_err(|e| format!("não consegui criar {}: {e}", data.display()))?;
    lock_down(&data)?;
    match new_config {
        Some(text) => std::fs::write(&cfg, text)
            .map_err(|e| format!("não consegui gravar {}: {e}", cfg.display()))?,
        None => println!("Configuração mantida ({}).", cfg.display()),
    }
    let pw = data.join(PASSWORD_FILE);
    if pw.exists() {
        println!("Senha mantida.");
    } else {
        let user_pw = std::env::var("LOCALAPPDATA")
            .map(|d| PathBuf::from(d).join("RemDesk").join(PASSWORD_FILE))
            .ok()
            .filter(|p| p.exists());
        match user_pw {
            Some(p) => {
                std::fs::copy(&p, &pw).map_err(|e| format!("não consegui copiar a senha: {e}"))?;
                println!("A mesma senha do programa comum vale para o serviço.");
            }
            None => println!(
                "Falta a senha: rode como administrador `\"{}\" set-password --data-dir \"{}\"`.",
                exe.display(),
                data.display()
            ),
        }
    }

    // o serviço
    let info = ServiceInfo {
        name: OsString::from(SERVICE_NAME),
        display_name: OsString::from("RemDesk"),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        executable_path: exe.clone(),
        launch_arguments: vec![OsString::from("service")],
        dependencies: vec![],
        account_name: None, // LocalSystem
        account_password: None,
    };
    let access = ServiceAccess::QUERY_STATUS
        | ServiceAccess::START
        | ServiceAccess::CHANGE_CONFIG
        | ServiceAccess::QUERY_CONFIG;
    let svc = if existed {
        let s = m
            .open_service(SERVICE_NAME, access)
            .map_err(|e| format!("não consegui abrir o serviço: {e}"))?;
        s.change_config(&info)
            .map_err(|e| format!("não consegui atualizar o serviço: {e}"))?;
        s
    } else {
        m.create_service(&info, access)
            .map_err(|e| format!("não consegui criar o serviço: {e}"))?
    };
    let _ = svc.set_description("Acesso remoto RemDesk (tela, mouse e teclado pelo Tailscale)");
    let restart = |secs| ServiceAction {
        action_type: ServiceActionType::Restart,
        delay: Duration::from_secs(secs),
    };
    svc.update_failure_actions(ServiceFailureActions {
        reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(86_400)),
        reboot_msg: None,
        command: None,
        actions: Some(vec![restart(5), restart(10), restart(60)]),
    })
    .map_err(|e| format!("não consegui pôr o reinício automático: {e}"))?;
    // o serviço que para com erro (e não só o que trava) também volta
    svc.set_failure_actions_on_non_crash_failures(true)
        .map_err(|e| format!("não consegui pôr o reinício depois de erro: {e}"))?;
    let conf = svc.query_config().map_err(|e| e.to_string())?;
    println!(
        "Serviço {}: {}",
        if existed { "atualizado" } else { "criado" },
        conf.executable_path.display()
    );
    svc.start::<&str>(&[])
        .map_err(|e| format!("não consegui iniciar o serviço: {e}"))?;
    println!(
        "Serviço iniciado. Registro: {}",
        data.join("remdesk.log").display()
    );
    Ok(())
}

pub fn uninstall() -> Result<(), String> {
    if !is_admin() {
        return Err("rode como administrador".into());
    }
    let m = manager()?;
    if stop_if_running(&m)? {
        let s = m
            .open_service(SERVICE_NAME, ServiceAccess::DELETE)
            .map_err(|e| format!("não consegui abrir o serviço: {e}"))?;
        s.delete()
            .map_err(|e| format!("não consegui apagar o serviço: {e}"))?;
        drop(s);
        println!("Serviço apagado.");
    } else {
        println!("O serviço não existia.");
    }
    // o Windows libera o programa um instante depois de o processo sair
    for dir in [program_files(), program_data()] {
        let mut tries = 0;
        while dir.exists() {
            match std::fs::remove_dir_all(&dir) {
                Ok(()) => break,
                Err(e) if tries < 20 => {
                    tries += 1;
                    let _ = e;
                    std::thread::sleep(Duration::from_millis(500));
                }
                Err(e) => return Err(format!("não consegui apagar {}: {e}", dir.display())),
            }
        }
        println!("Pasta apagada: {}", dir.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATUS: &str = r#"{"BackendState":"Running",
        "Self":{"DNSName":"pc.example.ts.net.","UserID":42},
        "User":{"42":{"LoginName":"dono@example.com"},"7":{"LoginName":"outro@example.com"}}}"#;

    #[test]
    fn nome_e_dono_vem_do_tailscale() {
        assert_eq!(
            identity_from_status(STATUS).unwrap(),
            (
                "pc.example.ts.net".to_string(),
                "dono@example.com".to_string()
            )
        );
    }

    #[test]
    fn tailscale_desligado_ou_sem_dono_nao_instala() {
        let parado = STATUS.replace("\"Running\"", "\"Stopped\"");
        assert!(identity_from_status(&parado).is_err());
        let sem_dono = STATUS.replace("\"UserID\":42", "\"UserID\":99");
        assert!(identity_from_status(&sem_dono).is_err());
        assert!(identity_from_status("lixo").is_err());
    }

    #[test]
    fn configuracao_gravada_e_aceita_pelo_servico() {
        let text = config_json("pc.example.ts.net", "dono@example.com").unwrap();
        let c = HostConfig::from_json(&text).unwrap();
        assert_eq!(c.name, "pc.example.ts.net");
        assert_eq!(c.owner_login, "dono@example.com");
        assert!(!c.dev_loopback);
        assert!(config_json("", "dono@example.com").is_err());
    }
}
