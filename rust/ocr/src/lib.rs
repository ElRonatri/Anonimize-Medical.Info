//! OCR local (port de `backend/anonymizer/ocr.py`).
//!
//! Motores, en orden de preferencia:
//! * **Tesseract**: su ejecutable (`TESSERACT_CMD`, carpeta `tesseract/` junto a la aplicación,
//!   PATH o las rutas típicas de Windows). Español + inglés si están instalados.
//! * **RapidOCR** (feature `rapidocr`): modelos ONNX incluidos y onnxruntime cargado en tiempo de
//!   ejecución. Es la compilación opcional más pesada; nunca descarga modelos.
//!
//! Privacidad: ninguna imagen ni texto se escribe en disco ni en el registro.

pub mod geom;
pub mod image;
pub mod pool;
#[cfg(feature = "rapidocr")]
pub mod rapid;
pub mod tesseract;
pub mod watch;

use anonimizer_pdf::pdfium::Page;
use anonimizer_pdf::redact::{render_rgb_flags, OcrWords, Rgb, OCR_RENDER_FLAGS};
use anonimizer_pdf::OcrEngine;
use image::Image;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::OnceLock;

pub use anonimizer_pdf::redact::OcrWord;

/// Caja alineada (x0, top, x1, bottom) en píxeles con su texto.
pub type TextBox = (f64, f64, f64, f64, String);

pub const TESSERACT: &str = "tesseract";
pub const RAPIDOCR: &str = "rapidocr";
/// Resolución a la que RapidOCR recibe la página (igual que en Python).
pub const RAPID_DPI: f64 = 200.0;

/// `str.splitlines()` de Python (mismos separadores, sin elemento vacío final).
pub fn py_splitlines(text: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let boundary =
            matches!(c, '\n' | '\r' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}');
        if boundary {
            out.push(&text[start..i]);
            let mut end = i + c.len_utf8();
            if c == '\r' {
                if let Some(&(j, '\n')) = chars.peek() {
                    chars.next();
                    end = j + 1;
                }
            }
            start = end;
        }
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// `str.rstrip()` de Python.
pub fn py_rstrip(text: &str) -> &str {
    text.trim_end_matches(|c: char| c.is_whitespace() || ('\x1c'..='\x1f').contains(&c))
}

/// Dónde buscar Tesseract, modelos y onnxruntime: `ANONIMIZE_APP_DIR` y la carpeta del ejecutable.
pub fn app_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![];
    if let Some(d) = std::env::var_os("ANONIMIZE_APP_DIR") {
        dirs.push(PathBuf::from(d));
    }
    if let Some(d) = std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)) {
        dirs.push(d);
    }
    dirs
}

pub struct Ocr {
    threads: Option<usize>,
    tesseract: OnceLock<Option<tesseract::Tesseract>>,
    /// Sesiones de RapidOCR: una por hilo de trabajo (ver `configure_rapid`).
    #[cfg(feature = "rapidocr")]
    rapid: pool::Pool<rapid::Rapid>,
    #[cfg(not(feature = "rapidocr"))]
    rapid: pool::Pool<()>,
}

impl Ocr {
    /// `threads`: hilos por motor (None = los que decida el motor).
    pub fn new(threads: Option<usize>) -> Self {
        Ocr { threads, tesseract: OnceLock::new(), rapid: pool::Pool::new(1, threads) }
    }

    fn tesseract(&self) -> Option<&tesseract::Tesseract> {
        self.tesseract
            .get_or_init(|| tesseract::find(&app_dirs()).map(|cmd| tesseract::Tesseract::new(cmd, self.threads)))
            .as_ref()
    }

    #[cfg(feature = "rapidocr")]
    fn rapid_paths() -> Option<(rapid::Models, PathBuf)> {
        let mut dirs: Vec<PathBuf> = vec![];
        if let Some(d) = std::env::var_os("ANONIMIZE_OCR_MODELS") {
            dirs.push(d.into());
        }
        let apps = app_dirs();
        dirs.extend(apps.iter().map(|d| d.join("models").join("rapidocr")));
        Some((rapid::find_models(&dirs)?, rapid::find_runtime(&apps)?))
    }

    fn rapid_ready(&self) -> bool {
        #[cfg(feature = "rapidocr")]
        {
            Self::rapid_paths().is_some()
        }
        #[cfg(not(feature = "rapidocr"))]
        {
            false
        }
    }

    pub fn available_engines(&self) -> Vec<&'static str> {
        let mut out = vec![];
        if self.tesseract().is_some() {
            out.push(TESSERACT);
        }
        if self.rapid_ready() {
            out.push(RAPIDOCR);
        }
        out
    }

    /// Ruta del ejecutable de Tesseract usado (para verificar el empaquetado).
    pub fn tesseract_cmd(&self) -> Option<PathBuf> {
        self.tesseract().map(|t| t.cmd.clone())
    }

    pub fn pick(&self, preferred: Option<&str>) -> Option<&'static str> {
        let engines = self.available_engines();
        engines.iter().find(|e| Some(**e) == preferred).or(engines.first()).copied()
    }

    pub fn info(&self) -> Value {
        let engines = self.available_engines();
        json!({
            "available": !engines.is_empty(),
            "engines": engines,
            "tesseract_languages": self.tesseract().map(|t| t.languages.clone()),
        })
    }

    /// Libera las sesiones de RapidOCR sin usar. Se vuelven a cargar al siguiente uso.
    pub fn release(&self) -> bool {
        self.rapid.release() > 0
    }

    /// Hasta `sessions` sesiones de RapidOCR a la vez (una por hilo de trabajo), cada una con
    /// `threads` hilos de onnxruntime (None = todos los núcleos). Lo fija cada lote; si cambia,
    /// las sesiones cargadas con la configuración anterior se descartan.
    pub fn configure_rapid(&self, sessions: usize, threads: Option<usize>) {
        self.rapid.configure(sessions, threads.or(self.threads));
    }

    /// (sesiones de RapidOCR cargadas, libres).
    pub fn rapid_sessions(&self) -> (usize, usize) {
        self.rapid.stats()
    }

    pub fn engine(&self, preferred: Option<&str>) -> Option<Engine<'_>> {
        self.engine_with_threads(preferred, None)
    }

    /// Como `engine`, con un tope de hilos para Tesseract (lotes en paralelo: los núcleos se
    /// reparten entre los hilos de trabajo, como `ocr_threads_per_worker` en Python).
    pub fn engine_with_threads(&self, preferred: Option<&str>, threads: Option<usize>) -> Option<Engine<'_>> {
        self.pick(preferred).map(|name| Engine { ocr: self, name, threads })
    }

    #[cfg(feature = "rapidocr")]
    fn rapid_detect(&self, image: &Image, cancel: Option<&AtomicBool>) -> Result<Vec<rapid::Detection>, String> {
        let session = self.rapid.get(|threads| {
            let (models, runtime) = Self::rapid_paths().ok_or("rapidocr_models_missing")?;
            rapid::Rapid::load(&models, &runtime, threads)
        })?;
        session.run_until(image, cancel)
    }

    /// Cajas alineadas (x0, top, x1, bottom) en píxeles y su texto.
    fn rapid_boxes(&self, image: &Image, cancel: Option<&AtomicBool>) -> Result<Vec<TextBox>, String> {
        #[cfg(feature = "rapidocr")]
        {
            Ok(self
                .rapid_detect(image, cancel)?
                .into_iter()
                .map(|(quad, text)| {
                    let xs = quad.map(|p| p[0]);
                    let ys = quad.map(|p| p[1]);
                    let min = |v: [f64; 4]| v.into_iter().fold(f64::MAX, f64::min);
                    let max = |v: [f64; 4]| v.into_iter().fold(f64::MIN, f64::max);
                    (min(xs), min(ys), max(xs), max(ys), text)
                })
                .collect())
        }
        #[cfg(not(feature = "rapidocr"))]
        {
            let _ = (image, cancel);
            Err("no_ocr_engine".into())
        }
    }
}

/// Página renderizada como `pdfplumber.Page.to_image(resolution)`.
pub fn page_image(page: &Page, dpi: f64) -> Result<Image, String> {
    let rgb = render_rgb_flags(page, dpi / 72.0, OCR_RENDER_FLAGS)?;
    Ok(Image { width: rgb.width, height: rgb.height, channels: 3, data: rgb.data })
}

/// Líneas de RapidOCR como `_ocr_rapid`: se ordenan por centro vertical y se unen las cajas de la
/// misma línea visual con tres espacios.
pub fn rapid_lines(boxes: &[TextBox]) -> Vec<String> {
    let mut items: Vec<(f64, f64, f64, &str)> =
        boxes.iter().map(|(x0, top, _, bottom, t)| ((top + bottom) / 2.0, *x0, bottom - top, t.as_str())).collect();
    items.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.total_cmp(&b.2)).then(a.3.cmp(b.3)));
    let mut lines: Vec<Vec<(f64, f64, f64, &str)>> = vec![];
    for item in items {
        match lines.last_mut() {
            Some(line) if (line[0].0 - item.0).abs() < item.2.max(1.0) * 0.5 => line.push(item),
            _ => lines.push(vec![item]),
        }
    }
    lines
        .into_iter()
        .map(|mut line| {
            line.sort_by(|a, b| a.1.total_cmp(&b.1));
            line.iter().map(|i| i.3).collect::<Vec<_>>().join("   ")
        })
        .collect()
}

/// Palabras de RapidOCR como `_words_rapid` (el ancho de la caja se reparte por caracteres).
pub fn rapid_words(boxes: &[TextBox], dpi: f64) -> Vec<Vec<OcrWord>> {
    let scale = 72.0 / dpi;
    let mut lines: Vec<Vec<OcrWord>> = vec![];
    for (bx0, btop, bx1, bbottom, text) in boxes {
        let (x0, x1, top, bottom) = (bx0 * scale, bx1 * scale, btop * scale, bbottom * scale);
        let step = (x1 - x0) / text.chars().count().max(1) as f64;
        let (mut words, mut pos) = (vec![], 0usize);
        for part in text.split(' ') {
            let n = part.chars().count();
            if n > 0 {
                words.push((part.to_string(), x0 + pos as f64 * step, top, x0 + (pos + n) as f64 * step, bottom));
            }
            pos += n + 1;
        }
        if !words.is_empty() {
            lines.push(words);
        }
    }
    lines.sort_by(|a, b| ((a[0].2 + a[0].4) / 2.0).total_cmp(&((b[0].2 + b[0].4) / 2.0)));
    let mut merged: Vec<Vec<OcrWord>> = vec![];
    for words in lines {
        let (center, height) = ((words[0].2 + words[0].4) / 2.0, words[0].4 - words[0].2);
        if let Some(last) = merged.last_mut() {
            let first = &last[0];
            if ((first.2 + first.4) / 2.0 - center).abs() < height.max(1.0) * 0.5 {
                last.extend(words);
                continue;
            }
        }
        merged.push(words);
    }
    for line in &mut merged {
        line.sort_by(|a, b| a.1.total_cmp(&b.1));
    }
    merged
}

/// Un motor elegido; sirve para extraer texto (`OcrEngine`) y para el PDF censurado (`OcrWords`).
pub struct Engine<'a> {
    ocr: &'a Ocr,
    name: &'static str,
    threads: Option<usize>,
}

impl Engine<'_> {
    fn tesseract(&self) -> Result<std::borrow::Cow<'_, tesseract::Tesseract>, String> {
        let t = self.ocr.tesseract().ok_or("no_ocr_engine")?;
        Ok(match self.threads {
            Some(n) => std::borrow::Cow::Owned(tesseract::Tesseract { threads: Some(n), ..t.clone() }),
            None => std::borrow::Cow::Borrowed(t),
        })
    }

    pub fn dpi(&self) -> f64 {
        if self.name == TESSERACT {
            tesseract::TEXT_DPI
        } else {
            RAPID_DPI
        }
    }

    /// Líneas de una página ya renderizada a `dpi()` (no usa pdfium).
    pub fn recognize(&self, image: &Image) -> Result<Vec<String>, String> {
        self.recognize_until(image, None)
    }

    /// Como `recognize`; si `cancel` pasa a true vuelve `cancelled` enseguida: Tesseract cierra
    /// su proceso y RapidOCR corta la inferencia en curso.
    pub fn recognize_until(&self, image: &Image, cancel: Option<&AtomicBool>) -> Result<Vec<String>, String> {
        if self.name == TESSERACT {
            self.tesseract()?.lines_until(image, cancel)
        } else {
            Ok(rapid_lines(&self.ocr.rapid_boxes(image, cancel)?))
        }
    }

    pub fn lines(&self, page: &Page) -> Result<Vec<String>, String> {
        self.recognize(&page_image(page, self.dpi())?)
    }

    pub fn words(&self, page: &Page) -> Result<Vec<Vec<OcrWord>>, String> {
        self.recognize_words(&page_image(page, self.dpi())?)
    }

    /// Palabras de una página ya renderizada a `dpi()` (no usa pdfium).
    pub fn recognize_words(&self, image: &Image) -> Result<Vec<Vec<OcrWord>>, String> {
        if self.name == TESSERACT {
            self.tesseract()?.word_lines(image, tesseract::TEXT_DPI)
        } else {
            Ok(rapid_words(&self.ocr.rapid_boxes(image, None)?, RAPID_DPI))
        }
    }
}

impl OcrEngine for Engine<'_> {
    fn name(&self) -> &str {
        self.name
    }

    fn dpi(&self) -> f64 {
        Engine::dpi(self)
    }

    fn recognize_lines(&self, image: Rgb) -> Result<Vec<String>, String> {
        self.recognize(&Image { width: image.width, height: image.height, channels: 3, data: image.data })
    }

    fn recognize_lines_until(&self, image: Rgb, cancel: &AtomicBool) -> Result<Vec<String>, String> {
        self.recognize_until(&Image { width: image.width, height: image.height, channels: 3, data: image.data }, Some(cancel))
    }
}

impl OcrWords for Engine<'_> {
    fn dpi(&self) -> f64 {
        Engine::dpi(self)
    }

    fn recognize_words(&self, image: Rgb) -> Result<Vec<Vec<OcrWord>>, String> {
        Engine::recognize_words(self, &Image { width: image.width, height: image.height, channels: 3, data: image.data })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splitlines_like_python() {
        assert_eq!(py_splitlines("a\nb\r\nc\x0c"), vec!["a", "b", "c"]);
        assert_eq!(py_splitlines("a\n\n"), vec!["a", ""]);
        assert_eq!(py_splitlines(""), Vec::<&str>::new());
        assert_eq!(py_rstrip("hola \t\x0c"), "hola");
    }

    #[test]
    fn rapid_line_grouping() {
        let boxes = vec![
            (300.0, 102.0, 400.0, 122.0, "15.234.567-K".to_string()),
            (10.0, 100.0, 120.0, 120.0, "RUT:".to_string()),
            (10.0, 200.0, 200.0, 220.0, "Diagnostico".to_string()),
        ];
        assert_eq!(rapid_lines(&boxes), vec!["RUT:   15.234.567-K", "Diagnostico"]);
        let words = rapid_words(&[(0.0, 0.0, 200.0, 20.0, "ab cd".to_string())], 72.0);
        assert_eq!(words[0].len(), 2);
        assert_eq!((words[0][1].1, words[0][1].3), (120.0, 200.0));
    }
}
