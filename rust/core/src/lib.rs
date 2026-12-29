//! Motor de anonimización (port de `backend/anonymizer`).
//!
//! Posiciones: siempre en bytes UTF-8 (Python usa caracteres; el resultado es el mismo).

pub mod document;
pub mod lang;
pub mod render;
pub mod rules;
