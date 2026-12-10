//! Conversão de BGRA (o que a captura entrega) para NV12 (o que o
//! compressor recebe), feita na própria placa pelo processador de vídeo
//! do Direct3D 11.

use crate::captura::{criar_textura, Dispositivo};
use crate::Res;
use std::mem::ManuallyDrop;
use windows::core::Interface;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;

pub struct Conversor {
    vctx: ID3D11VideoContext1,
    processador: ID3D11VideoProcessor,
    entrada: ID3D11VideoProcessorInputView,
    /// Cópia do último quadro capturado (BGRA). A captura copia para cá.
    pub bgra: ID3D11Texture2D,
    /// Conjunto de texturas NV12, usadas em rodízio: o compressor pode
    /// segurar a entrada por um tempo depois de recebê-la.
    nv12: Vec<ID3D11Texture2D>,
    saidas: Vec<ID3D11VideoProcessorOutputView>,
    proxima: usize,
}

impl Conversor {
    pub fn novo(disp: &Dispositivo, largura: u32, altura: u32, quantas: usize) -> Res<Self> {
        unsafe {
            let vdev: ID3D11VideoDevice = disp.device.cast()?;
            let vctx: ID3D11VideoContext1 = disp.ctx.cast()?;
            let taxa = DXGI_RATIONAL { Numerator: 60, Denominator: 1 };
            let conteudo = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                InputFrameRate: taxa,
                InputWidth: largura,
                InputHeight: altura,
                OutputFrameRate: taxa,
                OutputWidth: largura,
                OutputHeight: altura,
                Usage: D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
            };
            let enumerador = vdev.CreateVideoProcessorEnumerator(&conteudo)?;
            let processador = vdev.CreateVideoProcessor(&enumerador, 0)?;

            let bind = (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32;
            let bgra = criar_textura(&disp.device, largura, altura, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_USAGE_DEFAULT, bind, 0)?;
            let mut desc_in = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC { FourCC: 0, ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D, ..Default::default() };
            desc_in.Anonymous.Texture2D = D3D11_TEX2D_VPIV { MipSlice: 0, ArraySlice: 0 };
            let mut entrada = None;
            vdev.CreateVideoProcessorInputView(&bgra, &enumerador, &desc_in, Some(&mut entrada))?;
            let entrada = entrada.ok_or("sem vista de entrada")?;

            let mut nv12 = Vec::new();
            let mut saidas = Vec::new();
            for _ in 0..quantas {
                let t = criar_textura(&disp.device, largura, altura, DXGI_FORMAT_NV12, D3D11_USAGE_DEFAULT, bind, 0)?;
                let mut desc_out = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC { ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D, ..Default::default() };
                desc_out.Anonymous.Texture2D = D3D11_TEX2D_VPOV { MipSlice: 0 };
                let mut v = None;
                vdev.CreateVideoProcessorOutputView(&t, &enumerador, &desc_out, Some(&mut v))?;
                saidas.push(v.ok_or("sem vista de saída")?);
                nv12.push(t);
            }

            // Tela: RGB de faixa completa. Vídeo: YCbCr BT.709 de faixa de vídeo (16 a 235).
            vctx.VideoProcessorSetStreamColorSpace1(&processador, 0, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
            vctx.VideoProcessorSetOutputColorSpace1(&processador, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709);
            vctx.VideoProcessorSetStreamFrameFormat(&processador, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
            // Sem "melhorias" automáticas do driver: a imagem tem de sair como entrou.
            vctx.VideoProcessorSetStreamAutoProcessingMode(&processador, 0, false);

            Ok(Self { vctx, processador, entrada, bgra, nv12, saidas, proxima: 0 })
        }
    }

    /// Converte o conteúdo atual de `bgra` para a próxima textura NV12 do
    /// rodízio e a devolve.
    pub fn converter(&mut self) -> Res<ID3D11Texture2D> {
        let i = self.proxima;
        self.proxima = (self.proxima + 1) % self.nv12.len();
        unsafe {
            let mut fluxo = D3D11_VIDEO_PROCESSOR_STREAM { Enable: true.into(), pInputSurface: ManuallyDrop::new(Some(self.entrada.clone())), ..Default::default() };
            let r = self.vctx.VideoProcessorBlt(&self.processador, &self.saidas[i], 0, std::slice::from_ref(&fluxo));
            ManuallyDrop::drop(&mut fluxo.pInputSurface);
            r?;
        }
        Ok(self.nv12[i].clone())
    }
}
