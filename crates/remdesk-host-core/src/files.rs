//! Passar arquivos: as regras sem Windows nem rede (nome, limite, oferta e autorização).

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::Serialize;

/// O maior arquivo que passa, nas duas direções: sem limite (pedido do dono). Os arquivos vão
/// em pedaços direto para o disco, sem ficar na memória.
pub const MAX_FILE: u64 = u64::MAX;

/// Quanto tempo uma autorização de download vale.
pub const TICKET_TTL: Duration = Duration::from_secs(60);

/// O nome mais comprido que o RemDesk grava, em unidades UTF-16 (o Windows aceita 255 num
/// pedaço de caminho; sobra espaço para o " (2)" e o ".remdesk-parte").
const MAX_NAME_UNITS: usize = 200;

const RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "COM0", "COM1", "COM2", "COM3", "COM4",
    "COM5", "COM6", "COM7", "COM8", "COM9", "COM¹", "COM²", "COM³", "LPT0", "LPT1", "LPT2", "LPT3",
    "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9", "LPT¹", "LPT²", "LPT³",
];

/// O nome que veio da página, pronto para virar arquivo dentro da pasta do RemDesk: sem
/// caminho, sem os caracteres que o Windows recusa, sem nome reservado, sem ponto ou espaço no
/// fim, nunca vazio e nunca comprido demais (a extensão fica).
pub fn sanitize_name(raw: &str) -> String {
    let base = raw.rsplit(['\\', '/']).next().unwrap_or("");
    let mut s: String = base
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = s.trim_end_matches(['.', ' ']).trim_start().to_string();
    s = if trimmed.is_empty() {
        "arquivo".to_string()
    } else {
        trimmed
    };
    let stem = s.split('.').next().unwrap_or("").trim_end();
    if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(stem)) {
        s.insert(0, '_');
    }
    shorten(&s)
}

fn shorten(s: &str) -> String {
    if s.encode_utf16().count() <= MAX_NAME_UNITS {
        return s.to_string();
    }
    let (stem, ext) = match s.rfind('.') {
        Some(i) if i > 0 && s.len() - i <= 20 => (&s[..i], &s[i..]),
        _ => (s, ""),
    };
    let room = MAX_NAME_UNITS - ext.encode_utf16().count();
    let mut out = String::new();
    let mut units = 0;
    for c in stem.chars() {
        units += c.len_utf16();
        if units > room {
            break;
        }
        out.push(c);
    }
    out + ext
}

/// O primeiro nome livre: `nome.ext`, `nome (2).ext`, `nome (3).ext`…
pub fn unique_name(name: &str, exists: impl Fn(&str) -> bool) -> String {
    if !exists(name) {
        return name.to_string();
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (2..)
        .map(|n| format!("{stem} ({n}){ext}"))
        .find(|c| !exists(c))
        .expect("algum nome está livre")
}

/// Um item copiado no desktop, como o `UserFiles::stat` o viu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub is_dir: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct OfferItem {
    pub id: u32,
    pub name: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TooBig {
    pub name: String,
    pub size: u64,
}

/// O que a página recebe quando o dono copia arquivos no desktop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub files: Vec<OfferItem>,
    pub dirs: u32,
    pub too_big: Vec<TooBig>,
}

struct Offered {
    path: PathBuf,
    name: String,
    size: u64,
}

struct Ticket {
    id: u32,
    session: String,
    until: Instant,
}

/// Os arquivos oferecidos à página e as autorizações de download.
#[derive(Default)]
pub struct Offers {
    next_id: u32,
    items: HashMap<u32, Offered>,
    tickets: HashMap<String, Ticket>,
}

impl Offers {
    pub fn new() -> Offers {
        Offers::default()
    }

    /// Troca a oferta anterior inteira pela destes itens.
    pub fn offer(&mut self, entries: Vec<Entry>) -> Offer {
        self.clear();
        let mut out = Offer {
            files: Vec::new(),
            dirs: 0,
            too_big: Vec::new(),
        };
        for e in entries {
            if e.is_dir {
                out.dirs += 1;
            } else if e.size > MAX_FILE {
                out.too_big.push(TooBig {
                    name: e.name,
                    size: e.size,
                });
            } else {
                self.next_id = self.next_id.wrapping_add(1);
                let id = self.next_id;
                out.files.push(OfferItem {
                    id,
                    name: e.name.clone(),
                    size: e.size,
                });
                self.items.insert(
                    id,
                    Offered {
                        path: e.path,
                        name: e.name,
                        size: e.size,
                    },
                );
            }
        }
        out
    }

    /// O caminho e o tamanho oferecidos do item `id`.
    pub fn item(&self, id: u32) -> Option<(PathBuf, u64)> {
        self.items.get(&id).map(|o| (o.path.clone(), o.size))
    }

    /// Uma autorização de uso único para baixar o item `id`, presa à sessão.
    pub fn ticket(&mut self, id: u32, session: &str, now: Instant) -> Option<String> {
        if !self.items.contains_key(&id) {
            return None;
        }
        self.tickets.retain(|_, t| t.until > now);
        let mut b = [0u8; 32];
        getrandom::fill(&mut b).expect("o Windows não entregou números aleatórios");
        let key: String = b.iter().map(|x| format!("{x:02x}")).collect();
        self.tickets.insert(
            key.clone(),
            Ticket {
                id,
                session: session.to_string(),
                until: now + TICKET_TTL,
            },
        );
        Some(key)
    }

    /// Gasta a autorização: caminho, nome, tamanho e o código da sessão que a pediu.
    pub fn redeem(&mut self, ticket: &str, now: Instant) -> Option<(PathBuf, String, u64, String)> {
        let t = self.tickets.remove(ticket)?;
        if now > t.until {
            return None;
        }
        let o = self.items.get(&t.id)?;
        Some((o.path.clone(), o.name.clone(), o.size, t.session))
    }

    /// Esquece a oferta e as autorizações (a sessão mudou).
    pub fn clear(&mut self) {
        self.items.clear();
        self.tickets.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    fn entry(name: &str, size: u64, is_dir: bool) -> Entry {
        Entry {
            path: PathBuf::from("C:/x").join(name),
            name: name.to_string(),
            size,
            is_dir,
        }
    }

    #[test]
    fn nome_sem_caminho_nem_caracteres_proibidos() {
        assert_eq!(sanitize_name(r"..\..\pasta/a:b*c?.txt"), "a_b_c_.txt");
    }

    #[test]
    fn nome_reservado_ganha_sublinhado() {
        assert_eq!(sanitize_name("con.txt"), "_con.txt");
        assert_eq!(sanitize_name("COM1"), "_COM1");
    }

    #[test]
    fn pontos_e_espacos_no_fim_saem_e_vazio_vira_arquivo() {
        assert_eq!(sanitize_name("relatorio. . "), "relatorio");
        assert_eq!(sanitize_name(" ..."), "arquivo");
    }

    #[test]
    fn nome_comprido_mantem_a_extensao() {
        let n = sanitize_name(&format!("{}.xlsx", "á".repeat(300)));
        assert!(
            n.ends_with(".xlsx") && n.encode_utf16().count() <= 200,
            "{n}"
        );
    }

    #[test]
    fn acento_e_emoji_ficam() {
        assert_eq!(sanitize_name("ação 😀.csv"), "ação 😀.csv");
    }

    #[test]
    fn nome_repetido_ganha_numero() {
        let tem = |n: &str| n == "a.txt" || n == "a (2).txt";
        assert_eq!(unique_name("a.txt", tem), "a (3).txt");
        assert_eq!(unique_name("b", |_| false), "b");
        assert_eq!(unique_name("b", |n| n == "b"), "b (2)");
    }

    #[test]
    fn oferta_separa_pastas_e_nao_limita_o_tamanho() {
        let mut o = Offers::new();
        let r = o.offer(vec![
            entry("a.csv", 10, false),
            entry("p", 0, true),
            entry("g.zip", 5 << 30, false),
        ]);
        assert_eq!(r.files.len(), 2);
        assert_eq!(r.files[1].name, "g.zip");
        assert_eq!(r.dirs, 1);
        assert!(r.too_big.is_empty());
    }

    #[test]
    fn autorizacao_vale_uma_vez_e_60_segundos() {
        let (mut o, t0) = (Offers::new(), Instant::now());
        let id = o.offer(vec![entry("a.csv", 10, false)]).files[0].id;
        let t = o.ticket(id, "sess", t0).unwrap();
        let (path, name, size, sess) = o.redeem(&t, t0 + Duration::from_secs(59)).unwrap();
        assert_eq!((name.as_str(), size, sess.as_str()), ("a.csv", 10, "sess"));
        assert_eq!(path, PathBuf::from("C:/x/a.csv"));
        assert!(o.redeem(&t, t0).is_none());
        let t2 = o.ticket(id, "sess", t0).unwrap();
        assert!(o
            .redeem(&t2, t0 + TICKET_TTL + Duration::from_millis(1))
            .is_none());
    }

    #[test]
    fn item_da_oferta_diz_caminho_e_tamanho() {
        let mut o = Offers::new();
        let id = o.offer(vec![entry("a.csv", 7, false)]).files[0].id;
        assert_eq!(o.item(id), Some((PathBuf::from("C:/x/a.csv"), 7)));
        assert_eq!(o.item(id + 1), None);
    }

    #[test]
    fn nomes_reservados_com_zero_e_console() {
        assert_eq!(sanitize_name("COM0.txt"), "_COM0.txt");
        assert_eq!(sanitize_name("conin$"), "_conin$");
    }

    #[test]
    fn oferta_nova_derruba_a_antiga() {
        let mut o = Offers::new();
        let id = o.offer(vec![entry("a.csv", 1, false)]).files[0].id;
        let id2 = o.offer(vec![entry("b.csv", 1, false)]).files[0].id;
        assert_ne!(id, id2);
        assert!(o.ticket(id, "s", Instant::now()).is_none());
        o.clear();
        assert!(o.ticket(id2, "s", Instant::now()).is_none());
    }
}
