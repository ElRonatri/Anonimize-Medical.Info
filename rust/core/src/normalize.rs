//! Normalización de texto y regex "difusas" (port de la parte inicial de `detector.py`).

use fancy_regex::Regex;
use unicode_normalization::char::{canonical_combining_class, is_combining_mark};
use unicode_normalization::{is_nfc, UnicodeNormalization};

/// Caracteres que no se ven pero cortan una palabra o un número para las reglas: guion suave,
/// espacios y uniones de ancho cero, marcas de dirección (bidi), selectores de variante y BOM.
/// Igual que `INVISIBLE` en `backend/anonymizer/document.py`.
pub fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{00AD}' | '\u{034F}' | '\u{061C}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}'
        | '\u{3164}' | '\u{FEFF}' | '\u{FFA0}'
        | '\u{180B}'..='\u{180F}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206F}' | '\u{FE00}'..='\u{FE0F}')
}

/// Ancho completo -> ASCII; separadores de línea y párrafo Unicode -> espacio (como `FOLD`).
fn fold(c: char) -> Option<char> {
    match c {
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0),
        '\u{3000}' | '\u{2028}' | '\u{2029}' => Some(' '),
        _ => None,
    }
}

fn is_clean(text: &str) -> bool {
    text.is_ascii() || (!text.chars().any(|c| is_invisible(c) || fold(c).is_some()) && is_nfc(text))
}

/// Texto como lo ve quien lee y, para cada carácter, su índice (en caracteres) en `text`.
/// Quita los invisibles, pliega el ancho completo y compone cada letra con sus tildes (NFC).
/// Como `clean_with_map` de Python.
pub fn clean_with_map(text: &str) -> (String, Vec<usize>) {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = Vec::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if is_invisible(c) {
            i += 1;
            continue;
        }
        let mut group = String::new();
        group.push(fold(c).unwrap_or(c));
        let mut j = i + 1;
        while j < chars.len() && (is_invisible(chars[j]) || canonical_combining_class(chars[j]) != 0) {
            if !is_invisible(chars[j]) {
                group.push(chars[j]);
            }
            j += 1;
        }
        let composed: String = if group.chars().count() > 1 { group.nfc().collect() } else { group };
        for piece in composed.chars() {
            out.push(piece);
            index.push(i);
        }
        i = j;
    }
    (out, index)
}

/// `clean_with_map` sin el mapa (sin copiar si no hay nada que cambiar).
pub fn clean_text(text: &str) -> std::borrow::Cow<'_, str> {
    if is_clean(text) {
        std::borrow::Cow::Borrowed(text)
    } else {
        std::borrow::Cow::Owned(clean_with_map(text).0)
    }
}

/// Quita tildes (NFKD sin marcas combinantes), como `strip_accents` de Python.
pub fn strip_accents(text: &str) -> String {
    text.nfkd().filter(|c| !is_combining_mark(*c)).collect()
}

/// Sin tildes, en minúsculas y con los espacios colapsados.
pub fn norm(text: &str) -> String {
    strip_accents(text).to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Sólo letras ASCII minúsculas y dígitos (para comparar identificadores).
pub fn norm_digits(text: &str) -> String {
    strip_accents(text).to_lowercase().chars().filter(|c| c.is_ascii_digit() || c.is_ascii_lowercase()).collect()
}

/// Forma canónica para saber a qué literal corresponde una coincidencia.
pub fn lookup_key(text: &str) -> String {
    norm(&text.replace(',', " ")).chars().map(|c| if matches!(c, '/' | '.' | '-') { '/' } else { c }).collect()
}

fn equiv(c: char) -> Option<&'static str> {
    Some(match c {
        'a' => "aáàäâ",
        'e' => "eéèëê",
        'i' => "iíìïî",
        'o' => "oóòöô",
        'u' => "uúùüû",
        'n' => "nñ",
        'c' => "cç",
        _ => return None,
    })
}

/// Escapa un carácter como `re.escape` de Python (sólo los que tienen significado en regex).
/// Otros signos van tal cual: en fancy-regex `\<` y `\>` son límites de palabra.
pub fn escape_char(c: char, out: &mut String) {
    if "\\.+*?()|[]{}^$#&-~".contains(c) {
        out.push('\\');
    }
    out.push(c);
}

/// Regex que ignora tildes, mayúsculas y diferencias de espacios.
pub fn fuzzy_text_pattern(value: &str, space: &str) -> String {
    let mut out = String::new();
    for ch in norm(value).chars() {
        if ch == ' ' {
            out.push_str(space);
        } else if let Some(class) = equiv(ch) {
            out.push('[');
            out.push_str(class);
            out.push(']');
        } else if matches!(ch, '/' | '.' | '-') {
            out.push_str(r"[/.\-]");
        } else {
            escape_char(ch, &mut out);
        }
    }
    out
}

pub const SPACE: &str = r"\s+";
pub const NAME_SPACE: &str = r",?\s+";

/// Regex para identificadores: tolera puntos, guiones y espacios entre caracteres.
pub fn fuzzy_digits_pattern(value: &str) -> String {
    let mut out = String::new();
    for (i, c) in norm_digits(value).chars().enumerate() {
        if i > 0 {
            out.push_str(r"[\s.\-/():]*");
        }
        escape_char(c, &mut out);
    }
    out
}

/// Ordena de más largo a más corto en caracteres (estable, como `sorted(key=len, reverse=True)`).
pub fn by_length_desc(items: &mut [String]) {
    items.sort_by_key(|s| std::cmp::Reverse(s.chars().count()));
}

/// Una regex (insensible a tildes y mayúsculas) para una lista de términos.
pub fn compile_terms<'a>(terms: impl IntoIterator<Item = &'a String>) -> Option<Regex> {
    let mut unique: Vec<String> = Vec::new();
    for t in terms {
        if !t.trim().is_empty() && !unique.contains(t) {
            unique.push(t.clone());
        }
    }
    if unique.is_empty() {
        return None;
    }
    // Python ordena un set: el orden entre términos de igual largo no está definido, pero
    // tampoco cambia el resultado (son alternativas de la misma longitud).
    by_length_desc(&mut unique);
    let alternatives: Vec<String> = unique.iter().map(|t| fuzzy_text_pattern(t, SPACE)).collect();
    Some(crate::rx::fancy(&format!(r"(?i)(?<![\w])(?:{})(?![\w])", alternatives.join("|"))).expect("regex de términos"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalization_matches_python() {
        assert_eq!(norm("  José   PÉREZ "), "jose perez");
        assert_eq!(norm_digits("12.345.678-K"), "12345678k");
        assert_eq!(lookup_key("Pérez, Ana"), "perez ana");
        assert_eq!(lookup_key("01-02.2020"), "01/02/2020");
        assert_eq!(fuzzy_text_pattern("Ana Ñ.", SPACE), r"[aáàäâ][nñ][aáàäâ]\s+[nñ][/.\-]");
        assert_eq!(fuzzy_digits_pattern("1.2-3"), r"1[\s.\-/():]*2[\s.\-/():]*3");
    }

    #[test]
    fn escaped_punctuation_compiles() {
        for c in "'@,#:+%&\"!<>=~`;_()[]{}*?|^$.\\/-".chars() {
            let mut p = String::new();
            escape_char(c, &mut p);
            let re = Regex::new(&format!("(?<!x){p}")).unwrap_or_else(|e| panic!("{c:?}: {e}"));
            assert!(re.is_match(&c.to_string()).unwrap(), "{c:?}");
        }
    }

    #[test]
    fn terms_regex() {
        let re = compile_terms(&["Santa Rosa".to_string()]).unwrap();
        assert!(re.is_match("en SANTA  rósa hoy").unwrap());
        assert!(!re.is_match("Santa Rosalía").unwrap());
    }
}
