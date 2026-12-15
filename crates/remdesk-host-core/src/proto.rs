//! Mensagens da conexão de trabalho entre a página e o desktop.
//!
//! Controle vai em texto (JSON com o campo `t`); vídeo, imagem exata e desenho do ponteiro
//! vão em binário, com um cabeçalho curto. Mensagem grande demais ou fora do formato é erro,
//! nunca pânico.

use serde::{Deserialize, Serialize};

use crate::geometry::Monitor;
use crate::keys::KeyEvent;
use crate::pressed::Button;
use crate::stats::KeyReason;

#[derive(Debug, PartialEq, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ClientMsg {
    /// `m`: o monitor que a página está mostrando; se não for o que o desktop mostra (o
    /// monitor acabou de sumir e a página ainda não soube), a mensagem é descartada.
    MouseMove {
        x: u16,
        y: u16,
        #[serde(default)]
        m: Option<u32>,
    },
    MouseButton {
        b: Button,
        down: bool,
        #[serde(default)]
        m: Option<u32>,
    },
    /// Em unidades da roda do Windows (120 por dente), com o sentido do navegador:
    /// `dy` positivo = rolar para baixo, `dx` positivo = para a direita.
    Wheel {
        dx: i32,
        dy: i32,
    },
    Key(KeyEvent),
    /// Texto pronto: o que o navegador inseriu depois de uma tecla morta.
    Text {
        s: String,
    },
    Blur,
    Monitor {
        id: u32,
    },
    Keyframe,
    Action {
        a: ActionKind,
    },
    Ping {
        t0: f64,
    },
    /// Pede a autorização para baixar o arquivo `id` da última oferta.
    FileGet {
        id: u32,
    },
    /// Põe na área de transferência do desktop os arquivos que a página acabou de mandar.
    FilesCopy {
        ids: Vec<u32>,
    },
    /// Liga ou desliga o som do desktop para esta conexão.
    Audio {
        on: bool,
    },
    /// A escala da tela da página (`devicePixelRatio`), se ela é de toque, e o botão
    /// "Escala do notebook".
    Scale {
        dpr: f64,
        touch: bool,
        on: bool,
        /// A largura da tela da página em pixels físicos (0: não disse).
        #[serde(default)]
        w: u32,
    },
    /// Liga ou desliga a janela "Estatísticas" (com ela fechada nada é medido para a página).
    Stats {
        on: bool,
    },
}

/// O máximo de arquivos num `files_copy`.
pub const MAX_FILES_COPY: usize = 100;

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionKind {
    CtrlAltDel,
    Lock,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenKind {
    Desktop,
    Secure,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ServerMsg {
    Hello {
        monitors: Vec<Monitor>,
        monitor: u32,
        screen: ScreenKind,
        ctrl_alt_del: bool,
        position_only: bool,
    },
    VideoConfig {
        codec: String,
        w: u32,
        h: u32,
    },
    Monitors {
        monitors: Vec<Monitor>,
        monitor: u32,
    },
    Screen {
        kind: ScreenKind,
        position_only: bool,
    },
    /// Onde está a **ponta** do ponteiro, em pixels do monitor mostrado (de 0 a largura−1 e
    /// de 0 a altura−1). Medido no desktop em 2026-12-11: nunca fica negativa.
    Cursor {
        x: u16,
        y: u16,
        visible: bool,
    },
    Alive {
        ts_us: u64,
    },
    Pong {
        t0: f64,
        ts_us: u64,
    },
    TakenOver,
    /// O texto copiado no desktop passa do limite e não foi mandado.
    ClipTooBig {
        bytes: u64,
    },
    /// Arquivos copiados no desktop: os que podem ser baixados, quantas pastas e os grandes
    /// demais.
    FileOffer {
        files: Vec<crate::files::OfferItem>,
        dirs: u32,
        too_big: Vec<crate::files::TooBig>,
    },
    FileTicket {
        id: u32,
        ticket: String,
    },
    /// O arquivo `id` não pode ser baixado; `reason` é o texto para o dono.
    FileGone {
        id: u32,
        reason: String,
    },
    /// `copied: false`: a tela de senha está à vista e os arquivos não foram copiados.
    FilesCopied {
        copied: bool,
    },
    /// A escala que o desktop aplicou para esta tela (`None`: nenhuma), ou que não deu.
    ScaleState {
        pct: Option<u32>,
        failed: bool,
    },
    /// O último segundo da thread de vídeo (só com a janela "Estatísticas" aberta).
    VideoStats {
        captured: u32,
        encoded: u32,
        skipped: u32,
        enc_avg_ms: f64,
        enc_max_ms: f64,
        kbps: u32,
        keys: u32,
        last_key: Option<KeyReason>,
        /// O intervalo entre quadros completos que a placa diz usar (`None`: não disse).
        gop: Option<u32>,
        encoder: String,
        w: u32,
        h: u32,
    },
    /// O último segundo da conexão: atraso no desktop (captura → escrito na conexão) e bytes
    /// de arquivo subindo e descendo.
    LinkStats {
        desk_avg_ms: f64,
        desk_max_ms: f64,
        up_bytes: u64,
        down_bytes: u64,
    },
}

/// Maior mensagem de texto aceita da página, em bytes.
pub const MAX_TEXT_MSG: usize = 16 * 1024;
/// Maior texto pronto aceito numa mensagem `text`, em caracteres.
pub const MAX_TEXT_CHARS: usize = 256;

#[derive(Debug, PartialEq)]
pub enum ProtoError {
    TooBig,
    Malformed,
}

pub fn parse_client(text: &str) -> Result<ClientMsg, ProtoError> {
    if text.len() > MAX_TEXT_MSG {
        return Err(ProtoError::TooBig);
    }
    let msg: ClientMsg = serde_json::from_str(text).map_err(|_| ProtoError::Malformed)?;
    if let ClientMsg::Text { s } = &msg {
        if s.chars().count() > MAX_TEXT_CHARS {
            return Err(ProtoError::Malformed);
        }
    }
    if let ClientMsg::FilesCopy { ids } = &msg {
        if ids.len() > MAX_FILES_COPY {
            return Err(ProtoError::Malformed);
        }
    }
    Ok(msg)
}

const KIND_VIDEO: u8 = 1;
const KIND_REFINE: u8 = 2;
const KIND_CURSOR: u8 = 3;
const KIND_CLIP: u8 = 4;
const KIND_AUDIO: u8 = 5;
/// Maior texto da área de transferência, em bytes de UTF-8, nas duas direções.
pub const MAX_CLIP: usize = 1 << 20;
const HEADER: usize = 10;

/// Mensagens binárias que a página manda.
#[derive(Debug, PartialEq)]
pub enum ClientBin {
    /// Texto da área de transferência do aparelho, para pôr no desktop.
    Clip(String),
}

pub fn parse_client_binary(b: &[u8]) -> Result<ClientBin, ProtoError> {
    if b.len() < HEADER || b[0] != KIND_CLIP {
        return Err(ProtoError::Malformed);
    }
    let data = &b[HEADER..];
    if data.len() > MAX_CLIP {
        return Err(ProtoError::TooBig);
    }
    let text = std::str::from_utf8(data).map_err(|_| ProtoError::Malformed)?;
    Ok(ClientBin::Clip(text.to_string()))
}

fn with_header(kind: u8, flag: u8, capture_us: u64, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(10 + data.len());
    out.extend_from_slice(&[kind, flag]);
    out.extend_from_slice(&capture_us.to_le_bytes());
    out.extend_from_slice(data);
    out
}

/// `[1, quadro completo?, instante da captura em µs (8 bytes, LE), H.264 Annex B]`
pub fn video_frame(key: bool, capture_us: u64, annexb: &[u8]) -> Vec<u8> {
    with_header(KIND_VIDEO, u8::from(key), capture_us, annexb)
}

/// `[2, 0, instante da captura em µs (8 bytes, LE), PNG]`
pub fn refine_frame(capture_us: u64, png: &[u8]) -> Vec<u8> {
    with_header(KIND_REFINE, 0, capture_us, png)
}

/// `[4, 0, zeros (8 bytes), texto em UTF-8]`: a área de transferência, nas duas direções.
pub fn clip_frame(text: &str) -> Vec<u8> {
    with_header(KIND_CLIP, 0, 0, text.as_bytes())
}

/// `[5, 0, instante da captura em µs (8 bytes, LE), PCM 48 kHz estéreo 16 bits LE]`
pub fn audio_frame(capture_us: u64, pcm: &[u8]) -> Vec<u8> {
    with_header(KIND_AUDIO, 0, capture_us, pcm)
}

/// `[3, 0, ponto quente x, y, largura, altura (2 bytes LE cada), RGBA]`
pub fn cursor_shape(hot_x: u16, hot_y: u16, w: u16, h: u16, rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(10 + rgba.len());
    out.extend_from_slice(&[KIND_CURSOR, 0]);
    for v in [hot_x, hot_y, w, h] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(rgba);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_da_pagina() {
        assert_eq!(
            parse_client(r#"{"t":"stats","on":true}"#),
            Ok(ClientMsg::Stats { on: true })
        );
    }

    fn video_stats(last_key: Option<KeyReason>) -> String {
        serde_json::to_string(&ServerMsg::VideoStats {
            captured: 1,
            encoded: 1,
            skipped: 0,
            enc_avg_ms: 1.5,
            enc_max_ms: 2.0,
            kbps: 8000,
            keys: 1,
            last_key,
            gop: Some(3600),
            encoder: "x".into(),
            w: 10,
            h: 20,
        })
        .unwrap()
    }

    #[test]
    fn video_stats_em_json() {
        let s = video_stats(Some(KeyReason::Monitor));
        assert!(s.contains(r#""t":"video_stats""#), "{s}");
        assert!(s.contains(r#""last_key":"monitor""#), "{s}");
        assert!(video_stats(None).contains(r#""last_key":null"#));
    }

    #[test]
    fn link_stats_em_json() {
        let s = serde_json::to_string(&ServerMsg::LinkStats {
            desk_avg_ms: 1.0,
            desk_max_ms: 2.0,
            up_bytes: 5,
            down_bytes: 0,
        })
        .unwrap();
        assert!(s.contains(r#""t":"link_stats""#), "{s}");
        assert!(s.contains(r#""up_bytes":5"#), "{s}");
    }

    #[test]
    fn quadro_de_som_tem_cabecalho_tipo_5() {
        let pcm = [1u8, 2, 3, 4];
        let f = audio_frame(0x0102_0304_0506_0708, &pcm);
        assert_eq!(f.len(), 10 + 4);
        assert_eq!(f[0], 5);
        assert_eq!(f[1], 0);
        assert_eq!(
            u64::from_le_bytes(f[2..10].try_into().unwrap()),
            0x0102_0304_0506_0708
        );
        assert_eq!(&f[10..], &pcm);
    }

    #[test]
    fn audio_on_off_e_lido() {
        assert_eq!(
            parse_client(r#"{"t":"audio","on":true}"#),
            Ok(ClientMsg::Audio { on: true })
        );
        assert_eq!(
            parse_client(r#"{"t":"audio","on":false}"#),
            Ok(ClientMsg::Audio { on: false })
        );
        assert!(parse_client(r#"{"t":"audio"}"#).is_err());
    }

    #[test]
    fn texto_da_area_de_transferencia_vai_e_volta_em_binario() {
        let f = clip_frame("ação 😀\r\nlinha 2");
        assert_eq!(
            parse_client_binary(&f),
            Ok(ClientBin::Clip("ação 😀\r\nlinha 2".into()))
        );
    }

    #[test]
    fn area_de_transferencia_aceita_1_mb_e_recusa_um_byte_a_mais() {
        assert!(parse_client_binary(&clip_frame(&"a".repeat(MAX_CLIP))).is_ok());
        assert_eq!(
            parse_client_binary(&clip_frame(&"a".repeat(MAX_CLIP + 1))),
            Err(ProtoError::TooBig)
        );
    }

    #[test]
    fn binario_fora_do_formato_e_recusado() {
        assert_eq!(parse_client_binary(&[4, 0, 0]), Err(ProtoError::Malformed));
        let mut f = clip_frame("x");
        f[0] = 1;
        assert_eq!(parse_client_binary(&f), Err(ProtoError::Malformed));
        let mut f = clip_frame("x");
        f.push(0xff);
        assert_eq!(parse_client_binary(&f), Err(ProtoError::Malformed));
    }

    #[test]
    fn file_get_e_files_copy_sao_lidos() {
        assert_eq!(
            parse_client(r#"{"t":"file_get","id":3}"#),
            Ok(ClientMsg::FileGet { id: 3 })
        );
        assert_eq!(
            parse_client(r#"{"t":"files_copy","ids":[1,2]}"#),
            Ok(ClientMsg::FilesCopy { ids: vec![1, 2] })
        );
    }

    #[test]
    fn files_copy_com_mais_de_100_ids_e_recusado() {
        let ids: Vec<String> = (0..101).map(|i| i.to_string()).collect();
        let m = format!(r#"{{"t":"files_copy","ids":[{}]}}"#, ids.join(","));
        assert_eq!(parse_client(&m), Err(ProtoError::Malformed));
    }

    #[test]
    fn oferta_vira_json_com_t_file_offer() {
        let m = ServerMsg::FileOffer {
            files: vec![crate::files::OfferItem {
                id: 1,
                name: "a.csv".into(),
                size: 10,
            }],
            dirs: 1,
            too_big: vec![],
        };
        assert_eq!(
            serde_json::to_string(&m).unwrap(),
            r#"{"t":"file_offer","files":[{"id":1,"name":"a.csv","size":10}],"dirs":1,"too_big":[]}"#
        );
        assert_eq!(
            serde_json::to_string(&ServerMsg::FilesCopied { copied: false }).unwrap(),
            r#"{"t":"files_copied","copied":false}"#
        );
        assert_eq!(
            serde_json::to_string(&ServerMsg::FileGone {
                id: 2,
                reason: "O arquivo mudou no desktop; copie de novo.".into()
            })
            .unwrap(),
            r#"{"t":"file_gone","id":2,"reason":"O arquivo mudou no desktop; copie de novo."}"#
        );
    }

    #[test]
    fn aviso_de_texto_grande_demais() {
        assert_eq!(
            serde_json::to_string(&ServerMsg::ClipTooBig { bytes: 5 }).unwrap(),
            r#"{"t":"clip_too_big","bytes":5}"#
        );
    }

    #[test]
    fn le_as_mensagens_da_pagina() {
        assert_eq!(
            parse_client(r#"{"t":"mouse_move","x":65535,"y":0}"#),
            Ok(ClientMsg::MouseMove {
                x: 65535,
                y: 0,
                m: None
            })
        );
        assert_eq!(
            parse_client(r#"{"t":"mouse_button","b":"right","down":true}"#),
            Ok(ClientMsg::MouseButton {
                b: Button::Right,
                down: true,
                m: None
            })
        );
        // o monitor que a página está mostrando
        assert_eq!(
            parse_client(r#"{"t":"mouse_move","x":1,"y":2,"m":2}"#),
            Ok(ClientMsg::MouseMove {
                x: 1,
                y: 2,
                m: Some(2)
            })
        );
        assert_eq!(
            parse_client(r#"{"t":"action","a":"ctrl_alt_del"}"#),
            Ok(ClientMsg::Action {
                a: ActionKind::CtrlAltDel
            })
        );
        assert_eq!(parse_client(r#"{"t":"blur"}"#), Ok(ClientMsg::Blur));
        assert!(matches!(
            parse_client(
                r#"{"t":"key","code":"KeyA","key":"a","down":true,"ctrl":false,"alt":false,"meta":false,"altgr":false}"#
            ),
            Ok(ClientMsg::Key(_))
        ));
    }

    #[test]
    fn mensagem_ruim_e_erro_nunca_panico() {
        for s in [
            "",
            "{",
            "[]",
            r#"{"t":"nao_existe"}"#,
            r#"{"t":"mouse_move","x":70000,"y":0}"#,
            r#"{"t":"mouse_move"}"#,
        ] {
            assert_eq!(parse_client(s), Err(ProtoError::Malformed), "{s}");
        }
        assert_eq!(
            parse_client(&format!(
                r#"{{"t":"text","s":"{}"}}"#,
                "a".repeat(MAX_TEXT_CHARS + 1)
            )),
            Err(ProtoError::Malformed)
        );
        assert_eq!(
            parse_client(&" ".repeat(MAX_TEXT_MSG + 1)),
            Err(ProtoError::TooBig)
        );
    }

    #[test]
    fn cabecalho_do_quadro_de_video() {
        let f = video_frame(true, 0x0102030405060708, &[9, 9]);
        assert_eq!(f, vec![1, 1, 8, 7, 6, 5, 4, 3, 2, 1, 9, 9]);
        assert_eq!(&refine_frame(1, &[7])[..2], &[2, 0]);
        assert_eq!(
            cursor_shape(1, 2, 3, 4, &[5]),
            vec![3, 0, 1, 0, 2, 0, 3, 0, 4, 0, 5]
        );
    }

    #[test]
    fn mensagens_do_desktop_saem_com_o_campo_t() {
        assert_eq!(
            serde_json::to_string(&ServerMsg::TakenOver).unwrap(),
            r#"{"t":"taken_over"}"#
        );
        assert!(serde_json::to_string(&ServerMsg::Alive { ts_us: 5 })
            .unwrap()
            .contains(r#""t":"alive""#));
    }

    #[test]
    fn pedido_de_escala_e_estado() {
        assert_eq!(
            parse_client(r#"{"t":"scale","dpr":1.5,"touch":false,"on":true}"#),
            Ok(ClientMsg::Scale {
                dpr: 1.5,
                touch: false,
                on: true,
                w: 0
            })
        );
        assert!(parse_client(r#"{"t":"scale","touch":false,"on":true}"#).is_err());
        assert_eq!(
            serde_json::to_string(&ServerMsg::ScaleState {
                pct: None,
                failed: true
            })
            .unwrap(),
            r#"{"t":"scale_state","pct":null,"failed":true}"#
        );
        assert_eq!(
            serde_json::to_string(&ServerMsg::ScaleState {
                pct: Some(150),
                failed: false
            })
            .unwrap(),
            r#"{"t":"scale_state","pct":150,"failed":false}"#
        );
    }
}
