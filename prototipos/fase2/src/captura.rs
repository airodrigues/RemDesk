//! Captura da tela com a Desktop Duplication do Windows.

use crate::relogio;
use crate::Res;
use windows::Win32::Foundation::RECT;
use windows::core::Interface;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;

/// Um monitor ligado a uma placa de vídeo.
pub struct Monitor {
    pub indice: usize,
    /// Nome do dispositivo no Windows, por exemplo `\\.\DISPLAY1`. É o que
    /// identifica o monitor mesmo que a ordem mude.
    pub nome: String,
    pub placa: String,
    pub x: i32,
    pub y: i32,
    pub largura: u32,
    pub altura: u32,
    pub adaptador: IDXGIAdapter1,
    pub saida: IDXGIOutput1,
}

fn texto(w: &[u16]) -> String {
    let fim = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..fim])
}

/// Lista os monitores ativos, na ordem em que o Windows os enumera.
pub fn listar_monitores() -> Res<Vec<Monitor>> {
    let mut lista = Vec::new();
    unsafe {
        let fabrica: IDXGIFactory1 = CreateDXGIFactory1()?;
        let mut a = 0;
        while let Ok(adaptador) = fabrica.EnumAdapters1(a) {
            a += 1;
            let placa = texto(&adaptador.GetDesc1()?.Description);
            let mut o = 0;
            while let Ok(saida) = adaptador.EnumOutputs(o) {
                o += 1;
                let d = saida.GetDesc()?;
                if !d.AttachedToDesktop.as_bool() {
                    continue;
                }
                let r = d.DesktopCoordinates;
                lista.push(Monitor {
                    indice: lista.len(),
                    nome: texto(&d.DeviceName),
                    placa: placa.clone(),
                    x: r.left,
                    y: r.top,
                    largura: (r.right - r.left) as u32,
                    altura: (r.bottom - r.top) as u32,
                    adaptador: adaptador.clone(),
                    saida: saida.cast()?,
                });
            }
        }
    }
    Ok(lista)
}

/// Dispositivo Direct3D 11 na placa do monitor, pronto para vídeo e para
/// ser usado por mais de uma thread (o compressor usa o mesmo dispositivo).
pub struct Dispositivo {
    pub device: ID3D11Device,
    pub ctx: ID3D11DeviceContext,
}

pub fn criar_dispositivo(adaptador: &IDXGIAdapter1) -> Res<Dispositivo> {
    unsafe {
        let mut device = None;
        let mut ctx = None;
        D3D11CreateDevice(
            adaptador,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut ctx),
        )?;
        let device = device.ok_or("sem dispositivo Direct3D")?;
        let ctx = ctx.ok_or("sem contexto Direct3D")?;
        let mt: ID3D11Multithread = ctx.cast()?;
        let _ = mt.SetMultithreadProtected(true);
        Ok(Dispositivo { device, ctx })
    }
}

/// Cria uma textura 2D simples.
pub fn criar_textura(device: &ID3D11Device, largura: u32, altura: u32, formato: DXGI_FORMAT, uso: D3D11_USAGE, bind: u32, cpu: u32) -> Res<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: largura,
        Height: altura,
        MipLevels: 1,
        ArraySize: 1,
        Format: formato,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: uso,
        BindFlags: bind,
        CPUAccessFlags: cpu,
        MiscFlags: 0,
    };
    let mut t = None;
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut t))? };
    Ok(t.ok_or("textura não criada")?)
}

/// O que veio de uma tentativa de pegar o próximo quadro.
pub enum Passo {
    /// A imagem da tela mudou; já foi copiada para a textura de destino.
    Quadro(Info),
    /// Só o ponteiro do mouse mudou.
    SoMouse,
    /// Nada mudou dentro do tempo de espera.
    Tempo,
}

#[derive(Clone, Copy, Debug)]
pub struct Info {
    /// Instante em que `AcquireNextFrame` devolveu o quadro ao programa.
    /// **É este o "instante da captura" das medições.**
    pub t_captura_us: i64,
    /// Instante em que o Windows apresentou a imagem (informativo).
    pub t_presente_us: i64,
    /// Quantas atualizações da tela o Windows juntou neste quadro.
    pub acumulados: u32,
    /// Tamanho da lista de regiões alteradas e movidas; zero quer dizer que o Windows
    /// entregou um quadro "novo" sem nenhuma região alterada.
    pub metadados: u32,
    /// Caixa (esquerda, topo, direita, base) que envolve as regiões alteradas, e quantas eram.
    pub caixa: Option<(i32, i32, i32, i32, u32)>,
}

pub struct Duplicacao {
    dup: IDXGIOutputDuplication,
    pub largura: u32,
    pub altura: u32,
}

impl Duplicacao {
    pub fn nova(disp: &Dispositivo, saida: &IDXGIOutput1) -> windows::core::Result<Self> {
        unsafe {
            let dup = saida.DuplicateOutput(&disp.device)?;
            let d = dup.GetDesc();
            Ok(Self { dup, largura: d.ModeDesc.Width, altura: d.ModeDesc.Height })
        }
    }

    /// Espera até `espera_ms` pela próxima mudança da tela. Se a imagem
    /// mudou, copia para `destino` (mesmo tamanho, BGRA) e libera o quadro.
    pub fn proximo(&self, ctx: &ID3D11DeviceContext, espera_ms: u32, destino: &ID3D11Texture2D) -> windows::core::Result<Passo> {
        self.proximo_ex(ctx, espera_ms, destino, false)
    }

    /// Como `proximo`; com `forcar`, copia a imagem mesmo quando o Windows
    /// diz que só o ponteiro mudou (serve para a primeira entrega de uma
    /// captura nova numa tela parada, item G7).
    pub fn proximo_ex(&self, ctx: &ID3D11DeviceContext, espera_ms: u32, destino: &ID3D11Texture2D, forcar: bool) -> windows::core::Result<Passo> {
        unsafe {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut recurso: Option<IDXGIResource> = None;
            match self.dup.AcquireNextFrame(espera_ms, &mut info, &mut recurso) {
                Ok(()) => {}
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(Passo::Tempo),
                Err(e) => return Err(e),
            }
            let t_captura_us = relogio::agora_us();
            let passo = if info.LastPresentTime == 0 && !(forcar && recurso.is_some()) {
                Passo::SoMouse
            } else {
                let textura: ID3D11Texture2D = recurso.as_ref().unwrap().cast()?;
                ctx.CopyResource(destino, &textura);
                // Caixa que envolve todas as regiões alteradas deste quadro (só para diagnóstico).
                let mut caixa = None;
                if info.TotalMetadataBufferSize > 0 {
                    let mut rets = vec![RECT::default(); (info.TotalMetadataBufferSize as usize / std::mem::size_of::<RECT>()).max(1)];
                    let mut usado = 0u32;
                    if self.dup.GetFrameDirtyRects((rets.len() * std::mem::size_of::<RECT>()) as u32, rets.as_mut_ptr(), &mut usado).is_ok() {
                        let n = usado as usize / std::mem::size_of::<RECT>();
                        for r in &rets[..n] {
                            caixa = Some(match caixa {
                                None => (r.left, r.top, r.right, r.bottom, 1u32),
                                Some((l, t, d, b, q)) => (r.left.min(l), r.top.min(t), r.right.max(d), r.bottom.max(b), q + 1),
                            });
                        }
                    }
                }
                Passo::Quadro(Info { t_captura_us, t_presente_us: relogio::qpc_para_us(info.LastPresentTime), acumulados: info.AccumulatedFrames, metadados: info.TotalMetadataBufferSize, caixa })
            };
            drop(recurso);
            self.dup.ReleaseFrame()?;
            Ok(passo)
        }
    }
}

/// Lê os pixels de uma textura BGRA para a memória, como RGBA com alfa 255
/// (4 bytes por pixel, linhas de cima para baixo). `apoio` é uma textura de
/// leitura (STAGING) do mesmo tamanho.
pub fn ler_rgba(ctx: &ID3D11DeviceContext, origem: &ID3D11Texture2D, apoio: &ID3D11Texture2D, largura: u32, altura: u32) -> Res<Vec<u8>> {
    unsafe {
        ctx.CopyResource(apoio, origem);
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        ctx.Map(apoio, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
        let (w, h) = (largura as usize, altura as usize);
        let mut rgba = vec![0u8; w * h * 4];
        for y in 0..h {
            let linha = std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), w * 4);
            let saida = &mut rgba[y * w * 4..(y + 1) * w * 4];
            for (o, i) in saida.chunks_exact_mut(4).zip(linha.chunks_exact(4)) {
                o[0] = i[2];
                o[1] = i[1];
                o[2] = i[0];
                o[3] = 255;
            }
        }
        ctx.Unmap(apoio, 0);
        Ok(rgba)
    }
}
