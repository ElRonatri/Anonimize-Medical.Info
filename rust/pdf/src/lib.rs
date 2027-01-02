//! Lectura de PDF/TXT y PDF censurado (port de `extract.py` y `redact_pdf.py`), con pdfium.

pub mod extract;
pub mod font;
pub mod inspect;
pub mod layout;
pub mod pdfium;
pub mod rebuild;
pub mod redact;
pub mod tables;
pub mod words;
pub mod writer;

pub use extract::{load_bytes, load_text, OcrEngine, OcrMode};
