//! Motor de anonimización (port de `backend/anonymizer`).
//!
//! Posiciones: siempre en bytes UTF-8 (Python usa caracteres; el resultado es el mismo).
//! Donde Python compara longitudes (`len`), aquí se cuentan caracteres.

pub mod detector;
pub mod document;
pub mod export;
pub mod fastmatch;
pub mod file_guard;
pub mod guard;
pub mod identifiers;
pub mod lang;
pub mod normalize;
pub mod review;
pub mod pipeline;
pub mod render;
pub mod rules;
pub mod rut_ocr;
pub mod rx;
pub mod validators;

pub use detector::Options;
pub use document::Document;
pub use pipeline::{anonymize_combined, anonymize_document};
