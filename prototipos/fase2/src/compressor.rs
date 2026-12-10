//! Compressor H.264 da placa, pelo Media Foundation, usado direto (sem o
//! "Sink Writer", que enfileira e esconde o instante de saída).
//!
//! O compressor de hardware é assíncrono: ele avisa por eventos quando
//! aceita uma entrada (`NeedInput`) e quando tem uma saída (`HaveOutput`).
//! Uma thread própria fica nesses eventos e carimba a hora de cada saída.

use crate::{relogio, Envio, Res};
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use windows::core::{Interface, GUID, PWSTR};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_MULTITHREADED};
use windows::Win32::System::Variant::VARIANT;

pub struct Config {
    pub largura: u32,
    pub altura: u32,
    pub fps: u32,
    pub kbps: u32,
    /// Distância entre quadros completos, em quadros.
    pub gop: u32,
    /// Perfil do H.264 (100 = High, 77 = Main, 66 = Baseline).
    pub perfil: u32,
}

/// Um quadro comprimido que saiu do compressor.
pub struct Saida {
    /// O carimbo que foi posto na entrada (casa saída com entrada).
    pub tempo_amostra: i64,
    /// Instante em que os bytes ficaram na mão do programa.
    pub t_saida_us: i64,
    pub dados: Vec<u8>,
    /// O compressor marcou como quadro completo.
    pub completo: bool,
}

pub struct Compressor {
    transform: IMFTransform,
    codec: Option<ICodecAPI>,
    _gerente: IMFDXGIDeviceManager,
    creditos: Arc<AtomicI64>,
    drenado: Arc<AtomicBool>,
    erro: Arc<AtomicBool>,
    duracao: i64,
    /// Nome do compressor que o Windows escolheu.
    pub nome: String,
    /// Todos os compressores H.264 de hardware que o Windows listou.
    pub candidatos: Vec<String>,
    /// O que foi pedido ao compressor e o que ele respondeu.
    pub ajustes: Vec<String>,
    /// SPS/PPS informados no tipo de saída (pode ser vazio).
    pub cabecalho: Vec<u8>,
}

unsafe fn nome_de(ativador: &IMFActivate) -> String {
    let mut p = PWSTR::null();
    let mut n = 0u32;
    if ativador.GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut p, &mut n).is_ok() && !p.is_null() {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        s
    } else {
        "(sem nome)".into()
    }
}

fn valor(v: &VARIANT) -> String {
    unsafe {
        let d = &v.Anonymous.Anonymous;
        if d.vt.0 == 11 {
            format!("{}", if d.Anonymous.boolVal.0 != 0 { "sim" } else { "não" })
        } else {
            format!("{}", d.Anonymous.ulVal)
        }
    }
}

unsafe fn ajustar(codec: &ICodecAPI, guid: &GUID, v: VARIANT, nome: &str, quando: &str, registro: &mut Vec<String>) {
    let pedido = valor(&v);
    let r = codec.SetValue(guid, &v);
    let lido = match codec.GetValue(guid) {
        Ok(l) => valor(&l),
        Err(e) => format!("não leu ({})", e.code()),
    };
    registro.push(format!(
        "{nome} [{quando}]: pedido {pedido}; {}; lido de volta: {lido}",
        match r {
            Ok(()) => "aceito".to_string(),
            Err(e) => format!("RECUSADO ({})", e.code()),
        }
    ));
}

unsafe fn pedir_ajustes(codec: &ICodecAPI, cfg: &Config, quando: &str, registro: &mut Vec<String>) {
    ajustar(codec, &CODECAPI_AVLowLatencyMode, VARIANT::from(true), "baixa latência", quando, registro);
    ajustar(codec, &CODECAPI_AVEncMPVDefaultBPictureCount, VARIANT::from(0u32), "quadros B", quando, registro);
    ajustar(codec, &CODECAPI_AVEncCommonRateControlMode, VARIANT::from(eAVEncCommonRateControlMode_CBR.0 as u32), "controle de taxa (0 = constante)", quando, registro);
    ajustar(codec, &CODECAPI_AVEncCommonMeanBitRate, VARIANT::from(cfg.kbps * 1000), "taxa média (bits/s)", quando, registro);
    ajustar(codec, &CODECAPI_AVEncMPVGOPSize, VARIANT::from(cfg.gop), "distância entre quadros completos", quando, registro);
}

impl Compressor {
    /// Cria o compressor H.264 de hardware e inicia a thread de eventos.
    /// As saídas chegam pelo canal devolvido.
    pub fn novo(device: &ID3D11Device, cfg: &Config) -> Res<(Self, Receiver<Saida>)> {
        unsafe {
            // 1. Achar os compressores H.264 de hardware.
            let saida_info = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_H264 };
            let mut lista: *mut Option<IMFActivate> = std::ptr::null_mut();
            let mut n = 0u32;
            MFTEnumEx(MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER, None, Some(&saida_info), &mut lista, &mut n)?;
            let mut ativadores = Vec::new();
            for i in 0..n as usize {
                if let Some(a) = std::ptr::read(lista.add(i)) {
                    ativadores.push(a);
                }
            }
            if !lista.is_null() {
                CoTaskMemFree(Some(lista as _));
            }
            let candidatos: Vec<String> = ativadores.iter().map(|a| nome_de(a)).collect();
            if ativadores.is_empty() {
                return Err("o Windows não listou nenhum compressor H.264 de hardware".into());
            }
            let nome = candidatos[0].clone();
            let transform: IMFTransform = ativadores[0].ActivateObject()?;

            // 2. Destravar o modo assíncrono e pedir baixa latência.
            let atributos = transform.GetAttributes()?;
            atributos.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?;
            let _ = atributos.SetUINT32(&MF_LOW_LATENCY, 1);

            // 3. Entregar o dispositivo Direct3D (as entradas são texturas da placa).
            let mut ficha = 0u32;
            let mut gerente = None;
            MFCreateDXGIDeviceManager(&mut ficha, &mut gerente)?;
            let gerente = gerente.ok_or("sem gerente de dispositivo")?;
            gerente.ResetDevice(device, ficha)?;
            transform.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, gerente.as_raw() as usize)?;

            let mut ajustes = Vec::new();
            let codec: Option<ICodecAPI> = transform.cast().ok();
            if let Some(c) = &codec {
                pedir_ajustes(c, cfg, "antes dos tipos", &mut ajustes);
            } else {
                ajustes.push("o compressor não oferece a interface de ajustes (ICodecAPI)".into());
            }

            // 4. Tipo de saída (H.264) e depois o de entrada (NV12).
            let tamanho = ((cfg.largura as u64) << 32) | cfg.altura as u64;
            let taxa = ((cfg.fps as u64) << 32) | 1;
            let saida = MFCreateMediaType()?;
            saida.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            saida.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            saida.SetUINT32(&MF_MT_AVG_BITRATE, cfg.kbps * 1000)?;
            saida.SetUINT64(&MF_MT_FRAME_SIZE, tamanho)?;
            saida.SetUINT64(&MF_MT_FRAME_RATE, taxa)?;
            saida.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1)?;
            saida.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            saida.SetUINT32(&MF_MT_MPEG2_PROFILE, cfg.perfil)?;
            saida.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
            saida.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
            saida.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
            saida.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
            transform.SetOutputType(0, &saida, 0)?;

            let entrada = MFCreateMediaType()?;
            entrada.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            entrada.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
            entrada.SetUINT64(&MF_MT_FRAME_SIZE, tamanho)?;
            entrada.SetUINT64(&MF_MT_FRAME_RATE, taxa)?;
            entrada.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1)?;
            entrada.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            entrada.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
            entrada.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
            entrada.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
            entrada.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
            transform.SetInputType(0, &entrada, 0)?;

            if let Some(c) = &codec {
                pedir_ajustes(c, cfg, "depois dos tipos", &mut ajustes);
            }

            // SPS/PPS que o compressor informa no tipo de saída, se informar.
            let mut cabecalho = Vec::new();
            if let Ok(atual) = transform.GetOutputCurrentType(0) {
                if let Ok(tam) = atual.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER) {
                    let mut b = vec![0u8; tam as usize];
                    if atual.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut b, None).is_ok() {
                        cabecalho = b;
                    }
                }
            }

            // 5. Thread de eventos.
            let geradora: IMFMediaEventGenerator = transform.cast()?;
            let creditos = Arc::new(AtomicI64::new(0));
            let drenado = Arc::new(AtomicBool::new(false));
            let erro = Arc::new(AtomicBool::new(false));
            let (tx, rx) = channel();
            {
                let pacote = Envio((geradora, transform.clone()));
                let (creditos, drenado, erro) = (creditos.clone(), drenado.clone(), erro.clone());
                std::thread::Builder::new().name("eventos-do-compressor".into()).spawn(move || {
                    let pacote = pacote;
                    let (geradora, transform) = (&pacote.0 .0, &pacote.0 .1);
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                    laco_de_eventos(geradora, transform, &creditos, &drenado, &erro, &tx);
                })?;
            }

            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;

            let duracao = 10_000_000 / cfg.fps as i64;
            Ok((Self { transform, codec, _gerente: gerente, creditos, drenado, erro, duracao, nome, candidatos, ajustes, cabecalho }, rx))
        }
    }

    /// Quantas entradas o compressor disse que aceita agora.
    pub fn creditos(&self) -> i64 {
        self.creditos.load(Ordering::SeqCst)
    }

    pub fn falhou(&self) -> bool {
        self.erro.load(Ordering::SeqCst)
    }

    /// Entrega uma textura NV12 ao compressor. `tempo_amostra` volta na saída.
    pub fn entrar(&self, textura: &ID3D11Texture2D, tempo_amostra: i64) -> Res<()> {
        unsafe {
            let buffer = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, textura, 0, false)?;
            if let Ok(b2) = buffer.cast::<IMF2DBuffer>() {
                if let Ok(tam) = b2.GetContiguousLength() {
                    let _ = buffer.SetCurrentLength(tam);
                }
            }
            let amostra = MFCreateSample()?;
            amostra.AddBuffer(&buffer)?;
            amostra.SetSampleTime(tempo_amostra)?;
            amostra.SetSampleDuration(self.duracao)?;
            self.creditos.fetch_sub(1, Ordering::SeqCst);
            if let Err(e) = self.transform.ProcessInput(0, &amostra, 0) {
                self.creditos.fetch_add(1, Ordering::SeqCst);
                return Err(e.into());
            }
        }
        Ok(())
    }

    /// Pede que a próxima saída seja um quadro completo.
    pub fn pedir_quadro_completo(&self) -> bool {
        match &self.codec {
            Some(c) => unsafe { c.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &VARIANT::from(1u32)).is_ok() },
            None => false,
        }
    }

    /// Manda o compressor esvaziar o que tiver guardado e espera ele dizer
    /// que terminou (até `espera_ms`). Devolve se terminou.
    pub fn drenar(&self, espera_ms: u64) -> bool {
        unsafe {
            let _ = self.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
            let _ = self.transform.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0);
        }
        let fim = std::time::Instant::now() + std::time::Duration::from_millis(espera_ms);
        while std::time::Instant::now() < fim {
            if self.drenado.load(Ordering::SeqCst) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        false
    }
}

unsafe fn laco_de_eventos(geradora: &IMFMediaEventGenerator, transform: &IMFTransform, creditos: &AtomicI64, drenado: &AtomicBool, erro: &AtomicBool, tx: &Sender<Saida>) {
    let fornece = transform.GetOutputStreamInfo(0).map(|i| i.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0 as u32) != 0).unwrap_or(true);
    loop {
        let evento = match geradora.GetEvent(MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(0)) {
            Ok(e) => e,
            Err(_) => {
                erro.store(true, Ordering::SeqCst);
                return;
            }
        };
        let tipo = evento.GetType().unwrap_or(0);
        if tipo == METransformNeedInput.0 as u32 {
            creditos.fetch_add(1, Ordering::SeqCst);
        } else if tipo == METransformHaveOutput.0 as u32 {
            match pegar_saida(transform, fornece) {
                Ok(Some(s)) => {
                    if tx.send(s).is_err() {
                        return;
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    eprintln!("erro ao pegar a saída do compressor: {e}");
                    erro.store(true, Ordering::SeqCst);
                }
            }
        } else if tipo == METransformDrainComplete.0 as u32 {
            drenado.store(true, Ordering::SeqCst);
        } else if tipo == MEError.0 as u32 {
            eprintln!("o compressor avisou um erro: {:?}", evento.GetStatus());
            erro.store(true, Ordering::SeqCst);
        }
    }
}

unsafe fn pegar_saida(transform: &IMFTransform, fornece: bool) -> Res<Option<Saida>> {
    let mut saida = MFT_OUTPUT_DATA_BUFFER::default();
    if !fornece {
        let info = transform.GetOutputStreamInfo(0)?;
        let amostra = MFCreateSample()?;
        amostra.AddBuffer(&MFCreateMemoryBuffer(info.cbSize.max(1 << 20))?)?;
        saida.pSample = ManuallyDrop::new(Some(amostra));
    }
    let mut estado = 0u32;
    let r = transform.ProcessOutput(0, std::slice::from_mut(&mut saida), &mut estado);
    let amostra = ManuallyDrop::take(&mut saida.pSample);
    let _ = ManuallyDrop::take(&mut saida.pEvents);
    match r {
        Ok(()) => {}
        Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
            // O compressor quer confirmar o tipo de saída; aceita o que ele propõe.
            let tipo = transform.GetOutputAvailableType(0, 0)?;
            transform.SetOutputType(0, &tipo, 0)?;
            return Ok(None);
        }
        Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(None),
        Err(e) => return Err(e.into()),
    }
    let Some(amostra) = amostra else { return Ok(None) };
    let tempo_amostra = amostra.GetSampleTime().unwrap_or(-1);
    let completo = amostra.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0;
    let buffer = amostra.ConvertToContiguousBuffer()?;
    let mut p = std::ptr::null_mut();
    let mut tam = 0u32;
    buffer.Lock(&mut p, None, Some(&mut tam))?;
    let dados = std::slice::from_raw_parts(p, tam as usize).to_vec();
    buffer.Unlock()?;
    let t_saida_us = relogio::agora_us();
    Ok(Some(Saida { tempo_amostra, t_saida_us, dados, completo }))
}
