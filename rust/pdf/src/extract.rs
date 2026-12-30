//! Texto y tablas desde PDF / TXT hacia `Document` (port de `extract.py`).

use crate::layout::{read_page, Char, Layout};
use crate::pdfium::{self, Doc, PdfError, PdfiumLibraryBindingsAccessor};
use crate::redact::{render_rgb_flags, Rgb, OCR_RENDER_FLAGS};
use crate::tables::{find_tables, Table};
use crate::words::lines_from_words;
use anonimizer_core::document::{Block, Document, Page};

pub const MIN_TEXT_CHARS: usize = 25;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OcrMode {
    Auto,
    Force,
    Off,
}

impl OcrMode {
    pub fn parse(s: &str) -> OcrMode {
        match s {
            "force" => OcrMode::Force,
            "off" => OcrMode::Off,
            _ => OcrMode::Auto,
        }
    }
}

/// Motor de OCR (parte 4), en dos pasos: la página se renderiza a `dpi` con el candado de
/// pdfium tomado, y el reconocimiento (lo lento) corre **sin** el candado, así varios hilos
/// pueden hacer OCR a la vez mientras otro lee su PDF.
pub trait OcrEngine {
    fn name(&self) -> &str;
    /// Resolución a la que el motor quiere la página.
    fn dpi(&self) -> f64;
    /// Líneas de texto de una página ya renderizada (RGB, como `pdfplumber.Page.to_image`).
    fn recognize_lines(&self, image: Rgb) -> Result<Vec<String>, String>;
    /// Como `recognize_lines`, pero termina pronto si `cancel` pasa a true (si el motor lo
    /// permite; si no, espera a que acabe la página).
    fn recognize_lines_until(&self, image: Rgb, cancel: &std::sync::atomic::AtomicBool) -> Result<Vec<String>, String> {
        let _ = cancel;
        self.recognize_lines(image)
    }
}

/// Avance: (página actual, total, etapa "text" u "ocr"). Devuelve `false` para cancelar: el
/// documento se abandona en esa página (`ExtractionError::Cancelled`).
pub type Progress<'a> = &'a mut dyn FnMut(usize, usize, &str) -> bool;

#[derive(Debug)]
pub enum ExtractionError {
    Unsupported(String),
    InvalidPdf(String),
    Cancelled,
}

impl std::fmt::Display for ExtractionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ExtractionError::Unsupported(s) => write!(f, "unsupported:{s}"),
            ExtractionError::InvalidPdf(s) => write!(f, "invalid_pdf:{s}"),
            ExtractionError::Cancelled => write!(f, "cancelled"),
        }
    }
}

impl std::error::Error for ExtractionError {}

fn suffix(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    match base.rfind('.') {
        Some(i) if i > 0 => base[i..].to_lowercase(),
        _ => String::new(),
    }
}

pub fn load_bytes(
    name: &str,
    data: &[u8],
    mode: OcrMode,
    engine: Option<&dyn OcrEngine>,
    progress: Option<Progress>,
) -> Result<Document, ExtractionError> {
    let ext = suffix(name);
    if ext == ".pdf" || data.starts_with(b"%PDF-") {
        return load_pdf(name, data, mode, engine, progress);
    }
    if matches!(ext.as_str(), ".txt" | ".md" | ".text" | "") {
        return Ok(load_text(&decode(data), name));
    }
    Err(ExtractionError::Unsupported(ext))
}

pub fn load_text(text: &str, name: &str) -> Document {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut doc = Document { name: name.into(), ..Default::default() };
    for (i, raw) in text.split('\u{c}').enumerate() {
        doc.pages.push(Page {
            number: i as u32 + 1,
            blocks: raw.split('\n').map(|l| Block::line(l.trim_end())).collect(),
            ocr: false,
            ocr_failed: false,
        });
    }
    doc
}

/// utf-8 (con o sin BOM), si no cp1252, si no latin-1 (como Python).
pub fn decode(data: &[u8]) -> String {
    let data = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data);
    if let Ok(s) = std::str::from_utf8(data) {
        return s.to_string();
    }
    // cp1252 deja sin definir 0x81, 0x8D, 0x8F, 0x90 y 0x9D: entonces latin-1.
    const CP1252: [u16; 32] = [
        0x20AC, 0, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0,
        0x017D, 0, 0, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A,
        0x0153, 0, 0x017E, 0x0178,
    ];
    let cp: Option<String> = data
        .iter()
        .map(|&b| match b {
            0x80..=0x9F => char::from_u32(CP1252[(b - 0x80) as usize] as u32).filter(|c| *c != '\0'),
            _ => Some(b as char),
        })
        .collect();
    cp.unwrap_or_else(|| data.iter().map(|&b| b as char).collect())
}

fn table_is_meaningful(rows: &[Vec<Option<String>>]) -> bool {
    if rows.len() < 2 || rows.iter().map(|r| r.len()).max().unwrap_or(0) < 2 {
        return false;
    }
    rows.iter().flatten().filter(|c| c.as_deref().is_some_and(|s| !s.trim().is_empty())).count() >= 3
}

fn clean_cell(value: &Option<String>) -> String {
    value.as_deref().map(|v| v.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default()
}

/// Bloques de una página con capa de texto: líneas fuera de tablas y tablas, en orden vertical.
pub fn page_blocks(layout: &Layout) -> Vec<Block> {
    let tables: Vec<(Table, Vec<Vec<Option<String>>>)> = find_tables(&layout.edges)
        .into_iter()
        .map(|t| {
            let rows = t.extract(&layout.chars);
            (t, rows)
        })
        .filter(|(_, rows)| table_is_meaningful(rows))
        .collect();
    let bboxes: Vec<_> = tables.iter().map(|(t, _)| t.bbox()).collect();
    let outside: Vec<Char> = if bboxes.is_empty() {
        layout.chars.clone()
    } else {
        layout
            .chars
            .iter()
            .filter(|c| {
                let cx = (c.x0 + c.x1) / 2.0;
                let cy = (c.top + c.bottom) / 2.0;
                !bboxes.iter().any(|b| b.0 <= cx && cx <= b.2 && b.1 <= cy && cy <= b.3)
            })
            .cloned()
            .collect()
    };
    let mut positioned: Vec<(f64, Block)> =
        lines_from_words(&outside).into_iter().map(|(top, text)| (top, Block::line(text))).collect();
    for ((table, rows), bbox) in tables.iter().zip(&bboxes) {
        let _ = table;
        let rows: Vec<Vec<String>> = rows
            .iter()
            .map(|r| r.iter().map(clean_cell).collect::<Vec<_>>())
            .filter(|r| r.iter().any(|c| !c.is_empty()))
            .collect();
        if !rows.is_empty() {
            positioned.push((bbox.1, Block { kind: "table".into(), text: String::new(), rows }));
        }
    }
    positioned.sort_by(|a, b| a.0.total_cmp(&b.0));
    positioned.into_iter().map(|(_, b)| b).collect()
}

fn words(text: &str) -> std::collections::HashSet<String> {
    anonimizer_core::normalize::norm(text)
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// ¿Hay alguna imagen (de cualquier tamaño) y el OCR no aportó nada sobre el texto nativo
/// (escaneo con un pie, corto o largo)? Sin imagen, que el OCR repita el texto nativo es lo
/// esperable.
fn only_native_text(page: &Page, image_fraction: f64, lines: &[String]) -> bool {
    let native: Vec<String> = page.blocks.iter().map(|b| b.flat_text()).collect();
    if native.iter().all(|t| t.trim().is_empty()) || image_fraction <= 0.0 {
        return false;
    }
    words(&lines.join("\n")).is_subset(&words(&native.join("\n")))
}

/// ¿Conviene reconocer esta página como imagen?
pub fn needs_ocr(layout: &Layout, page: &Page, mode: OcrMode) -> bool {
    if mode == OcrMode::Force || page.empty() {
        return true;
    }
    let chars: usize = page.blocks.iter().map(|b| b.flat_text().trim().chars().count()).sum();
    if chars >= MIN_TEXT_CHARS {
        return false;
    }
    image_fraction(layout) > 0.3
}

/// Parte de la página cubierta por imágenes.
pub fn image_fraction(layout: &Layout) -> f64 {
    let area = layout.width * layout.height;
    let area = if area == 0.0 { 1.0 } else { area };
    layout.image_area / area
}

fn load_pdf(
    name: &str,
    data: &[u8],
    mode: OcrMode,
    engine: Option<&dyn OcrEngine>,
    mut progress: Option<Progress>,
) -> Result<Document, ExtractionError> {
    let invalid = |e: PdfError| ExtractionError::InvalidPdf(e.0);
    let engine = if mode == OcrMode::Off { None } else { engine };
    let mut doc = Document { name: name.into(), ..Default::default() };
    let mut total;
    let mut index = 1;
    loop {
        // Tramo con el candado: páginas seguidas hasta la próxima que necesita OCR (se renderiza).
        let mut pending: Option<(usize, f64, Result<Rgb, String>)> = None;
        {
            let lib = pdfium::lock().map_err(invalid)?;
            let pdf = Doc::open(lib.bindings(), data).map_err(invalid)?;
            total = pdf.page_count();
            while index <= total && pending.is_none() {
                if let Some(p) = progress.as_mut() {
                    if !p(index, total, "text") {
                        return Err(ExtractionError::Cancelled);
                    }
                }
                let mut page = Page { number: index as u32, blocks: vec![], ocr: false, ocr_failed: false };
                let handle = match pdf.page(index - 1) {
                    Ok(h) => h,
                    Err(e) => {
                        doc.warnings.push(format!("page_error:{index}:{}", e.0));
                        doc.pages.push(page);
                        index += 1;
                        continue;
                    }
                };
                let layout = read_page(&handle);
                page.blocks = page_blocks(&layout);
                if let Some(engine) = engine {
                    if needs_ocr(&layout, &page, mode) {
                        if let Some(p) = progress.as_mut() {
                            if !p(index, total, "ocr") {
                                return Err(ExtractionError::Cancelled);
                            }
                        }
                        pending = Some((index, image_fraction(&layout), render_rgb_flags(&handle, engine.dpi() / 72.0, OCR_RENDER_FLAGS)));
                    }
                }
                doc.pages.push(page);
                index += 1;
            }
        } // aquí se suelta pdfium
        let Some((number, images, image)) = pending else { break };
        let (engine, page) = (engine.expect("OCR pendiente sin motor"), &mut doc.pages[number - 1]);
        match image.and_then(|img| engine.recognize_lines(img)) {
            // El OCR sólo repitió el poco texto nativo (p. ej. el pie «Página 2»): la imagen de
            // la página quedó sin leer.
            Ok(lines) if only_native_text(page, images, &lines) => page.ocr_failed = true,
            Ok(lines) if lines.iter().any(|t| !t.trim().is_empty()) => {
                page.blocks = lines.into_iter().map(Block::line).collect();
                page.ocr = true;
            }
            Ok(_) => page.ocr_failed = true,
            Err(e) => {
                page.ocr_failed = true;
                doc.warnings.push(format!("ocr_error:{number}:{e}"));
            }
        }
        if index > total {
            break;
        }
    }
    if !doc.pages.is_empty() && doc.pages.iter().all(|p| p.empty()) {
        doc.warnings.push(if engine.is_some() { "no_text_after_ocr" } else { "no_text" }.into());
    } else if doc.pages.iter().any(|p| p.empty()) && engine.is_none() {
        doc.warnings.push("some_pages_without_text".into());
    }
    if doc.pages.iter().any(|p| p.ocr) {
        doc.ocr_engine = engine.map(|e| e.name().to_string());
    }
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_files_split_pages_and_decode() {
        let doc = load_text("uno\r\ndos  \u{c}tres", "a.txt");
        assert_eq!(doc.pages.len(), 2);
        assert_eq!(doc.pages[0].blocks[1].text, "dos");
        assert_eq!(decode(b"\xEF\xBB\xBFhola"), "hola");
        assert_eq!(decode(b"caf\xe9 \x80"), "café €");
        assert_eq!(decode(b"\x81"), "\u{81}");
        assert!(matches!(load_bytes("x.docx", b"PK", OcrMode::Off, None, None), Err(ExtractionError::Unsupported(_))));
    }
}
