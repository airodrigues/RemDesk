//! Som do desktop: captura em loopback (WASAPI) do que sai no dispositivo de
//! saída padrão, convertido para PCM 48 kHz, estéreo, 16 bits.

/// Formato que o Windows entrega.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fmt {
    pub rate: u32,
    pub channels: u16,
    pub float: bool,
    pub bits: u16,
}

/// Taxa de saída.
pub const OUT_RATE: u32 = 48_000;

/// Converte um trecho no formato `fmt` para PCM 48 kHz estéreo 16 bits
/// (little-endian). Mono vira os dois canais iguais; mais de 2 canais ficam
/// só com os dois primeiros. Reamostragem linear quando a taxa difere.
pub fn to_pcm16_stereo_48k(input: &[u8], fmt: &Fmt) -> Vec<u8> {
    let ch = fmt.channels.max(1) as usize;
    let bytes = (fmt.bits / 8).max(1) as usize;
    let frame = ch * bytes;
    let frames = input.len() / frame;
    if frames == 0 {
        return Vec::new();
    }
    // amostra (canal c do quadro i) como f32 em -1..1
    let sample = |i: usize, c: usize| -> f32 {
        let o = i * frame + c.min(ch - 1) * bytes;
        let b = &input[o..o + bytes];
        match (fmt.float, bytes) {
            (true, 4) => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            (true, 8) => {
                f64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]) as f32
            }
            (_, 2) => i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0,
            (_, 3) => (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0,
            (_, 4) => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0,
            _ => 0.0,
        }
    };
    let to16 = |x: f32| -> [u8; 2] {
        let v = (x.clamp(-1.0, 1.0) * 32767.0) as i16;
        v.to_le_bytes()
    };
    // já está no formato de saída: copia
    if !fmt.float && bytes == 2 && ch == 2 && fmt.rate == OUT_RATE {
        return input[..frames * frame].to_vec();
    }
    let out_frames = if fmt.rate == OUT_RATE || fmt.rate == 0 {
        frames
    } else {
        ((frames as u64 * OUT_RATE as u64 + fmt.rate as u64 / 2) / fmt.rate as u64) as usize
    }
    .max(1);
    let step = if out_frames > 1 {
        (frames - 1) as f64 / (out_frames - 1) as f64
    } else {
        0.0
    };
    let mut out = Vec::with_capacity(out_frames * 4);
    for j in 0..out_frames {
        let pos = j as f64 * step;
        let i = pos.floor() as usize;
        let t = (pos - i as f64) as f32;
        let n = (i + 1).min(frames - 1);
        for c in 0..2 {
            let x = sample(i, c) * (1.0 - t) + sample(n, c) * t;
            out.extend_from_slice(&to16(x));
        }
    }
    out
}

/// Captura em loopback do dispositivo de saída padrão.
pub struct Capture {
    client: windows::Win32::Media::Audio::IAudioClient,
    capture: windows::Win32::Media::Audio::IAudioCaptureClient,
    fmt: Fmt,
}

// SAFETY: as interfaces são usadas só pela thread que criou a captura
// (`Capture` é criada e usada dentro da mesma thread de áudio).
unsafe impl Send for Capture {}

impl Capture {
    /// Abre o dispositivo de saída padrão em loopback e começa a captar.
    pub fn start() -> Result<Capture, String> {
        use windows::Win32::Media::Audio::*;
        use windows::Win32::System::Com::*;
        // SAFETY: chamadas COM na thread atual; o formato devolvido pelo
        // Windows é lido e liberado com CoTaskMemFree.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|e| format!("som: enumerador: {e}"))?;
            let dev = en
                .GetDefaultAudioEndpoint(eRender, eConsole)
                .map_err(|e| format!("som: sem saída de som padrão: {e}"))?;
            let client: IAudioClient = dev
                .Activate(CLSCTX_ALL, None)
                .map_err(|e| format!("som: ativar: {e}"))?;
            let pf = client
                .GetMixFormat()
                .map_err(|e| format!("som: formato: {e}"))?;
            let wf = *pf;
            let float = match wf.wFormatTag {
                3 => true,
                0xFFFE => {
                    let ext = *(pf as *const WAVEFORMATEXTENSIBLE);
                    let sub = ext.SubFormat;
                    sub.data1 == 3
                }
                _ => false,
            };
            let fmt = Fmt {
                rate: wf.nSamplesPerSec,
                channels: wf.nChannels,
                float,
                bits: wf.wBitsPerSample,
            };
            let r = client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                2_000_000, // 200 ms de reserva no Windows
                0,
                pf,
                None,
            );
            CoTaskMemFree(Some(pf as *const _));
            r.map_err(|e| format!("som: iniciar: {e}"))?;
            let capture: IAudioCaptureClient = client
                .GetService()
                .map_err(|e| format!("som: captura: {e}"))?;
            client.Start().map_err(|e| format!("som: começar: {e}"))?;
            Ok(Capture {
                client,
                capture,
                fmt,
            })
        }
    }

    pub fn format(&self) -> Fmt {
        self.fmt
    }

    /// Próximo pacote do Windows, convertido: (instante da captura em µs no
    /// relógio comum, PCM 48 kHz estéreo 16 bits). `None` se nada chegou em
    /// `timeout_ms` (desktop em silêncio: o loopback não entrega nada).
    pub fn next_block(&mut self, timeout_ms: u32) -> Result<Option<(u64, Vec<u8>)>, String> {
        use windows::Win32::Media::Audio::AUDCLNT_BUFFERFLAGS_SILENT;
        let fim = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms as u64);
        loop {
            // SAFETY: interfaces válidas desta thread.
            let n = unsafe { self.capture.GetNextPacketSize() }
                .map_err(|e| format!("som: pacote: {e}"))?;
            if n > 0 {
                break;
            }
            if std::time::Instant::now() >= fim {
                return Ok(None);
            }
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
        let mut data: *mut u8 = std::ptr::null_mut();
        let (mut frames, mut flags, mut qpc) = (0u32, 0u32, 0u64);
        // SAFETY: o Windows preenche os ponteiros; o trecho só é lido antes de
        // ReleaseBuffer.
        unsafe {
            self.capture
                .GetBuffer(&mut data, &mut frames, &mut flags, None, Some(&mut qpc))
                .map_err(|e| format!("som: ler: {e}"))?;
            let frame = (self.fmt.channels.max(1) as usize) * ((self.fmt.bits / 8).max(1) as usize);
            let len = frames as usize * frame;
            let pcm = if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                to_pcm16_stereo_48k(&vec![0u8; len], &self.fmt)
            } else {
                to_pcm16_stereo_48k(std::slice::from_raw_parts(data, len), &self.fmt)
            };
            let _ = self.capture.ReleaseBuffer(frames);
            // a posição vem em unidades de 100 ns do mesmo contador do relógio comum
            let us = if qpc > 0 {
                qpc / 10
            } else {
                crate::server::now_us()
            };
            Ok(Some((us, pcm)))
        }
    }
}

struct StopOnDrop(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Liga a captura numa thread própria; cada bloco vai para `sink` já como quadro tipo 5.
/// Se o dispositivo de saída mudar (fone conectado), a captura é aberta de novo. Para quando
/// o valor devolvido é largado.
pub fn spawn(sink: Box<dyn Fn(Vec<u8>) + Send>) -> Box<dyn Send> {
    use std::sync::atomic::{AtomicBool, Ordering};
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let s2 = stop.clone();
    let _ = std::thread::Builder::new()
        .name("som".into())
        .spawn(move || {
            crate::log("som: ligado");
            let mut falhou = false;
            while !s2.load(Ordering::Relaxed) {
                let mut cap = match Capture::start() {
                    Ok(c) => {
                        if falhou {
                            crate::log("som: captura de volta");
                        }
                        falhou = false;
                        c
                    }
                    Err(e) => {
                        if !falhou {
                            crate::log(&e);
                        }
                        falhou = true;
                        for _ in 0..10 {
                            if s2.load(Ordering::Relaxed) {
                                break;
                            }
                            std::thread::sleep(std::time::Duration::from_millis(100));
                        }
                        continue;
                    }
                };
                while !s2.load(Ordering::Relaxed) {
                    match cap.next_block(50) {
                        Ok(Some((us, pcm))) => {
                            sink(remdesk_host_core::proto::audio_frame(us, &pcm))
                        }
                        Ok(None) => {}
                        Err(e) => {
                            // o dispositivo mudou ou sumiu: abre de novo
                            crate::log(&e);
                            falhou = true;
                            break;
                        }
                    }
                }
            }
            crate::log("som: desligado");
        });
    Box::new(StopOnDrop(stop))
}

impl Drop for Capture {
    fn drop(&mut self) {
        // SAFETY: interface válida.
        let _ = unsafe { self.client.Stop() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seno_f32(rate: u32, ch: u16, frames: usize, amp: f32) -> Vec<u8> {
        let mut v = Vec::new();
        for i in 0..frames {
            let s = amp * (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / rate as f32).sin();
            for _ in 0..ch {
                v.extend_from_slice(&s.to_le_bytes());
            }
        }
        v
    }

    fn pico(pcm: &[u8]) -> i16 {
        pcm.as_chunks::<2>()
            .0
            .iter()
            .map(|c| i16::from_le_bytes(*c).saturating_abs())
            .max()
            .unwrap_or(0)
    }

    #[test]
    fn conversao_float_44k_mono_vira_48k_estereo() {
        let fmt = Fmt {
            rate: 44_100,
            channels: 1,
            float: true,
            bits: 32,
        };
        let entrada = seno_f32(44_100, 1, 441, 0.5); // 10 ms
        let saida = to_pcm16_stereo_48k(&entrada, &fmt);
        // 10 ms a 48 kHz = 480 quadros de 4 bytes (±1 quadro pela reamostragem)
        let quadros = saida.len() / 4;
        assert!((479..=481).contains(&quadros), "{quadros} quadros");
        assert_eq!(saida.len() % 4, 0);
        let esperado = (0.5 * 32767.0) as i32;
        let p = pico(&saida) as i32;
        assert!(
            (p - esperado).abs() <= esperado / 100,
            "pico {p}, esperado {esperado}"
        );
        // os dois canais iguais
        for q in saida.as_chunks::<4>().0 {
            assert_eq!(q[0..2], q[2..4]);
        }
    }

    #[test]
    fn int16_48k_estereo_passa_igual() {
        let fmt = Fmt {
            rate: 48_000,
            channels: 2,
            float: false,
            bits: 16,
        };
        let entrada: Vec<u8> = (0..1920u32).map(|i| (i * 7 % 251) as u8).collect();
        assert_eq!(to_pcm16_stereo_48k(&entrada, &fmt), entrada);
    }

    #[test]
    fn mais_de_dois_canais_ficam_com_os_dois_primeiros() {
        let fmt = Fmt {
            rate: 48_000,
            channels: 6,
            float: true,
            bits: 32,
        };
        let mut entrada = Vec::new();
        for c in 0..6 {
            entrada.extend_from_slice(&(c as f32 / 10.0).to_le_bytes());
        }
        let saida = to_pcm16_stereo_48k(&entrada, &fmt);
        assert_eq!(saida.len(), 4);
        assert_eq!(i16::from_le_bytes([saida[0], saida[1]]), 0);
        assert_eq!(
            i16::from_le_bytes([saida[2], saida[3]]),
            (0.1f32 * 32767.0) as i16
        );
    }

    #[test]
    fn float_fora_da_faixa_satura_sem_virar() {
        let fmt = Fmt {
            rate: 48_000,
            channels: 2,
            float: true,
            bits: 32,
        };
        let mut entrada = Vec::new();
        entrada.extend_from_slice(&1.7f32.to_le_bytes());
        entrada.extend_from_slice(&(-3.0f32).to_le_bytes());
        let saida = to_pcm16_stereo_48k(&entrada, &fmt);
        assert_eq!(i16::from_le_bytes([saida[0], saida[1]]), 32767);
        assert_eq!(i16::from_le_bytes([saida[2], saida[3]]), -32767);
    }
}
