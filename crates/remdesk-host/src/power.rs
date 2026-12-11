//! Energia: enquanto alguém está conectado, o Windows não suspende nem apaga a tela.
//! Não muda nenhuma configuração de energia; ao desconectar, tudo volta ao que era.

use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Power::{
    PowerClearRequest, PowerCreateRequest, PowerRequestDisplayRequired, PowerRequestSystemRequired,
    PowerSetRequest,
};
use windows::Win32::System::Threading::{
    POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0,
};

use crate::inject::{send, Ev};

/// Pedido de "sistema e tela acordados", que dura enquanto o valor existir.
pub struct Awake(HANDLE);

// SAFETY: o pedido é um identificador do Windows que não depende da thread.
unsafe impl Send for Awake {}
unsafe impl Sync for Awake {}

impl Awake {
    pub fn new() -> Result<Awake, String> {
        let mut text: Vec<u16> = "RemDesk: alguém está conectado"
            .encode_utf16()
            .chain([0])
            .collect();
        let reason = REASON_CONTEXT {
            Version: 0, // POWER_REQUEST_CONTEXT_VERSION
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            Reason: REASON_CONTEXT_0 {
                SimpleReasonString: PWSTR(text.as_mut_ptr()),
            },
        };
        // SAFETY: o texto vive até o fim da chamada; o identificador é fechado no `drop`.
        unsafe {
            let h = PowerCreateRequest(&reason).map_err(|e| e.to_string())?;
            let a = Awake(h);
            PowerSetRequest(a.0, PowerRequestSystemRequired).map_err(|e| e.to_string())?;
            PowerSetRequest(a.0, PowerRequestDisplayRequired).map_err(|e| e.to_string())?;
            Ok(a)
        }
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        // SAFETY: identificador criado em `new`.
        unsafe {
            let _ = PowerClearRequest(self.0, PowerRequestDisplayRequired);
            let _ = PowerClearRequest(self.0, PowerRequestSystemRequired);
            let _ = CloseHandle(self.0);
        }
    }
}

/// Acorda monitores dormindo: o ponteiro anda 1 ponto e volta (decisão do dono no R8).
pub fn wake_display() -> (u32, u32) {
    send(&[
        Ev::MouseRel { dx: 1, dy: 0 },
        Ev::MouseRel { dx: -1, dy: 0 },
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn o_pedido_de_ficar_acordado_e_criado_e_devolvido() {
        let a = Awake::new().expect("o Windows aceita o pedido");
        drop(a);
    }
}
