//! Endereço MAC: leitura e escrita.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Endereço físico de uma placa de rede.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MacAddr(pub [u8; 6]);

/// O texto não é um MAC em nenhum dos formatos aceitos.
#[derive(Debug, PartialEq, Eq)]
pub struct MacParseError;

impl fmt::Display for MacParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MAC inválido. Exemplo: AA:BB:CC:DD:EE:FF")
    }
}

impl std::error::Error for MacParseError {}

impl FromStr for MacAddr {
    type Err = MacParseError;

    /// Aceita `AA:BB:CC:DD:EE:FF`, `AA-BB-CC-DD-EE-FF` e `AABBCCDDEEFF`,
    /// em maiúsculas ou minúsculas, com espaços nas pontas. Não aceita
    /// separadores misturados.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.trim();
        let hex: String = match (s.contains(':'), s.contains('-')) {
            (true, true) => return Err(MacParseError),
            (true, false) => split_pairs(s, ':')?,
            (false, true) => split_pairs(s, '-')?,
            (false, false) => s.to_string(),
        };
        if hex.len() != 12 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(MacParseError);
        }
        let mut out = [0u8; 6];
        for (i, byte) in out.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).map_err(|_| MacParseError)?;
        }
        Ok(MacAddr(out))
    }
}

/// Junta os pares separados por `sep`, exigindo exatamente seis pares de dois caracteres.
fn split_pairs(s: &str, sep: char) -> Result<String, MacParseError> {
    let parts: Vec<&str> = s.split(sep).collect();
    if parts.len() != 6 || parts.iter().any(|p| p.len() != 2) {
        return Err(MacParseError);
    }
    Ok(parts.concat())
}

impl fmt::Display for MacAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let b = self.0;
        write!(
            f,
            "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
            b[0], b[1], b[2], b[3], b[4], b[5]
        )
    }
}

impl Serialize for MacAddr {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for MacAddr {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_tres_formatos() {
        let m = MacAddr([0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF]);
        assert_eq!("AA:BB:CC:DD:EE:FF".parse(), Ok(m));
        assert_eq!("aa-bb-cc-dd-ee-ff".parse(), Ok(m));
        assert_eq!("AABBCCDDEEFF".parse(), Ok(m));
        assert_eq!("  aa:bb:cc:dd:ee:ff ".parse(), Ok(m));
    }

    #[test]
    fn recusa_invalidos() {
        for s in [
            "",
            "AA:BB:CC:DD:EE",
            "AA:BB:CC:DD:EE:FF:00",
            "GG:BB:CC:DD:EE:FF",
            "AA:BB-CC:DD:EE:FF",
            "AABBCCDDEEF",
        ] {
            assert_eq!(s.parse::<MacAddr>(), Err(MacParseError), "{s}");
        }
    }

    #[test]
    fn escreve_maiusculo_com_dois_pontos() {
        assert_eq!(
            MacAddr([0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0x0f]).to_string(),
            "AA:BB:CC:DD:EE:0F"
        );
    }

    #[test]
    fn serde_ida_e_volta() {
        let m: MacAddr = serde_json::from_str("\"aa-bb-cc-dd-ee-ff\"").unwrap();
        assert_eq!(serde_json::to_string(&m).unwrap(), "\"AA:BB:CC:DD:EE:FF\"");
    }
}
