//! O canal entre o serviço (conta do sistema, fora da sessão do dono) e o ajudante (dentro da
//! sessão que está na tela). Cada mensagem é um quadro: 1 byte de tipo, 4 bytes de tamanho
//! (little-endian) e o conteúdo. Nada aqui sabe de Windows: o canal real é um named pipe.

use crate::geometry::{Layout, Monitor};

/// Maior quadro aceito. Uma imagem exata de 2560×1440 em PNG fica perto de 2,5 MB; o pior caso
/// (ruído puro) passa pouco de 14 MB.
pub const MAX_FRAME: usize = 24 << 20;
const HEAD: usize = 5;

#[derive(Debug, PartialEq, Eq)]
pub enum IpcError {
    /// O quadro prometeu mais bytes que o limite.
    TooBig(usize),
    UnknownKind(u8),
    /// Conteúdo fora do formato do tipo.
    Malformed,
    /// O canal fechou no meio de um quadro.
    Truncated,
}

/// Do serviço para o ajudante.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToHelper {
    /// Começa (ou recomeça) o vídeo, no monitor dado (0 = o principal). `epoch` numera a
    /// rodada: os lotes voltam com ele, e um lote de uma rodada anterior é descartado.
    Start {
        monitor: u32,
        epoch: u32,
    },
    Select(u32),
    Keyframe,
    /// A página recebeu o lote anterior.
    Drained,
    /// Para o vídeo (a conexão acabou); o ajudante continua ligado, à espera.
    Stop,
    /// Eventos de mouse e teclado, já no formato do Windows (o programa codifica).
    Inject(Vec<u8>),
    Lock,
    /// Pede (ou devolve) a tela acordada.
    Awake(bool),
    /// Texto da área de transferência que veio da página, para pôr no desktop.
    Clip(String),
    /// Arquivos que a página mandou (caminhos no desktop), para pôr na área de transferência.
    /// `png`: os bytes da imagem, lidos pelo serviço com a conta do dono (o ajudante, da conta
    /// do sistema, nunca abre arquivo).
    ClipFiles {
        paths: Vec<String>,
        png: Option<Vec<u8>>,
    },
    /// Liga ou desliga a captura do som.
    Audio(bool),
    /// Liga ou desliga o resumo por segundo da janela "Estatísticas".
    Stats(bool),
}

/// Do ajudante para o serviço.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FromHelper {
    /// Primeira mensagem: o número do processo do ajudante.
    Ready {
        pid: u32,
    },
    /// Mensagens de um lote, na ordem; `BatchEnd` fecha o lote e diz de qual rodada ele é.
    Text(String),
    Binary(Vec<u8>),
    BatchEnd {
        epoch: u32,
    },
    /// Monitores e o mostrado agora (`encode_view`).
    View(Vec<u8>),
    /// Arquivos que o dono copiou no desktop (caminhos), parte de um lote.
    Files(Vec<String>),
    /// A área de transferência mudou e o ajudante não leu nada: o serviço olha com a conta do
    /// dono (o ajudante não enxerga listas de arquivos).
    ClipProbe,
    /// Um quadro de som já pronto para a página (`proto::audio_frame`), fora dos lotes do vídeo.
    Audio(Vec<u8>),
}

/// Caminhos separados por `\0` (um caminho do Windows nunca tem `\0`).
fn encode_paths(paths: &[String]) -> Vec<u8> {
    paths.join("\0").into_bytes()
}

fn decode_paths(p: &[u8]) -> Result<Vec<String>, IpcError> {
    let s = std::str::from_utf8(p).map_err(|_| IpcError::Malformed)?;
    let v: Vec<String> = s.split('\0').map(String::from).collect();
    if v.iter().any(|x| x.is_empty()) {
        return Err(IpcError::Malformed);
    }
    Ok(v)
}

fn frame(kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(HEAD + payload.len());
    v.push(kind);
    v.extend((payload.len() as u32).to_le_bytes());
    v.extend_from_slice(payload);
    v
}

fn u32_of(p: &[u8]) -> Result<u32, IpcError> {
    let a: [u8; 4] = p.try_into().map_err(|_| IpcError::Malformed)?;
    Ok(u32::from_le_bytes(a))
}

fn empty(p: &[u8]) -> Result<(), IpcError> {
    if p.is_empty() {
        Ok(())
    } else {
        Err(IpcError::Malformed)
    }
}

impl ToHelper {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            ToHelper::Start { monitor, epoch } => {
                let mut p = monitor.to_le_bytes().to_vec();
                p.extend(epoch.to_le_bytes());
                frame(0x01, &p)
            }
            ToHelper::Select(m) => frame(0x02, &m.to_le_bytes()),
            ToHelper::Keyframe => frame(0x03, &[]),
            ToHelper::Drained => frame(0x04, &[]),
            ToHelper::Stop => frame(0x05, &[]),
            ToHelper::Inject(b) => frame(0x06, b),
            ToHelper::Lock => frame(0x07, &[]),
            ToHelper::Awake(on) => frame(0x08, &[*on as u8]),
            ToHelper::Clip(t) => frame(0x09, t.as_bytes()),
            ToHelper::ClipFiles { paths, png } => {
                // tamanho da imagem (u32, 0 = sem imagem), a imagem e os caminhos
                let img = png.as_deref().unwrap_or(&[]);
                let mut p = (img.len() as u32).to_le_bytes().to_vec();
                p.extend_from_slice(img);
                p.extend(encode_paths(paths));
                frame(0x0A, &p)
            }
            ToHelper::Audio(on) => frame(0x0B, &[*on as u8]),
            ToHelper::Stats(on) => frame(0x0C, &[*on as u8]),
        }
    }

    pub fn decode(kind: u8, p: &[u8]) -> Result<ToHelper, IpcError> {
        Ok(match kind {
            0x01 if p.len() == 8 => ToHelper::Start {
                monitor: u32_of(&p[0..4])?,
                epoch: u32_of(&p[4..8])?,
            },
            0x01 => return Err(IpcError::Malformed),
            0x02 => ToHelper::Select(u32_of(p)?),
            0x03 => empty(p).map(|_| ToHelper::Keyframe)?,
            0x04 => empty(p).map(|_| ToHelper::Drained)?,
            0x05 => empty(p).map(|_| ToHelper::Stop)?,
            0x06 => ToHelper::Inject(p.to_vec()),
            0x07 => empty(p).map(|_| ToHelper::Lock)?,
            0x08 => match p {
                [0] => ToHelper::Awake(false),
                [1] => ToHelper::Awake(true),
                _ => return Err(IpcError::Malformed),
            },
            0x09 => ToHelper::Clip(String::from_utf8(p.to_vec()).map_err(|_| IpcError::Malformed)?),
            0x0A => {
                let n = u32_of(p.get(0..4).ok_or(IpcError::Malformed)?)? as usize;
                let img = p.get(4..4 + n).ok_or(IpcError::Malformed)?;
                ToHelper::ClipFiles {
                    paths: decode_paths(&p[4 + n..])?,
                    png: (n > 0).then(|| img.to_vec()),
                }
            }
            0x0B => match p {
                [0] => ToHelper::Audio(false),
                [1] => ToHelper::Audio(true),
                _ => return Err(IpcError::Malformed),
            },
            0x0C => match p {
                [0] => ToHelper::Stats(false),
                [1] => ToHelper::Stats(true),
                _ => return Err(IpcError::Malformed),
            },
            k => return Err(IpcError::UnknownKind(k)),
        })
    }
}

impl FromHelper {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            FromHelper::Ready { pid } => frame(0x80, &pid.to_le_bytes()),
            FromHelper::Text(t) => frame(0x81, t.as_bytes()),
            FromHelper::Binary(b) => frame(0x82, b),
            FromHelper::BatchEnd { epoch } => frame(0x83, &epoch.to_le_bytes()),
            FromHelper::View(b) => frame(0x84, b),
            FromHelper::Files(v) => frame(0x85, &encode_paths(v)),
            FromHelper::ClipProbe => frame(0x86, &[]),
            FromHelper::Audio(b) => frame(0x87, b),
        }
    }

    pub fn decode(kind: u8, p: &[u8]) -> Result<FromHelper, IpcError> {
        Ok(match kind {
            0x80 => FromHelper::Ready { pid: u32_of(p)? },
            0x81 => {
                FromHelper::Text(String::from_utf8(p.to_vec()).map_err(|_| IpcError::Malformed)?)
            }
            0x82 => FromHelper::Binary(p.to_vec()),
            0x83 => FromHelper::BatchEnd { epoch: u32_of(p)? },
            0x84 => FromHelper::View(p.to_vec()),
            0x85 => FromHelper::Files(decode_paths(p)?),
            0x86 => empty(p).map(|_| FromHelper::ClipProbe)?,
            0x87 => FromHelper::Audio(p.to_vec()),
            k => return Err(IpcError::UnknownKind(k)),
        })
    }
}

/// Junta os bytes que chegam do canal e devolve um quadro inteiro por vez.
#[derive(Default)]
pub struct FrameReader {
    buf: Vec<u8>,
}

impl FrameReader {
    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// Quantos bytes esperam um quadro completar.
    pub fn buffered(&self) -> usize {
        self.buf.len()
    }

    /// O próximo quadro inteiro; `Ok(None)` se ainda falta chegar parte dele. Um quadro maior
    /// que o limite é erro assim que o cabeçalho chega: o canal deve ser fechado.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Result<Option<(u8, Vec<u8>)>, IpcError> {
        if self.buf.len() < HEAD {
            return Ok(None);
        }
        let len = u32::from_le_bytes([self.buf[1], self.buf[2], self.buf[3], self.buf[4]]) as usize;
        if len > MAX_FRAME {
            self.buf.clear();
            return Err(IpcError::TooBig(len));
        }
        if self.buf.len() < HEAD + len {
            return Ok(None);
        }
        let kind = self.buf[0];
        let payload = self.buf[HEAD..HEAD + len].to_vec();
        self.buf.drain(..HEAD + len);
        Ok(Some((kind, payload)))
    }

    /// O canal fechou: sobrar um pedaço de quadro é erro.
    pub fn finish(&self) -> Result<(), IpcError> {
        if self.buf.is_empty() {
            Ok(())
        } else {
            Err(IpcError::Truncated)
        }
    }
}

const MONITOR_BYTES: usize = 21;

/// Monitores, o mostrado agora e se a tela à vista é uma tela segura (login, bloqueio,
/// UAC), para `FromHelper::View`.
pub fn encode_view(layout: &Layout, monitor: u32, secure: bool) -> Vec<u8> {
    let mut v = Vec::with_capacity(9 + MONITOR_BYTES * layout.monitors.len());
    v.push(secure as u8);
    v.extend(monitor.to_le_bytes());
    v.extend((layout.monitors.len() as u32).to_le_bytes());
    for m in &layout.monitors {
        v.extend(m.id.to_le_bytes());
        v.extend(m.x.to_le_bytes());
        v.extend(m.y.to_le_bytes());
        v.extend(m.w.to_le_bytes());
        v.extend(m.h.to_le_bytes());
        v.push(m.primary as u8);
    }
    v
}

pub fn decode_view(p: &[u8]) -> Result<(Layout, u32, bool), IpcError> {
    if p.len() < 9 {
        return Err(IpcError::Malformed);
    }
    let secure = match p[0] {
        0 => false,
        1 => true,
        _ => return Err(IpcError::Malformed),
    };
    let p = &p[1..];
    let monitor = u32_of(&p[0..4])?;
    let n = u32_of(&p[4..8])? as usize;
    let rest = &p[8..];
    if n.checked_mul(MONITOR_BYTES) != Some(rest.len()) {
        return Err(IpcError::Malformed);
    }
    let i32_of = |b: &[u8]| u32_of(b).map(|v| v as i32);
    let monitors = rest
        .as_chunks::<MONITOR_BYTES>()
        .0
        .iter()
        .map(|c| {
            Ok(Monitor {
                id: u32_of(&c[0..4])?,
                x: i32_of(&c[4..8])?,
                y: i32_of(&c[8..12])?,
                w: u32_of(&c[12..16])?,
                h: u32_of(&c[16..20])?,
                primary: match c[20] {
                    0 => false,
                    1 => true,
                    _ => return Err(IpcError::Malformed),
                },
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((Layout { monitors }, monitor, secure))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_ida_e_volta() {
        assert_eq!(ToHelper::decode(0x0C, &[1]), Ok(ToHelper::Stats(true)));
        assert_eq!(ToHelper::decode(0x0C, &[0]), Ok(ToHelper::Stats(false)));
        assert_eq!(ToHelper::decode(0x0C, &[2]), Err(IpcError::Malformed));
        let f = ToHelper::Stats(true).encode();
        assert_eq!(ToHelper::decode(f[0], &f[5..]), Ok(ToHelper::Stats(true)));
    }
    use crate::geometry::{Layout, Monitor};

    fn all_to_helper() -> Vec<ToHelper> {
        vec![
            ToHelper::Start {
                monitor: 2,
                epoch: 9,
            },
            ToHelper::Select(1),
            ToHelper::Keyframe,
            ToHelper::Drained,
            ToHelper::Stop,
            ToHelper::Inject(vec![1, 2, 3]),
            ToHelper::Lock,
            ToHelper::Awake(true),
            ToHelper::Awake(false),
            ToHelper::Audio(true),
            ToHelper::Audio(false),
        ]
    }

    fn all_from_helper() -> Vec<FromHelper> {
        vec![
            FromHelper::Ready { pid: 4242 },
            FromHelper::Text("{\"t\":\"hello\"}".into()),
            FromHelper::Binary(vec![9; 100]),
            FromHelper::BatchEnd { epoch: 3 },
            FromHelper::View(vec![7, 7]),
            FromHelper::Files(vec!["C:\\a ção.txt".into(), "D:\\b".into()]),
            FromHelper::ClipProbe,
            FromHelper::Audio(vec![5, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 9]),
        ]
    }

    fn read_all(bytes: &[u8]) -> Vec<(u8, Vec<u8>)> {
        let mut r = FrameReader::default();
        r.push(bytes);
        let mut out = Vec::new();
        while let Some(f) = r.next().unwrap() {
            out.push(f);
        }
        r.finish().unwrap();
        out
    }

    #[test]
    fn audio_vai_e_volta_pelo_canal() {
        for m in [ToHelper::Audio(true), ToHelper::Audio(false)] {
            let f = read_all(&m.encode());
            assert_eq!(ToHelper::decode(f[0].0, &f[0].1), Ok(m));
        }
        assert_eq!(ToHelper::decode(0x0B, &[2]), Err(IpcError::Malformed));
        let a = FromHelper::Audio(vec![5; 30]);
        let f = read_all(&a.encode());
        assert_eq!(f[0].0, 0x87);
        assert_eq!(FromHelper::decode(f[0].0, &f[0].1), Ok(a));
    }

    #[test]
    fn texto_da_area_de_transferencia_vai_ao_ajudante() {
        let m = ToHelper::Clip("ação 😀".into());
        let f = read_all(&m.encode());
        assert_eq!(f.len(), 1);
        assert_eq!(ToHelper::decode(f[0].0, &f[0].1), Ok(m));
        assert_eq!(ToHelper::decode(0x09, &[0xff]), Err(IpcError::Malformed));
    }

    #[test]
    fn clip_files_e_files_vao_e_voltam() {
        let m = ToHelper::ClipFiles {
            paths: vec!["C:\\x\\a.png".into(), "C:\\b ç.txt".into()],
            png: None,
        };
        let f = read_all(&m.encode());
        assert_eq!(f[0].0, 0x0A);
        assert_eq!(ToHelper::decode(f[0].0, &f[0].1), Ok(m));
        let m = FromHelper::Files(vec!["C:\\a".into()]);
        let f = read_all(&m.encode());
        assert_eq!(f[0].0, 0x85);
        assert_eq!(FromHelper::decode(f[0].0, &f[0].1), Ok(m));
    }

    #[test]
    fn clip_files_leva_os_bytes_da_imagem() {
        let m = ToHelper::ClipFiles {
            paths: vec!["C:\\a.png".into()],
            png: Some(vec![0x89, b'P', b'N', b'G', 0, 1, 2]),
        };
        let f = read_all(&m.encode());
        assert_eq!(ToHelper::decode(f[0].0, &f[0].1), Ok(m));
    }

    #[test]
    fn caminho_vazio_ou_utf8_invalido_e_recusado() {
        assert_eq!(ToHelper::decode(0x0A, &[]), Err(IpcError::Malformed));
        assert_eq!(
            ToHelper::decode(0x0A, b"\0\0\0\0a\0\0b"),
            Err(IpcError::Malformed)
        );
        assert_eq!(
            ToHelper::decode(0x0A, b"\0\0\0\0\xff"),
            Err(IpcError::Malformed)
        );
        assert_eq!(
            ToHelper::decode(0x0A, b"\x09\0\0\0ab"),
            Err(IpcError::Malformed)
        );
        assert_eq!(FromHelper::decode(0x85, &[]), Err(IpcError::Malformed));
    }

    #[test]
    fn mensagens_ao_ajudante_vao_e_voltam() {
        for m in all_to_helper() {
            let frames = read_all(&m.encode());
            assert_eq!(frames.len(), 1);
            let (k, p) = &frames[0];
            assert_eq!(ToHelper::decode(*k, p).unwrap(), m);
        }
    }

    #[test]
    fn mensagens_do_ajudante_vao_e_voltam() {
        for m in all_from_helper() {
            let frames = read_all(&m.encode());
            let (k, p) = &frames[0];
            assert_eq!(FromHelper::decode(*k, p).unwrap(), m);
        }
    }

    #[test]
    fn quadros_chegam_aos_pedacos_e_varios_de_uma_vez() {
        let mut bytes = Vec::new();
        for m in all_from_helper() {
            bytes.extend(m.encode());
        }
        let mut r = FrameReader::default();
        let mut got = Vec::new();
        for b in bytes.chunks(3) {
            r.push(b);
            while let Some((k, p)) = r.next().unwrap() {
                got.push(FromHelper::decode(k, &p).unwrap());
            }
        }
        r.finish().unwrap();
        assert_eq!(got, all_from_helper());
    }

    #[test]
    fn quadro_grande_demais_e_erro_sem_esperar_o_conteudo() {
        let mut r = FrameReader::default();
        let mut head = vec![0x82];
        head.extend(((MAX_FRAME + 1) as u32).to_le_bytes());
        r.push(&head);
        assert_eq!(r.next(), Err(IpcError::TooBig(MAX_FRAME + 1)));
        // o leitor não guardou espaço para o conteúdo prometido
        assert!(r.buffered() < 16);
    }

    #[test]
    fn quadro_cortado_no_fim_do_canal_e_erro() {
        let mut bytes = FromHelper::Binary(vec![1; 50]).encode();
        bytes.truncate(20);
        let mut r = FrameReader::default();
        r.push(&bytes);
        assert_eq!(r.next(), Ok(None));
        assert_eq!(r.finish(), Err(IpcError::Truncated));
    }

    #[test]
    fn tipo_desconhecido_e_conteudo_errado_sao_erro() {
        assert_eq!(
            ToHelper::decode(0x7f, &[]),
            Err(IpcError::UnknownKind(0x7f))
        );
        assert_eq!(
            FromHelper::decode(0x01, &[]),
            Err(IpcError::UnknownKind(0x01))
        );
        // Start sem o número do monitor, texto que não é UTF-8, Awake com valor estranho
        assert_eq!(ToHelper::decode(0x01, &[1, 2]), Err(IpcError::Malformed));
        assert_eq!(
            FromHelper::decode(0x81, &[0xff, 0xfe]),
            Err(IpcError::Malformed)
        );
        assert_eq!(ToHelper::decode(0x08, &[2]), Err(IpcError::Malformed));
        assert_eq!(ToHelper::decode(0x03, &[1]), Err(IpcError::Malformed));
    }

    #[test]
    fn monitores_vao_e_voltam() {
        let layout = Layout {
            monitors: vec![
                Monitor {
                    id: 1,
                    x: 0,
                    y: 0,
                    w: 2560,
                    h: 1440,
                    primary: true,
                },
                Monitor {
                    id: 2,
                    x: -1920,
                    y: -164,
                    w: 1920,
                    h: 1200,
                    primary: false,
                },
            ],
        };
        let p = encode_view(&layout, 2, false);
        assert_eq!(decode_view(&p), Ok((layout.clone(), 2, false)));
        let s = encode_view(&layout, 1, true);
        assert_eq!(decode_view(&s), Ok((layout, 1, true)));
        assert_eq!(decode_view(&p[..p.len() - 1]), Err(IpcError::Malformed));
        let mut odd = p.clone();
        odd[0] = 7;
        assert_eq!(decode_view(&odd), Err(IpcError::Malformed));
        // uma contagem enorme não reserva memória à toa
        let mut bad = vec![0u8];
        bad.extend(1u32.to_le_bytes());
        bad.extend(u32::MAX.to_le_bytes());
        assert_eq!(decode_view(&bad), Err(IpcError::Malformed));
    }
}
