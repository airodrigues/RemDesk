//! Ponte JNI do agente RemDesk: as funções nativas que o app Android chama.
//!
//! Cada função aqui só converte textos entre Java e Rust; o trabalho está em
//! [`runner`], que não depende de JNI e é testado no PC. Os nomes e as
//! assinaturas precisam bater com `NativeAgent.kt`.

pub mod runner;

use jni::errors::ThrowRuntimeExAndDefault;
use jni::objects::{JClass, JString};
use jni::{Env, EnvUnowned};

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

/// Texto vazio quando deu certo; senão, a mensagem de erro.
fn error_text(result: Result<(), String>) -> String {
    result.err().unwrap_or_default()
}

/// Inicia o núcleo (parando o anterior, se houver). Devolve texto vazio se
/// deu certo, ou a mensagem de erro.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_remdesk_agent_NativeAgent_start<'local>(
    env: EnvUnowned<'local>,
    _class: JClass<'local>,
    config_json: JString<'local>,
) -> JString<'local> {
    reply(env, |env| {
        let config_json = config_json.try_to_string(env)?;
        Ok(error_text(runner::start(&config_json)))
    })
}

/// Para o núcleo e só volta com a porta liberada.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_remdesk_agent_NativeAgent_stop<'local>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
) {
    env.with_env(|_| -> JniResult<_> {
        runner::stop();
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// O JSON de estado do agente, ou texto vazio com o núcleo parado.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_remdesk_agent_NativeAgent_statusJson<'local>(
    env: EnvUnowned<'local>,
    _class: JClass<'local>,
) -> JString<'local> {
    reply(env, |_| Ok(runner::status_json()))
}

/// Pede para ligar a máquina `id`. Devolve texto vazio se o pacote saiu, ou
/// a mensagem de erro.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_remdesk_agent_NativeAgent_wake<'local>(
    env: EnvUnowned<'local>,
    _class: JClass<'local>,
    id: JString<'local>,
) -> JString<'local> {
    reply(env, |env| {
        let id = id.try_to_string(env)?;
        Ok(error_text(runner::wake(&id)))
    })
}
