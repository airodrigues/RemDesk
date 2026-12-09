//! Ponte JNI do agente RemDesk.
//!
//! PROVISÓRIO (Tarefa 3 do plano da fase 1): estas funções `spike*` existem só
//! para validar no aparelho real os riscos R3, R4 e R8 do design. Elas são
//! substituídas pela ponte definitiva na Tarefa 8.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::OnceLock;

use axum::extract::ConnectInfo;
use axum::routing::get;
use axum::Router;
use jni::errors::ThrowRuntimeExAndDefault;
use jni::objects::{JClass, JString};
use jni::sys::{jboolean, jint};
use jni::{Env, EnvUnowned};
use remdesk_agent::{send_magic_packet, MacAddr, PingProbe, Probe, WolRoute};
use tokio::runtime::Runtime;

fn runtime() -> &'static Runtime {
    static RT: OnceLock<Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("não foi possível criar o runtime")
    })
}

type JniResult<T> = jni::errors::Result<T>;

/// Roda `f` com acesso ao ambiente Java e devolve o texto dela para o Kotlin.
/// Erros e pânicos viram exceção no lado Java em vez de derrubar o app.
fn reply<'local>(
    mut env: EnvUnowned<'local>,
    f: impl FnOnce(&mut Env<'local>) -> JniResult<String>,
) -> JString<'local> {
    env.with_env(|env| -> JniResult<_> {
        let message = f(env)?;
        env.new_string(message)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

async fn hello(ConnectInfo(peer): ConnectInfo<SocketAddr>) -> String {
    format!("RemDesk (teste). Você chegou de {}\n", peer.ip().to_canonical())
}

/// Sobe um servidor mínimo. Tenta `[::]` (que no Android também atende IPv4) e,
/// se não der, `0.0.0.0`.
async fn serve(port: u16) -> Result<String, String> {
    let listener = match tokio::net::TcpListener::bind(("::", port)).await {
        Ok(l) => l,
        Err(_) => tokio::net::TcpListener::bind((Ipv4Addr::UNSPECIFIED, port))
            .await
            .map_err(|e| format!("não foi possível abrir a porta {port}: {e}"))?,
    };
    let bound = listener.local_addr().map_err(|e| e.to_string())?;
    let app = Router::new().route("/", get(hello));
    tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await;
    });
    Ok(format!("escutando em {bound}"))
}

/// Devolve a descrição de onde está escutando, ou `ERRO: ...`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_remdesk_agent_NativeAgent_spikeServe<'local>(
    env: EnvUnowned<'local>,
    _class: JClass<'local>,
    port: jint,
) -> JString<'local> {
    reply(env, |_| {
        let result = match u16::try_from(port) {
            Ok(port) => runtime().block_on(serve(port)),
            Err(_) => Err(format!("porta inválida: {port}")),
        };
        Ok(result.unwrap_or_else(|e| format!("ERRO: {e}")))
    })
}

fn wake(mac: &str, bind_ip: &str, broadcast: &str) -> Result<(), String> {
    let mac: MacAddr = mac.parse().map_err(|e| format!("{e}"))?;
    let bind_ip = match bind_ip.trim() {
        "" => None,
        ip => Some(
            ip.parse::<Ipv4Addr>()
                .map_err(|e| format!("IP local inválido: {e}"))?,
        ),
    };
    let broadcast: Ipv4Addr = broadcast
        .trim()
        .parse()
        .map_err(|e| format!("endereço de difusão inválido: {e}"))?;
    let route = WolRoute { bind_ip, broadcast };
    runtime()
        .block_on(send_magic_packet(mac, &route))
        .map_err(|e| format!("falha ao enviar: {e}"))
}

/// Envia o pacote mágico. Devolve texto vazio se deu certo, ou a mensagem de erro.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_remdesk_agent_NativeAgent_spikeWake<'local>(
    env: EnvUnowned<'local>,
    _class: JClass<'local>,
    mac: JString<'local>,
    bind_ip: JString<'local>,
    broadcast: JString<'local>,
) -> JString<'local> {
    reply(env, |env| {
        let mac = mac.try_to_string(env)?;
        let bind_ip = bind_ip.try_to_string(env)?;
        let broadcast = broadcast.try_to_string(env)?;
        Ok(wake(&mac, &bind_ip, &broadcast).err().unwrap_or_default())
    })
}

/// Faz um ping. Devolve verdadeiro se a máquina respondeu.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_remdesk_agent_NativeAgent_spikePing<'local>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    ip: JString<'local>,
) -> jboolean {
    env.with_env(|env| -> JniResult<_> {
        let ip = ip.try_to_string(env)?;
        Ok(match ip.trim().parse::<Ipv4Addr>() {
            Ok(ip) => runtime().block_on(PingProbe.is_up(ip)),
            Err(_) => false,
        })
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}
