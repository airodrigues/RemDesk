//! Captura da tela com a Desktop Duplication do Windows.
//!
//! Cada monitor é identificado pelo nome que o Windows dá (`\\.\DISPLAY2` → 2), não pela ordem
//! (achado do G1). A imagem capturada fica numa textura da placa, que o compressor lê.

use std::time::Duration;

use remdesk_host_core::geometry::{Layout, Monitor};
use windows::core::Interface;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;

use crate::pointer::{convert, PointerImage, ShapeKind};
use crate::refine::Rgba;
use crate::server::now_us;

/// O número do monitor no nome do Windows (`\\.\DISPLAY2` → 2).
pub fn monitor_id(device_name: &str) -> Option<u32> {
    device_name.strip_prefix(r"\\.\DISPLAY")?.parse().ok()
}

#[derive(Debug)]
pub enum CaptureError {
    NoMonitor(u32),
    Windows(String),
}

impl std::fmt::Display for CaptureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CaptureError::NoMonitor(id) => write!(f, "o monitor {id} não existe"),
            CaptureError::Windows(e) => write!(f, "{e}"),
        }
    }
}

impl From<windows::core::Error> for CaptureError {
    fn from(e: windows::core::Error) -> Self {
        CaptureError::Windows(e.to_string())
    }
}

/// Uma imagem capturada. Os pontos ficam na placa; `seq` cresce a cada imagem nova.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub capture_us: u64,
    pub w: u32,
    pub h: u32,
    pub seq: u64,
}

/// Onde está a ponta do ponteiro, em pixels do monitor capturado.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointerTip {
    pub x: i32,
    pub y: i32,
    pub visible: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PointerShape {
    pub kind: ShapeKind,
    pub hot_x: u32,
    pub hot_y: u32,
    pub image: PointerImage,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct PointerUpdate {
    pub tip: Option<PointerTip>,
    pub shape: Option<PointerShape>,
}

impl PointerUpdate {
    pub fn is_empty(&self) -> bool {
        self.tip.is_none() && self.shape.is_none()
    }
}

#[derive(Debug)]
pub enum Captured {
    Frame(Frame, PointerUpdate),
    PointerOnly(PointerUpdate),
    Nothing,
    /// O Windows trocou de modo, de resolução ou de ambiente: reler o `layout` e recriar o
    /// compressor (o tamanho pode ter mudado).
    Lost,
}

pub trait ScreenSource {
    fn layout(&self) -> Layout;
    fn select(&mut self, monitor: u32) -> Result<(), CaptureError>;
    fn next(&mut self, wait: Duration) -> Result<Captured, CaptureError>;
    /// A última imagem capturada (para comprimir de novo com a tela parada).
    fn last(&self) -> Option<Frame>;
    fn read_rgba(&mut self) -> Result<Rgba, CaptureError>;
}

/// O que o compressor precisa da captura: o dispositivo da placa e a textura com a imagem.
#[derive(Clone)]
pub struct Gpu {
    pub device: ID3D11Device,
    pub ctx: ID3D11DeviceContext,
    pub texture: ID3D11Texture2D,
    pub w: u32,
    pub h: u32,
}

struct Output {
    mon: Monitor,
    name: String,
    color: String,
    adapter: IDXGIAdapter1,
    output: IDXGIOutput1,
}

struct Active {
    gpu: Gpu,
    dup: IDXGIOutputDuplication,
    staging: Option<ID3D11Texture2D>,
    /// Ainda não veio imagem desta captura: a primeira entrega é copiada mesmo que o Windows
    /// diga "só o ponteiro" (G7).
    fresh: bool,
    last: Option<Frame>,
}

pub struct DxgiSource {
    outputs: Vec<Output>,
    active: Option<Active>,
    /// O monitor pedido, para refazer a captura depois de `Lost`.
    wanted: Option<u32>,
    seq: u64,
    hot: (i32, i32),
}

fn wide(w: &[u16]) -> String {
    let end = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..end])
}

fn color_space(output: &IDXGIOutput1) -> String {
    match output
        .cast::<IDXGIOutput6>()
        .and_then(|o| unsafe { o.GetDesc1() })
    {
        Ok(d) if d.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020 => "HDR".into(),
        Ok(d) if d.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709 => "SDR".into(),
        Ok(d) => format!("espaço de cor {}", d.ColorSpace.0),
        Err(_) => "espaço de cor desconhecido".into(),
    }
}

fn enumerate() -> Result<Vec<Output>, CaptureError> {
    let mut list = Vec::new();
    // SAFETY: chamadas COM do DXGI com objetos válidos; as descrições são copiadas.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        let mut a = 0;
        while let Ok(adapter) = factory.EnumAdapters1(a) {
            a += 1;
            let mut o = 0;
            while let Ok(out) = adapter.EnumOutputs(o) {
                o += 1;
                let d = out.GetDesc()?;
                if !d.AttachedToDesktop.as_bool() {
                    continue;
                }
                let name = wide(&d.DeviceName);
                let Some(id) = monitor_id(&name) else {
                    continue;
                };
                let r = d.DesktopCoordinates;
                let output: IDXGIOutput1 = out.cast()?;
                list.push(Output {
                    mon: Monitor {
                        id,
                        x: r.left,
                        y: r.top,
                        w: (r.right - r.left) as u32,
                        h: (r.bottom - r.top) as u32,
                        primary: r.left == 0 && r.top == 0,
                    },
                    color: color_space(&output),
                    name,
                    adapter: adapter.clone(),
                    output,
                });
            }
        }
    }
    Ok(list)
}

fn texture(
    device: &ID3D11Device,
    w: u32,
    h: u32,
    format: DXGI_FORMAT,
    usage: D3D11_USAGE,
    bind: u32,
    cpu: u32,
) -> Result<ID3D11Texture2D, CaptureError> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: usage,
        BindFlags: bind,
        CPUAccessFlags: cpu,
        MiscFlags: 0,
    };
    let mut t = None;
    // SAFETY: descrição válida; o Windows preenche `t`.
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut t))? };
    t.ok_or_else(|| CaptureError::Windows("textura não criada".into()))
}

pub(crate) fn new_texture(
    gpu_device: &ID3D11Device,
    w: u32,
    h: u32,
    format: DXGI_FORMAT,
) -> Result<ID3D11Texture2D, CaptureError> {
    let bind = (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32;
    texture(gpu_device, w, h, format, D3D11_USAGE_DEFAULT, bind, 0)
}

fn start(out: &Output) -> Result<Active, CaptureError> {
    // SAFETY: chamadas Direct3D/DXGI com objetos válidos.
    unsafe {
        let (mut device, mut ctx) = (None, None);
        D3D11CreateDevice(
            &out.adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut ctx),
        )?;
        let device: ID3D11Device =
            device.ok_or_else(|| CaptureError::Windows("sem dispositivo Direct3D".into()))?;
        let ctx: ID3D11DeviceContext =
            ctx.ok_or_else(|| CaptureError::Windows("sem contexto Direct3D".into()))?;
        // o compressor usa o mesmo dispositivo a partir de outra thread
        let mt: ID3D11Multithread = ctx.cast()?;
        let _ = mt.SetMultithreadProtected(true);
        let dup = out.output.DuplicateOutput(&device)?;
        let d = dup.GetDesc();
        let (w, h) = (d.ModeDesc.Width, d.ModeDesc.Height);
        let copy = new_texture(&device, w, h, DXGI_FORMAT_B8G8R8A8_UNORM)?;
        Ok(Active {
            gpu: Gpu {
                device,
                ctx,
                texture: copy,
                w,
                h,
            },
            dup,
            staging: None,
            fresh: true,
            last: None,
        })
    }
}

impl DxgiSource {
    pub fn new() -> Result<DxgiSource, CaptureError> {
        Ok(DxgiSource {
            outputs: enumerate()?,
            active: None,
            wanted: None,
            seq: 0,
            hot: (0, 0),
        })
    }

    /// Para o registro: cada monitor com o nome do Windows e o espaço de cor.
    pub fn describe(&self) -> Vec<String> {
        self.outputs
            .iter()
            .map(|o| {
                let m = &o.mon;
                format!(
                    "monitor {} ({}): {}x{} em ({}, {}){}; {}",
                    m.id,
                    o.name,
                    m.w,
                    m.h,
                    m.x,
                    m.y,
                    if m.primary { ", principal" } else { "" },
                    o.color
                )
            })
            .collect()
    }

    pub fn gpu(&self) -> Option<Gpu> {
        self.active.as_ref().map(|a| a.gpu.clone())
    }

    fn reselect(&mut self) -> Result<(), CaptureError> {
        self.outputs = enumerate()?;
        let layout = self.layout();
        let id = layout
            .pick(self.wanted)
            .map(|m| m.id)
            .ok_or(CaptureError::NoMonitor(0))?;
        self.select(id)
    }

    fn pointer(&mut self, a: &Active, info: &DXGI_OUTDUPL_FRAME_INFO) -> PointerUpdate {
        let mut up = PointerUpdate::default();
        if info.PointerShapeBufferSize > 0 {
            let mut buf = vec![0u8; info.PointerShapeBufferSize as usize];
            let (mut used, mut si) = (0u32, DXGI_OUTDUPL_POINTER_SHAPE_INFO::default());
            // SAFETY: o buffer tem o tamanho que o Windows pediu.
            let ok = unsafe {
                a.dup.GetFramePointerShape(
                    buf.len() as u32,
                    buf.as_mut_ptr().cast(),
                    &mut used,
                    &mut si,
                )
            }
            .is_ok();
            let kind = match si.Type {
                1 => Some(ShapeKind::Monochrome),
                2 => Some(ShapeKind::Color),
                4 => Some(ShapeKind::MaskedColor),
                _ => None,
            };
            if let (true, Some(kind)) = (ok, kind) {
                if let Some(image) =
                    convert(kind, si.Width, si.Height, si.Pitch, &buf[..used as usize])
                {
                    self.hot = (si.HotSpot.x, si.HotSpot.y);
                    up.shape = Some(PointerShape {
                        kind,
                        hot_x: si.HotSpot.x.max(0) as u32,
                        hot_y: si.HotSpot.y.max(0) as u32,
                        image,
                    });
                }
            }
        }
        if info.LastMouseUpdateTime != 0 {
            let p = info.PointerPosition;
            up.tip = Some(PointerTip {
                x: p.Position.x + self.hot.0,
                y: p.Position.y + self.hot.1,
                visible: p.Visible.as_bool(),
            });
        }
        up
    }
}

impl ScreenSource for DxgiSource {
    fn layout(&self) -> Layout {
        Layout {
            monitors: self.outputs.iter().map(|o| o.mon.clone()).collect(),
        }
    }

    fn select(&mut self, monitor: u32) -> Result<(), CaptureError> {
        self.active = None;
        self.wanted = Some(monitor);
        let out = self
            .outputs
            .iter()
            .find(|o| o.mon.id == monitor)
            .ok_or(CaptureError::NoMonitor(monitor))?;
        self.active = Some(start(out)?);
        Ok(())
    }

    fn next(&mut self, wait: Duration) -> Result<Captured, CaptureError> {
        let Some(a) = self.active.take() else {
            // a captura caiu antes: tenta refazer; enquanto não der, nada a entregar
            return match self.reselect() {
                Ok(()) => Ok(Captured::Lost),
                Err(_) => {
                    std::thread::sleep(wait);
                    Ok(Captured::Nothing)
                }
            };
        };
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut res: Option<IDXGIResource> = None;
        // SAFETY: duplicação válida; o quadro adquirido é sempre liberado abaixo.
        let got = unsafe {
            a.dup
                .AcquireNextFrame(wait.as_millis() as u32, &mut info, &mut res)
        };
        match got {
            Ok(()) => {}
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => {
                self.active = Some(a);
                return Ok(Captured::Nothing);
            }
            Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST || e.code() == DXGI_ERROR_INVALID_CALL => {
                // a captura antiga é largada; a próxima chamada refaz
                return Ok(Captured::Lost);
            }
            Err(e) => {
                self.active = Some(a);
                return Err(e.into());
            }
        }
        let mut a = a;
        let now = now_us();
        let pointer = self.pointer(&a, &info);
        // G1: quadro "novo" sem nenhuma região alterada não é mudança da tela
        let changed = res.is_some()
            && (a.fresh || (info.LastPresentTime != 0 && info.TotalMetadataBufferSize > 0));
        let mut frame = None;
        if changed {
            if let Some(r) = &res {
                let tex: Result<ID3D11Texture2D, _> = r.cast();
                if let Ok(tex) = tex {
                    // SAFETY: as duas texturas têm o mesmo tamanho e formato.
                    unsafe { a.gpu.ctx.CopyResource(&a.gpu.texture, &tex) };
                    a.fresh = false;
                    self.seq += 1;
                    let f = Frame {
                        capture_us: now,
                        w: a.gpu.w,
                        h: a.gpu.h,
                        seq: self.seq,
                    };
                    a.last = Some(f);
                    frame = Some(f);
                }
            }
        }
        drop(res);
        // SAFETY: libera o quadro adquirido acima.
        let released = unsafe { a.dup.ReleaseFrame() };
        self.active = Some(a);
        if let Err(e) = released {
            if e.code() == DXGI_ERROR_ACCESS_LOST {
                self.active = None;
                return Ok(Captured::Lost);
            }
        }
        Ok(match frame {
            Some(f) => Captured::Frame(f, pointer),
            None if !pointer.is_empty() => Captured::PointerOnly(pointer),
            None => Captured::Nothing,
        })
    }

    fn last(&self) -> Option<Frame> {
        self.active.as_ref().and_then(|a| a.last)
    }

    fn read_rgba(&mut self) -> Result<Rgba, CaptureError> {
        let a = self.active.as_mut().ok_or(CaptureError::NoMonitor(0))?;
        let (w, h) = (a.gpu.w, a.gpu.h);
        if a.staging.is_none() {
            let cpu = D3D11_CPU_ACCESS_READ.0 as u32;
            a.staging = Some(texture(
                &a.gpu.device,
                w,
                h,
                DXGI_FORMAT_B8G8R8A8_UNORM,
                D3D11_USAGE_STAGING,
                0,
                cpu,
            )?);
        }
        let staging = a.staging.as_ref().ok_or(CaptureError::NoMonitor(0))?;
        let (w, h) = (w as usize, h as usize);
        let mut data = vec![0u8; w * h * 4];
        // SAFETY: a textura de leitura é mapeada, lida dentro de RowPitch x altura e desmapeada.
        unsafe {
            a.gpu.ctx.CopyResource(staging, &a.gpu.texture);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            a.gpu.ctx.Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            for y in 0..h {
                let row = std::slice::from_raw_parts(
                    (m.pData as *const u8).add(y * m.RowPitch as usize),
                    w * 4,
                );
                for (o, i) in data[y * w * 4..(y + 1) * w * 4]
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(row.as_chunks::<4>().0)
                {
                    o.copy_from_slice(&[i[2], i[1], i[0], 255]);
                }
            }
            a.gpu.ctx.Unmap(staging, 0);
        }
        Ok(Rgba {
            w: w as u32,
            h: h as u32,
            data,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn o_numero_do_monitor_vem_do_nome_do_windows() {
        assert_eq!(monitor_id(r"\\.\DISPLAY1"), Some(1));
        assert_eq!(monitor_id(r"\\.\DISPLAY12"), Some(12));
        assert_eq!(monitor_id(r"\\.\DISPLAYX"), None);
        assert_eq!(monitor_id("DISPLAY1"), None);
    }
}
