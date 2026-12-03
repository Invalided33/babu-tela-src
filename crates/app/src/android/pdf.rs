//! A PDF presented in a call: on Windows, Windows' own reader draws it. Not
//! on the phone yet (PdfRenderer is next): opening one says so.

use std::path::Path;

pub struct Pdf {
    count: usize,
    size: [u32; 2],
}

impl Pdf {
    pub fn open(_path: &Path) -> Result<Pdf, String> {
        Err("Apresentar PDF ainda não funciona no celular. Use um .pptx.".into())
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    pub fn draw(&self, _k: usize) -> Result<Vec<u8>, String> {
        Err("PDF".into())
    }
}
