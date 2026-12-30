//! Recursos por idioma: marcadores y detección de idioma (port de `lang.py`).

use regex::Regex;
use std::sync::LazyLock;

pub const SUPPORTED_LANGUAGES: [&str; 2] = ["es", "en"];

pub fn placeholder(lang: &str, category: &str) -> Option<&'static str> {
    let es = lang != "en";
    Some(match (category, es) {
        ("PATIENT", true) => "PACIENTE",
        ("PATIENT", false) => "PATIENT",
        ("PERSON", true) => "PERSONA",
        ("PERSON", false) => "PERSON",
        ("PROFESSIONAL", true) => "PROFESIONAL",
        ("PROFESSIONAL", false) => "PROVIDER",
        ("ORGANIZATION", true) => "ORGANIZACION",
        ("ORGANIZATION", false) => "ORGANIZATION",
        ("ID", _) => "ID",
        ("RECORD", true) => "N_FICHA",
        ("RECORD", false) => "RECORD_NO",
        ("BIRTHDATE", true) => "FECHA_NACIMIENTO",
        ("BIRTHDATE", false) => "BIRTH_DATE",
        ("DATE", true) => "FECHA",
        ("DATE", false) => "DATE",
        ("PHONE", true) => "TELEFONO",
        ("PHONE", false) => "PHONE",
        ("EMAIL", _) => "EMAIL",
        ("ADDRESS", true) => "DIRECCION",
        ("ADDRESS", false) => "ADDRESS",
        ("URL", _) => "URL",
        ("IP", _) => "IP",
        ("CUSTOM", true) => "OCULTO",
        ("CUSTOM", false) => "REDACTED",
        _ => return None,
    })
}

pub fn page_label(lang: &str) -> &'static str {
    if lang == "en" { "Page" } else { "Página" }
}

pub fn no_text_page(lang: &str) -> &'static str {
    if lang == "en" {
        "[Page without extractable text: possibly a scanned document]"
    } else {
        "[Página sin texto extraíble: posible documento escaneado]"
    }
}

const STOP_ES: &[&str] = &[
    "el", "la", "los", "las", "de", "del", "que", "y", "en", "con", "por", "para", "una", "uno",
    "se", "su", "sus", "al", "es", "no", "sin", "paciente", "fecha", "años", "dolor", "presenta",
    "refiere", "examen", "diagnóstico", "tratamiento", "control", "historia", "clínica",
];
const STOP_EN: &[&str] = &[
    "the", "and", "of", "to", "in", "with", "for", "is", "was", "on", "at", "by", "no", "patient",
    "date", "years", "pain", "history", "exam", "diagnosis", "treatment", "follow", "denies",
    "reports", "presents",
];

static WORD_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)[a-záéíóúñü]+").unwrap());

/// Detecta (heurística) si un texto está en español o en inglés.
pub fn detect_language(text: &str, default: &str) -> String {
    let head: String = text.chars().take(50_000).collect::<String>().to_lowercase();
    let (mut es, mut en) = (0usize, 0usize);
    for m in WORD_RE.find_iter(&head) {
        let w = m.as_str();
        es += STOP_ES.contains(&w) as usize;
        en += STOP_EN.contains(&w) as usize;
    }
    if es == en {
        default.to_string()
    } else if es > en {
        "es".into()
    } else {
        "en".into()
    }
}
