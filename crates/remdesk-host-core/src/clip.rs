//! Área de transferência: o que é comum aos dois lados (sem Windows).

/// Põe as quebras de linha no jeito do Windows (`\r\n`), venham como vierem.
pub fn to_windows_newlines(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\n', "\r\n")
}

/// O último texto que passou pela área de transferência, em qualquer direção: o que acabou
/// de vir da página não volta para ela, e o mesmo texto regravado não vai duas vezes.
#[derive(Default)]
pub struct ClipMemory {
    last: Option<String>,
    /// Os arquivos que a página mandou por último; valem uma vez só (o dono pode copiar os
    /// mesmos arquivos de novo de propósito).
    page_files: Option<Vec<String>>,
}

impl ClipMemory {
    pub const fn new() -> Self {
        ClipMemory {
            last: None,
            page_files: None,
        }
    }

    /// Os arquivos que a página mandou e que foram postos no desktop.
    pub fn from_page_files(&mut self, paths: &[String]) {
        self.page_files = Some(paths.to_vec());
    }

    /// O desktop tem estes arquivos copiados: `true` se eles devem ir à página (não são os que
    /// acabaram de vir dela).
    pub fn desktop_files_changed(&mut self, paths: &[String]) -> bool {
        match self.page_files.take() {
            Some(p) if p == paths => false,
            _ => true,
        }
    }

    /// O texto que a página mandou e que foi posto no desktop.
    pub fn from_page(&mut self, text: &str) {
        self.last = Some(text.to_string());
    }

    /// O desktop tem este texto: `true` se ele deve ir à página (é diferente do último).
    pub fn desktop_changed(&mut self, text: &str) -> bool {
        if self.last.as_deref() == Some(text) {
            return false;
        }
        self.last = Some(text.to_string());
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arquivos_da_pagina_nao_voltam_uma_vez() {
        let mut m = ClipMemory::new();
        m.from_page_files(&["C:/a".into()]);
        assert!(!m.desktop_files_changed(&["C:/a".into()]));
        assert!(m.desktop_files_changed(&["C:/a".into()]));
    }

    #[test]
    fn mesma_copia_do_dono_vale_de_novo() {
        let mut m = ClipMemory::new();
        assert!(m.desktop_files_changed(&["C:/b".into()]));
        assert!(m.desktop_files_changed(&["C:/b".into()]));
        m.from_page_files(&["C:/a".into()]);
        assert!(m.desktop_files_changed(&["C:/c".into()]));
    }

    #[test]
    fn quebras_de_linha_viram_as_do_windows() {
        assert_eq!(to_windows_newlines("a\nb\r\nc\n"), "a\r\nb\r\nc\r\n");
        assert_eq!(to_windows_newlines("sem quebra"), "sem quebra");
    }

    #[test]
    fn o_que_veio_da_pagina_nao_volta() {
        let mut m = ClipMemory::new();
        m.from_page("x\r\ny");
        assert!(!m.desktop_changed("x\r\ny"));
        assert!(m.desktop_changed("novo"));
    }

    #[test]
    fn o_mesmo_texto_do_desktop_vai_uma_vez_so() {
        let mut m = ClipMemory::new();
        assert!(m.desktop_changed("a"));
        assert!(!m.desktop_changed("a"));
        assert!(m.desktop_changed("b"));
        assert!(m.desktop_changed("a"));
    }
}
