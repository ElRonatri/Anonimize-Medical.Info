//! Búsqueda de muchos términos en una pasada con Aho-Corasick (port de `fastmatch.py`).
//!
//! Mismas equivalencias que las regex difusas: sin tildes ni mayúsculas, todo espacio vale un
//! espacio, "/", "." y "-" son equivalentes, y entre palabras cualquier secuencia de espacios y
//! comas vale un espacio. En modo dígitos se comparan sólo letras y dígitos.
//!
//! El plegado es carácter a carácter (no cambia la cantidad de caracteres); las posiciones se
//! traducen por índice de carácter y se devuelven en bytes del texto original.

use aho_corasick::{AhoCorasick, MatchKind};
use std::collections::HashMap;
use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

fn single(mut it: impl Iterator<Item = char>) -> Option<char> {
    match (it.next(), it.next()) {
        (Some(c), None) => Some(c),
        _ => None,
    }
}

pub fn fold_char(ch: char) -> char {
    if ch.is_whitespace() {
        return ' ';
    }
    if matches!(ch, '/' | '.' | '-') {
        return '/';
    }
    let base: String = ch.nfkd().filter(|c| !is_combining_mark(*c)).collect();
    single(base.to_lowercase().chars())
        .or_else(|| single(ch.to_lowercase()))
        .unwrap_or(ch)
}

pub fn fold(text: &str) -> String {
    text.chars().map(fold_char).collect()
}

/// Clave de búsqueda de un término: plegado + espacios y comas colapsados.
pub fn fold_key(value: &str) -> String {
    fold(value).replace(',', " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

fn digits_key(value: &str) -> String {
    fold(value).chars().filter(|c| c.is_ascii_digit() || c.is_ascii_lowercase()).collect()
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

pub struct TermMatcher {
    digits: bool,
    keys: Vec<String>,
    payloads: Vec<Vec<usize>>,
    index: HashMap<String, usize>,
    automaton: Option<AhoCorasick>,
}

impl TermMatcher {
    pub fn new(digits: bool) -> Self {
        TermMatcher { digits, keys: vec![], payloads: vec![], index: HashMap::new(), automaton: None }
    }

    pub fn add(&mut self, term: &str, payload: usize) {
        let key = if self.digits { digits_key(term) } else { fold_key(term) };
        if key.is_empty() {
            return;
        }
        let i = *self.index.entry(key.clone()).or_insert_with(|| {
            self.keys.push(key);
            self.payloads.push(vec![]);
            self.keys.len() - 1
        });
        self.payloads[i].push(payload);
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub fn build(&mut self) {
        if !self.keys.is_empty() {
            self.automaton = Some(
                AhoCorasick::builder().match_kind(MatchKind::Standard).build(&self.keys).expect("autómata"),
            );
        }
    }

    /// (inicio, fin, payloads) de cada coincidencia con límites de palabra, en bytes del texto.
    /// Incluye coincidencias solapadas: el detector elige luego la más larga.
    pub fn find(&self, text: &str) -> Vec<(usize, usize, &[usize])> {
        let Some(automaton) = &self.automaton else { return vec![] };
        let original: Vec<(usize, char)> = text.char_indices().collect();
        let folded: Vec<char> = original.iter().map(|(_, c)| fold_char(*c)).collect();

        // Texto comprimido y, por cada carácter, su índice en el original.
        let mut compressed = String::with_capacity(text.len());
        let mut source: Vec<usize> = Vec::with_capacity(folded.len());
        let mut i = 0;
        while i < folded.len() {
            let c = folded[i];
            if self.digits {
                if !matches!(c, ' ' | '/' | '(' | ')' | ':') {
                    compressed.push(c);
                    source.push(i);
                }
                i += 1;
            } else if c == ' ' || c == ',' {
                let start = i;
                while i < folded.len() && matches!(folded[i], ' ' | ',') {
                    i += 1;
                }
                // `[ ,]*,[ ,]*| {2,}` -> " " en Python: toda secuencia de espacios y comas.
                compressed.push(' ');
                source.push(start);
            } else {
                compressed.push(c);
                source.push(i);
                i += 1;
            }
        }
        // Índice de carácter comprimido por cada byte de `compressed`.
        let mut byte_to_char = vec![0usize; compressed.len() + 1];
        for (ci, (b, ch)) in compressed.char_indices().enumerate() {
            for k in 0..ch.len_utf8() {
                byte_to_char[b + k] = ci;
            }
        }

        let n = original.len();
        let byte_at = |ci: usize| if ci < n { original[ci].0 } else { text.len() };
        let mut out = Vec::new();
        for m in automaton.find_overlapping_iter(&compressed) {
            let key = &self.keys[m.pattern().as_usize()];
            let start = source[byte_to_char[m.start()]];
            let end = source[byte_to_char[m.end() - 1]] + 1;
            if start > 0 && is_word_char(original[start - 1].1) {
                continue;
            }
            let ends_digit = key.chars().last().is_some_and(|c| c.is_ascii_digit());
            if end < n {
                let next = original[end].1;
                if (ends_digit && next.is_numeric()) || (!ends_digit && is_word_char(next)) {
                    continue; // tras un dígito basta con que no siga otro dígito (OCR)
                }
            }
            out.push((byte_at(start), byte_at(end), self.payloads[m.pattern().as_usize()].as_slice()));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folding_keeps_length() {
        let text = "Ñandú  ÁLVAREZ-Pérez";
        assert_eq!(fold(text).chars().count(), text.chars().count());
        assert_eq!(fold_key("Johnson, Robert L."), "johnson robert l/");
    }

    #[test]
    fn finds_names_and_ids() {
        let mut m = TermMatcher::new(false);
        m.add("Johnson Robert", 0);
        m.add("Rosa", 1);
        m.build();
        let text = "Sr. JOHNSON,  Robert y Rosalía, Rosa.";
        let hits: Vec<&str> = m.find(text).iter().map(|(s, e, _)| &text[*s..*e]).collect();
        assert_eq!(hits, vec!["JOHNSON,  Robert", "Rosa"]);

        let mut d = TermMatcher::new(true);
        d.add("12.345.678-5", 7);
        d.build();
        let text = "RUT 12345678 5 y 12.345.678-5Edad";
        let hits: Vec<&str> = d.find(text).iter().map(|(s, e, _)| &text[*s..*e]).collect();
        assert_eq!(hits, vec!["12345678 5", "12.345.678-5"]);
    }
}
