//! Общие кусочки для .docx/.xlsx: это ZIP с XML внутри.

use std::collections::HashMap;
use std::io::{Cursor, Read, Write};

pub struct Package {
    pub bytes: Vec<u8>,
}

impl Package {
    pub fn open(path: &std::path::Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("Не удалось прочитать файл: {e}"))?;
        zip::ZipArchive::new(Cursor::new(&bytes)).map_err(|_| "Файл повреждён или это не формат Office 2007+".to_string())?;
        Ok(Self { bytes })
    }

    pub fn read(&self, name: &str) -> Option<String> {
        let mut z = zip::ZipArchive::new(Cursor::new(&self.bytes)).ok()?;
        let mut f = z.by_name(name).ok()?;
        let mut s = String::new();
        f.read_to_string(&mut s).ok()?;
        Some(s)
    }

    /// Новый архив: все части как были (без пережатия), кроме заменённых
    pub fn rewrite(&self, replace: &HashMap<String, String>) -> Result<Vec<u8>, String> {
        let mut z = zip::ZipArchive::new(Cursor::new(&self.bytes)).map_err(|e| e.to_string())?;
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opt = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for i in 0..z.len() {
            let f = z.by_index_raw(i).map_err(|e| e.to_string())?;
            let name = f.name().map_err(|e| e.to_string())?.to_string();
            if let Some(new) = replace.get(&name) {
                drop(f);
                out.start_file(name, opt).map_err(|e| e.to_string())?;
                out.write_all(new.as_bytes()).map_err(|e| e.to_string())?;
            } else {
                out.raw_copy_file(f).map_err(|e| e.to_string())?;
            }
        }
        Ok(out.finish().map_err(|e| e.to_string())?.into_inner())
    }
}

/// Собрать новый архив из частей
pub fn build(parts: &[(&str, String)]) -> Result<Vec<u8>, String> {
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opt = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, body) in parts {
        out.start_file(*name, opt).map_err(|e| e.to_string())?;
        out.write_all(body.as_bytes()).map_err(|e| e.to_string())?;
    }
    Ok(out.finish().map_err(|e| e.to_string())?.into_inner())
}

/// Экранирование текста для XML (и выкидываем управляющие символы, которые XML не допускает)
pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\t' | '\n' | '\r' => o.push(c),
            c if (c as u32) < 0x20 => {}
            c => o.push(c),
        }
    }
    o
}

#[cfg(test)]
mod tests {
    #[test]
    fn esc_works() {
        assert_eq!(super::esc("a<b & \"c\"\u{1}"), "a&lt;b &amp; &quot;c&quot;");
    }
}
