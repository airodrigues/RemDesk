//! Um relógio só para todas as medições: o contador de alta resolução do
//! Windows (QPC). O `LastPresentTime` da captura usa a mesma base.

use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

fn frequencia() -> i64 {
    static F: OnceLock<i64> = OnceLock::new();
    *F.get_or_init(|| {
        let mut f = 0i64;
        unsafe { QueryPerformanceFrequency(&mut f).expect("QPC") };
        f
    })
}

/// Contador bruto.
pub fn qpc() -> i64 {
    let mut t = 0i64;
    unsafe { QueryPerformanceCounter(&mut t).expect("QPC") };
    t
}

/// Converte um valor bruto do contador em microssegundos.
pub fn qpc_para_us(t: i64) -> i64 {
    (t as i128 * 1_000_000 / frequencia() as i128) as i64
}

/// Agora, em microssegundos do contador.
pub fn agora_us() -> i64 {
    qpc_para_us(qpc())
}

/// Hora do sistema (milissegundos desde 1970) correspondente a um instante
/// do contador. A correspondência é fixada na primeira chamada.
pub fn epoca_ms_de(us: i64) -> f64 {
    static BASE: OnceLock<(i64, f64)> = OnceLock::new();
    let (base_us, base_ms) = *BASE.get_or_init(|| {
        let agora = agora_us();
        let ms = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs_f64() * 1000.0;
        (agora, ms)
    });
    base_ms + (us - base_us) as f64 / 1000.0
}
