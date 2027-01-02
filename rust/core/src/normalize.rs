//! Normalización de texto y regex "difusas" (port de la parte inicial de `detector.py`).

use fancy_regex::Regex;
use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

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
fn norm_char_pattern(ch: char, out: &mut String) {
    if let Some(class) = equiv(ch) {
        out.push('[');
        out.push_str(class);
        out.push(']');
    } else if matches!(ch, '/' | '.' | '-') {
        out.push_str(r"[/.\-]");
    } else {
        escape_char(ch, out);
    }
}

/// Un carácter de compatibilidad («º», «ª», «₂») se busca tal cual o en su forma normalizada:
/// «Los Aromos Nº 1234» se normaliza a «no 1234», que no aparece en el texto (como Python).
pub fn fuzzy_text_pattern(value: &str, space: &str) -> String {
    let mut out = String::new();
    for (i, word) in value.split_whitespace().enumerate() {
        if i > 0 {
            out.push_str(space);
        }
        for c in word.chars() {
            let n = norm(&c.to_string());
            let compat = c.to_string().nfkd().ne(c.to_string().nfd());
            if compat {
                out.push_str("(?:");
                escape_char(c, &mut out);
                out.push('|');
                for x in n.chars().filter(|x| *x != ' ') {
                    norm_char_pattern(x, &mut out);
                }
                out.push(')');
            } else {
                for x in n.chars() {
                    norm_char_pattern(x, &mut out);
                }
            }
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
