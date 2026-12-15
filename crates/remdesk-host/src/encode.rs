//! Compressor H.264 da placa, pelo Media Foundation (ajuste 1 do G9.3).
//!
//! A conversão BGRA → NV12 é feita na própria placa. O compressor de hardware é assíncrono:
//! uma thread própria acompanha os avisos dele ("aceito entrada", "tenho saída").

use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use windows::core::Interface;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_MULTITHREADED};
use windows::Win32::System::Variant::VARIANT;

use crate::capture::{new_texture, Frame, Gpu};
use crate::h264;

#[derive(Clone, Debug, PartialEq)]
pub struct Encoded {
    pub key: bool,
    pub capture_us: u64,
    pub data: Vec<u8>,
}

#[derive(Debug)]
pub enum EncodeError {
    /// O compressor não aceitou nem devolveu o quadro a tempo.
    Timeout,
    Windows(String),
}

impl std::fmt::Display for EncodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EncodeError::Timeout => write!(f, "o compressor não respondeu a tempo"),
            EncodeError::Windows(e) => write!(f, "{e}"),
        }
    }
}

impl From<windows::core::Error> for EncodeError {
    fn from(e: windows::core::Error) -> Self {
        EncodeError::Windows(e.to_string())
    }
}

/// O que a janela "Estatísticas" mostra do compressor.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EncoderInfo {
    pub name: String,
    /// O intervalo entre quadros completos que a placa diz usar (`None`: não disse).
    pub gop: Option<u32>,
}

pub trait VideoEncoder {
    /// Nome e intervalo de quadros completos, para as estatísticas.
    fn info(&self) -> EncoderInfo {
        EncoderInfo::default()
    }
    /// Codec (para o navegador), largura e altura; só depois do primeiro quadro completo.
    fn config(&self) -> Option<(String, u32, u32)>;
    fn set_kbps(&mut self, kbps: u32);
    fn force_keyframe(&mut self);
    /// Comprime a imagem atual da captura e espera a saída dela.
    fn encode(&mut self, frame: &Frame) -> Result<Encoded, EncodeError>;
}

/// Objetos do Media Foundation e do Direct3D aceitam chamadas de outra thread.
struct SendBox<T>(T);
// SAFETY: o Media Foundation é de linha livre (MTA) e o Direct3D tem a proteção multithread ligada.
unsafe impl<T> Send for SendBox<T> {}

const WAIT: Duration = Duration::from_millis(100);

/// Liga o Media Foundation e o COM desta thread (uma vez por processo para o primeiro).
pub fn startup() -> Result<(), EncodeError> {
    static STARTED: OnceLock<bool> = OnceLock::new();
    // SAFETY: inicialização do COM e do Media Foundation, sem ponteiros.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let ok = *STARTED.get_or_init(|| MFStartup(MF_VERSION, MFSTARTUP_FULL).is_ok());
        if !ok {
            return Err(EncodeError::Windows(
                "o Media Foundation não iniciou".into(),
            ));
        }
    }
    Ok(())
}

struct Converter {
    vctx: ID3D11VideoContext1,
    processor: ID3D11VideoProcessor,
    input: ID3D11VideoProcessorInputView,
    nv12: Vec<ID3D11Texture2D>,
    outputs: Vec<ID3D11VideoProcessorOutputView>,
    next: usize,
}

impl Converter {
    fn new(gpu: &Gpu, fps: u32) -> Result<Converter, EncodeError> {
        // SAFETY: chamadas Direct3D com objetos válidos; as vistas são criadas sobre texturas vivas.
        unsafe {
            let vdev: ID3D11VideoDevice = gpu.device.cast()?;
            let vctx: ID3D11VideoContext1 = gpu.ctx.cast()?;
            let rate = DXGI_RATIONAL {
                Numerator: fps,
                Denominator: 1,
            };
            let content = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                InputFrameRate: rate,
                InputWidth: gpu.w,
                InputHeight: gpu.h,
                OutputFrameRate: rate,
                OutputWidth: gpu.w,
                OutputHeight: gpu.h,
                Usage: D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
            };
            let en = vdev.CreateVideoProcessorEnumerator(&content)?;
            let processor = vdev.CreateVideoProcessor(&en, 0)?;
            let mut in_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                ..Default::default()
            };
            in_desc.Anonymous.Texture2D = D3D11_TEX2D_VPIV {
                MipSlice: 0,
                ArraySlice: 0,
            };
            let mut input = None;
            vdev.CreateVideoProcessorInputView(&gpu.texture, &en, &in_desc, Some(&mut input))?;
            let input = input.ok_or_else(|| EncodeError::Windows("sem vista de entrada".into()))?;
            let (mut nv12, mut outputs) = (Vec::new(), Vec::new());
            // várias texturas em rodízio: o compressor pode segurar a entrada um pouco
            for _ in 0..4 {
                let t = new_texture(&gpu.device, gpu.w, gpu.h, DXGI_FORMAT_NV12)
                    .map_err(|e| EncodeError::Windows(e.to_string()))?;
                let mut out_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                    ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                    ..Default::default()
                };
                out_desc.Anonymous.Texture2D = D3D11_TEX2D_VPOV { MipSlice: 0 };
                let mut v = None;
                vdev.CreateVideoProcessorOutputView(&t, &en, &out_desc, Some(&mut v))?;
                outputs.push(v.ok_or_else(|| EncodeError::Windows("sem vista de saída".into()))?);
                nv12.push(t);
            }
            // tela: RGB de faixa completa; vídeo: YCbCr BT.709 de faixa de vídeo
            vctx.VideoProcessorSetStreamColorSpace1(
                &processor,
                0,
                DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
            );
            vctx.VideoProcessorSetOutputColorSpace1(
                &processor,
                DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709,
            );
            vctx.VideoProcessorSetStreamFrameFormat(
                &processor,
                0,
                D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            );
            // sem "melhorias" do driver: a imagem sai como entrou
            vctx.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
            Ok(Converter {
                vctx,
                processor,
                input,
                nv12,
                outputs,
                next: 0,
            })
        }
    }

    fn convert(&mut self) -> Result<ID3D11Texture2D, EncodeError> {
        let i = self.next;
        self.next = (self.next + 1) % self.nv12.len();
        // SAFETY: a vista de entrada é clonada para o fluxo e liberada logo depois.
        unsafe {
            let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: true.into(),
                pInputSurface: ManuallyDrop::new(Some(self.input.clone())),
                ..Default::default()
            };
            let r = self.vctx.VideoProcessorBlt(
                &self.processor,
                &self.outputs[i],
                0,
                std::slice::from_ref(&stream),
            );
            ManuallyDrop::drop(&mut stream.pInputSurface);
            r?;
        }
        Ok(self.nv12[i].clone())
    }
}

struct Out {
    sample_time: i64,
    key: bool,
    data: Vec<u8>,
}

pub struct MfEncoder {
    transform: IMFTransform,
    codec_api: Option<ICodecAPI>,
    _manager: IMFDXGIDeviceManager,
    converter: Converter,
    credits: Arc<AtomicI64>,
    failed: Arc<AtomicBool>,
    rx: Receiver<Out>,
    duration: i64,
    w: u32,
    h: u32,
    codec: Option<String>,
    /// Nome do compressor que o Windows escolheu.
    pub name: String,
    /// O intervalo de quadros completos que a placa disse usar.
    gop: Option<u32>,
}

fn set(api: &ICodecAPI, key: &windows::core::GUID, v: VARIANT) -> bool {
    // SAFETY: valor e chave válidos para a interface de ajustes.
    unsafe { api.SetValue(key, &v).is_ok() }
}

unsafe fn friendly_name(a: &IMFActivate) -> String {
    let mut p = windows::core::PWSTR::null();
    let mut n = 0u32;
    if a.GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut p, &mut n)
        .is_ok()
        && !p.is_null()
    {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        s
    } else {
        "(sem nome)".into()
    }
}

impl MfEncoder {
    pub fn new(gpu: &Gpu, fps: u32, kbps: u32) -> Result<MfEncoder, EncodeError> {
        startup()?;
        let converter = Converter::new(gpu, fps)?;
        // SAFETY: sequência de configuração do Media Foundation com objetos válidos; a lista do
        // MFTEnumEx é lida dentro do tamanho devolvido e liberada.
        unsafe {
            let wanted = MFT_REGISTER_TYPE_INFO {
                guidMajorType: MFMediaType_Video,
                guidSubtype: MFVideoFormat_H264,
            };
            let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
            let mut n = 0u32;
            MFTEnumEx(
                MFT_CATEGORY_VIDEO_ENCODER,
                MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
                None,
                Some(&wanted),
                &mut list,
                &mut n,
            )?;
            let mut found = Vec::new();
            for i in 0..n as usize {
                if let Some(a) = std::ptr::read(list.add(i)) {
                    found.push(a);
                }
            }
            if !list.is_null() {
                CoTaskMemFree(Some(list as _));
            }
            let first = found.first().ok_or_else(|| {
                EncodeError::Windows("nenhum compressor H.264 de hardware".into())
            })?;
            let name = friendly_name(first);
            let transform: IMFTransform = first.ActivateObject()?;
            let attrs = transform.GetAttributes()?;
            attrs.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?;
            let _ = attrs.SetUINT32(&MF_LOW_LATENCY, 1);
            let mut token = 0u32;
            let mut manager = None;
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager =
                manager.ok_or_else(|| EncodeError::Windows("sem gerente de dispositivo".into()))?;
            manager.ResetDevice(&gpu.device, token)?;
            transform.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, manager.as_raw() as usize)?;
            let codec_api: Option<ICodecAPI> = transform.cast().ok();
            // devolve os nomes dos ajustes que a placa recusou
            let tune = |api: &ICodecAPI| -> Vec<&'static str> {
                let tries: [(&'static str, &windows::core::GUID, VARIANT); 5] = [
                    ("baixo atraso", &CODECAPI_AVLowLatencyMode, VARIANT::from(true)),
                    // o compressor da NVIDIA recusa este ajuste, mas não produz quadro B (G1)
                    (
                        "sem quadro B",
                        &CODECAPI_AVEncMPVDefaultBPictureCount,
                        VARIANT::from(0u32),
                    ),
                    (
                        "taxa constante",
                        &CODECAPI_AVEncCommonRateControlMode,
                        VARIANT::from(eAVEncCommonRateControlMode_CBR.0 as u32),
                    ),
                    (
                        "taxa média",
                        &CODECAPI_AVEncCommonMeanBitRate,
                        VARIANT::from(kbps * 1000),
                    ),
                    (
                        "intervalo de quadros completos",
                        &CODECAPI_AVEncMPVGOPSize,
                        VARIANT::from(fps * 60),
                    ),
                ];
                tries
                    .into_iter()
                    .filter(|(_, key, v)| !set(api, key, v.clone()))
                    .map(|(name, _, _)| name)
                    .collect()
            };
            if let Some(api) = &codec_api {
                tune(api);
            }
            let size = ((gpu.w as u64) << 32) | gpu.h as u64;
            let rate = ((fps as u64) << 32) | 1;
            let common =
                |t: &IMFMediaType, sub: &windows::core::GUID| -> windows::core::Result<()> {
                    t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                    t.SetGUID(&MF_MT_SUBTYPE, sub)?;
                    t.SetUINT64(&MF_MT_FRAME_SIZE, size)?;
                    t.SetUINT64(&MF_MT_FRAME_RATE, rate)?;
                    t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1)?;
                    t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                    t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
                    t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
                    t.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
                    t.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)
                };
            let out_t = MFCreateMediaType()?;
            common(&out_t, &MFVideoFormat_H264)?;
            out_t.SetUINT32(&MF_MT_AVG_BITRATE, kbps * 1000)?;
            out_t.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
            transform.SetOutputType(0, &out_t, 0)?;
            let in_t = MFCreateMediaType()?;
            common(&in_t, &MFVideoFormat_NV12)?;
            transform.SetInputType(0, &in_t, 0)?;
            let mut gop = None;
            if let Some(api) = &codec_api {
                let refused = tune(api);
                gop = api
                    .GetValue(&CODECAPI_AVEncMPVGOPSize)
                    .ok()
                    .and_then(|v| u32::try_from(&v).ok());
                crate::log(&format!(
                    "compressor {name}: ajustes recusados: {}; intervalo de quadros completos lido da placa: {}",
                    if refused.is_empty() { "nenhum".to_string() } else { refused.join(", ") },
                    gop.map_or("não informado".to_string(), |g| g.to_string())
                ));
            }

            let credits = Arc::new(AtomicI64::new(0));
            let failed = Arc::new(AtomicBool::new(false));
            let (tx, rx) = channel();
            let generator: IMFMediaEventGenerator = transform.cast()?;
            let pack = SendBox((generator, transform.clone()));
            let (c, f) = (credits.clone(), failed.clone());
            std::thread::Builder::new()
                .name("compressor".into())
                .spawn(move || {
                    let pack = pack;
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                    events(&pack.0 .0, &pack.0 .1, &c, &f, &tx);
                })
                .map_err(|e| EncodeError::Windows(e.to_string()))?;
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(MfEncoder {
                transform,
                codec_api,
                _manager: manager,
                converter,
                credits,
                failed,
                rx,
                duration: 10_000_000 / fps as i64,
                w: gpu.w,
                h: gpu.h,
                codec: None,
                name,
                gop,
            })
        }
    }

    /// A taxa que o compressor diz estar usando (kbit/s), para conferir `set_kbps`.
    pub fn kbps_now(&self) -> Option<u32> {
        let api = self.codec_api.as_ref()?;
        // SAFETY: leitura de um ajuste numérico.
        let v = unsafe { api.GetValue(&CODECAPI_AVEncCommonMeanBitRate) }.ok()?;
        u32::try_from(&v).ok().map(|b| b / 1000)
    }
}

impl Drop for MfEncoder {
    fn drop(&mut self) {
        // SAFETY: avisa o fim; a thread de eventos termina quando o compressor é liberado.
        unsafe {
            let _ = self
                .transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
            let _ = self
                .transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            let _ = self
                .transform
                .ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, 0);
            if let Ok(g) = self.transform.cast::<IMFShutdown>() {
                let _ = g.Shutdown();
            }
        }
    }
}

impl VideoEncoder for MfEncoder {
    fn info(&self) -> EncoderInfo {
        EncoderInfo {
            name: self.name.clone(),
            gop: self.gop,
        }
    }

    fn config(&self) -> Option<(String, u32, u32)> {
        self.codec.clone().map(|c| (c, self.w, self.h))
    }

    fn set_kbps(&mut self, kbps: u32) {
        if let Some(api) = &self.codec_api {
            set(
                api,
                &CODECAPI_AVEncCommonMeanBitRate,
                VARIANT::from(kbps * 1000),
            );
        }
    }

    fn force_keyframe(&mut self) {
        if let Some(api) = &self.codec_api {
            set(api, &CODECAPI_AVEncVideoForceKeyFrame, VARIANT::from(1u32));
        }
    }

    fn encode(&mut self, frame: &Frame) -> Result<Encoded, EncodeError> {
        let deadline = Instant::now() + WAIT;
        while self.credits.load(Ordering::SeqCst) <= 0 {
            if self.failed.load(Ordering::SeqCst) {
                return Err(EncodeError::Windows("o compressor avisou um erro".into()));
            }
            if Instant::now() >= deadline {
                return Err(EncodeError::Timeout);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        // descarta saídas velhas que tenham ficado para trás
        while self.rx.try_recv().is_ok() {}
        let nv12 = self.converter.convert()?;
        let sample_time = frame.capture_us as i64 * 10;
        // SAFETY: a amostra embrulha uma textura viva da placa.
        unsafe {
            let buffer = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, &nv12, 0, false)?;
            if let Ok(b2) = buffer.cast::<IMF2DBuffer>() {
                if let Ok(len) = b2.GetContiguousLength() {
                    let _ = buffer.SetCurrentLength(len);
                }
            }
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(sample_time)?;
            sample.SetSampleDuration(self.duration)?;
            self.credits.fetch_sub(1, Ordering::SeqCst);
            if let Err(e) = self.transform.ProcessInput(0, &sample, 0) {
                self.credits.fetch_add(1, Ordering::SeqCst);
                return Err(e.into());
            }
        }
        loop {
            let left = deadline
                .saturating_duration_since(Instant::now())
                .max(Duration::from_millis(20));
            match self.rx.recv_timeout(left) {
                Ok(o) if o.sample_time == sample_time => {
                    let key = o.key || h264::is_keyframe(&o.data);
                    if key && self.codec.is_none() {
                        self.codec = h264::codec_string(&o.data);
                    }
                    return Ok(Encoded {
                        key,
                        capture_us: frame.capture_us,
                        data: o.data,
                    });
                }
                Ok(_) => continue,
                Err(_) => return Err(EncodeError::Timeout),
            }
        }
    }
}

unsafe fn events(
    gen: &IMFMediaEventGenerator,
    t: &IMFTransform,
    credits: &AtomicI64,
    failed: &AtomicBool,
    tx: &Sender<Out>,
) {
    let provides = t
        .GetOutputStreamInfo(0)
        .map(|i| {
            i.dwFlags
                & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32
                    | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0 as u32)
                != 0
        })
        .unwrap_or(true);
    loop {
        let Ok(ev) = gen.GetEvent(MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(0)) else {
            return; // o compressor foi desligado
        };
        let kind = ev.GetType().unwrap_or(0);
        if kind == METransformNeedInput.0 as u32 {
            credits.fetch_add(1, Ordering::SeqCst);
        } else if kind == METransformHaveOutput.0 as u32 {
            match take_output(t, provides) {
                Ok(Some(o)) => {
                    if tx.send(o).is_err() {
                        return;
                    }
                }
                Ok(None) => {}
                Err(_) => failed.store(true, Ordering::SeqCst),
            }
        } else if kind == MEError.0 as u32 {
            failed.store(true, Ordering::SeqCst);
        }
    }
}

unsafe fn take_output(t: &IMFTransform, provides: bool) -> windows::core::Result<Option<Out>> {
    let mut buf = MFT_OUTPUT_DATA_BUFFER::default();
    if !provides {
        let info = t.GetOutputStreamInfo(0)?;
        let s = MFCreateSample()?;
        s.AddBuffer(&MFCreateMemoryBuffer(info.cbSize.max(1 << 20))?)?;
        buf.pSample = ManuallyDrop::new(Some(s));
    }
    let mut status = 0u32;
    let r = t.ProcessOutput(0, std::slice::from_mut(&mut buf), &mut status);
    let sample = ManuallyDrop::take(&mut buf.pSample);
    let _ = ManuallyDrop::take(&mut buf.pEvents);
    match r {
        Ok(()) => {}
        Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
            // o compressor quer confirmar o tipo de saída: aceita o que ele propõe
            let ty = t.GetOutputAvailableType(0, 0)?;
            t.SetOutputType(0, &ty, 0)?;
            return Ok(None);
        }
        Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(None),
        Err(e) => return Err(e),
    }
    let Some(sample) = sample else {
        return Ok(None);
    };
    let sample_time = sample.GetSampleTime().unwrap_or(-1);
    let key = sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0;
    let b = sample.ConvertToContiguousBuffer()?;
    let (mut p, mut len) = (std::ptr::null_mut(), 0u32);
    b.Lock(&mut p, None, Some(&mut len))?;
    let data = std::slice::from_raw_parts(p, len as usize).to_vec();
    b.Unlock()?;
    Ok(Some(Out {
        sample_time,
        key,
        data,
    }))
}
