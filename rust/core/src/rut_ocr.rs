//! RUT/RUN chilenos deteriorados por el OCR: dígito verificador (módulo 11) + contexto.
//! Port de `backend/anonymizer/rut_ocr.py` (ver allí los criterios); mismo resultado.

use crate::normalize::strip_accents;
use crate::rx::fancy;
use fancy_regex::Regex;
use std::sync::LazyLock;

pub const MAX_CONFUSIONS: usize = 3;
const DASHES: &[char] = &['\u{2010}', '\u{2011}', '\u{2012}', '\u{2013}', '\u{2014}', '\u{2212}', '\u{fe63}', '\u{ff0d}'];
/// Primer código de cada bloque de dígitos decimales reconocido (la misma tabla que Python).
const DIGIT_ZEROS: &[u32] = &[0xFF10, 0x0660, 0x06F0, 0x0966, 0x09E6, 0x1D7CE, 0x1D7D8, 0x1D7E2, 0x1D7EC, 0x1D7F6];
const SPACES: &[char] = &[
    '\u{00a0}', '\u{1680}', '\u{2000}', '\u{2001}', '\u{2002}', '\u{2003}', '\u{2004}', '\u{2005}', '\u{2006}',
    '\u{2007}', '\u{2008}', '\u{2009}', '\u{200a}', '\u{202f}', '\u{205f}', '\u{3000}',
];
const D: &str = "0-9OoDIl|SsBZz";
const LABEL_WORDS: &[&str] = &["RUT", "RUN", "ROL", "CI", "CEDULA", "DNI", "DOCUMENTO", "IDENTIFICACION", "ID", "IDENT"];
const ID_LABELS: &[&str] = &["RUT", "RUN"];

fn confusion(c: char) -> Option<char> {
    Some(match c {
        'O' | 'o' | 'D' => '0',
        'I' | 'l' | '|' => '1',
        'S' | 's' => '5',
        'B' => '8',
        'Z' | 'z' => '2',
        _ => return None,
    })
}

static CANDIDATE_RE: LazyLock<Regex> = LazyLock::new(|| {
    fancy(&format!(
        r"(?<![\w.,\-])[{D}](?:[ \t.\-]{{0,2}}(?:\n[ \t]*)?[{D}]){{6,7}}[ \t.\-]{{0,2}}(?:\n[ \t]*)?[{D}kK](?![\w])(?![.,]\d)"
    ))
    .unwrap()
});
static BARE_RE: LazyLock<Regex> =
    LazyLock::new(|| fancy(r"^(?:\d{7,8}[\dkK]|\d{1,2}\.\d{3}\.\d{3}[ \-]?[\dkK]|\d{7,8}[ \-][\dkK])$").unwrap());
static UNIT_AFTER_RE: LazyLock<Regex> = LazyLock::new(|| {
    fancy(
        r"(?i)^[ \t]*(?:%|x[ \t]*10|/|mg|g\b|kg|ml|mL|l\b|L\b|ug|mcg|µg|ui|UI|u/|U/|mm|cm|mmHg|mEq|mmol|meq|lpm|rpm|bpm|kcal|cel|cél|copias|años|hrs?\b|min\b|seg\b)",
    )
    .unwrap()
});
static LABEL_WORD_RE: LazyLock<Regex> = LazyLock::new(|| fancy(r"[^\s:#=]+").unwrap());

/// Mismo número de caracteres: dígitos Unicode -> ASCII, guiones -> «-», espacios raros -> « ».
fn unicode_map(c: char) -> char {
    if c.is_ascii() {
        return c;
    }
    if DASHES.contains(&c) {
        return '-';
    }
    if SPACES.contains(&c) {
        return ' ';
    }
    let code = c as u32;
    match DIGIT_ZEROS.iter().find(|&&z| z <= code && code < z + 10) {
        Some(z) => char::from_digit(code - z, 10).unwrap(),
        None => c,
    }
}

/// Dígito verificador del RUN chileno (módulo 11).
pub fn valid_dv(body: &str, dv: char) -> bool {
    if !body.chars().all(|c| c.is_ascii_digit()) || !(6..=8).contains(&body.len()) {
        return false;
    }
    let (mut total, mut factor) = (0u32, 2u32);
    for d in body.chars().rev() {
        total += d.to_digit(10).unwrap() * factor;
        factor = if factor < 7 { factor + 1 } else { 2 };
    }
    let r = 11 - total % 11;
    let expected = match r {
        11 => '0',
        10 => 'K',
        n => char::from_digit(n, 10).unwrap(),
    };
    dv.to_ascii_uppercase() == expected
}

fn edit1(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a == b {
        return true;
    }
    if a.len() == b.len() {
        return a.iter().zip(&b).filter(|(x, y)| x != y).count() == 1;
    }
    if a.len().abs_diff(b.len()) != 1 {
        return false;
    }
    let (short, long) = if a.len() < b.len() { (&a, &b) } else { (&b, &a) };
    (0..long.len()).any(|i| long[..i].iter().chain(&long[i + 1..]).eq(short.iter()))
}

/// «RUT», «R.U.T.», «AUT» (OCR), «Cédula», «C.I.»...
pub fn is_id_label(word: &str) -> bool {
    let kept: String = word.chars().filter(|c| c.is_alphanumeric()).collect();
    let key: String = strip_accents(&kept)
        .to_uppercase()
        .chars()
        .map(|c| match c {
            '0' => 'O',
            '1' => 'I',
            '7' => 'T',
            '8' => 'B',
            c => c,
        })
        .collect();
    if LABEL_WORDS.contains(&key.as_str()) {
        return true;
    }
    (2..=4).contains(&key.chars().count()) && ID_LABELS.iter().any(|l| edit1(&key, l))
}

fn label_before(chars: &[char], start: usize) -> bool {
    let line_start = chars[..start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let mut before: &[char] = &chars[line_start..start];
    if before.iter().all(|c| c.is_whitespace()) && line_start > 0 {
        let prev_start = chars[..line_start - 1].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        before = &chars[prev_start..line_start - 1];
    }
    let before: String = before[before.len().saturating_sub(24)..].iter().collect();
    let words: Vec<&str> = LABEL_WORD_RE.find_iter(&before).map_while(Result::ok).map(|m| m.as_str()).collect();
    let tail = &words[words.len().saturating_sub(3)..];
    tail.iter().any(|w| is_id_label(w)) || (0..tail.len()).any(|i| is_id_label(&tail[i..].concat()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// Posiciones en bytes del texto original.
    pub start: usize,
    pub end: usize,
    pub raw: String,
    /// «13.775.513-0»
    pub canonical: String,
    pub labeled: bool,
}

fn canonical(body: &str, dv: char) -> String {
    let rev: Vec<char> = body.chars().rev().collect();
    let groups: Vec<String> = rev.chunks(3).map(|g| g.iter().rev().collect()).collect();
    let joined: Vec<String> = groups.into_iter().rev().collect();
    format!("{}-{}", joined.join("."), dv.to_ascii_uppercase())
}

/// RUT válidos (módulo 11) deteriorados por el OCR o sin el formato habitual.
pub fn find(text: &str) -> Vec<Candidate> {
    // texto normalizado carácter a carácter, con la posición en bytes del original de cada uno
    let mut mapped = String::with_capacity(text.len());
    let mut orig_at: Vec<usize> = Vec::with_capacity(text.len() + 1); // por byte del normalizado
    let mut mapped_chars: Vec<char> = Vec::new();
    let mut char_at_byte: Vec<usize> = Vec::with_capacity(text.len() + 1);
    for (i, c) in text.char_indices() {
        let m = unicode_map(c);
        for _ in 0..m.len_utf8() {
            orig_at.push(i);
            char_at_byte.push(mapped_chars.len());
        }
        mapped.push(m);
        mapped_chars.push(m);
    }
    orig_at.push(text.len());
    char_at_byte.push(mapped_chars.len());
    let mut out = vec![];
    for m in CANDIDATE_RE.find_iter(&mapped).map_while(Result::ok) {
        let raw = m.as_str();
        let chars: Vec<char> = raw.chars().filter(|c| !" \t.-\n".contains(*c)).collect();
        let labeled = label_before(&mapped_chars, char_at_byte[m.start()]);
        let (mut digits, mut confused, mut ok) = (Vec::new(), 0usize, true);
        for (i, &c) in chars.iter().enumerate() {
            if c.is_ascii_digit() {
                digits.push(c);
            } else if i == chars.len() - 1 && (c == 'k' || c == 'K') {
                digits.push('K');
            } else if let Some(d) = confusion(c) {
                digits.push(d);
                confused += 1;
            } else {
                ok = false;
                break;
            }
        }
        if !ok || (confused > 0 && (!labeled || confused > MAX_CONFUSIONS)) {
            continue;
        }
        let dv = *digits.last().unwrap();
        let body: String = digits[..digits.len() - 1].iter().collect();
        if body.starts_with('0') || !valid_dv(&body, dv) {
            continue;
        }
        if !labeled {
            let after_start = char_at_byte[m.end()];
            let after: String = mapped_chars[after_start..(after_start + 8).min(mapped_chars.len())].iter().collect();
            if raw.contains('\n') || !BARE_RE.is_match(raw).unwrap_or(false) || UNIT_AFTER_RE.is_match(&after).unwrap_or(false) {
                continue;
            }
        }
        let (start, end) = (orig_at[m.start()], orig_at[m.end()]);
        out.push(Candidate { start, end, raw: text[start..end].to_string(), canonical: canonical(&body, dv), labeled });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labeled_and_bare_candidates() {
        let got = |t: &str| find(t).into_iter().map(|c| c.canonical).collect::<Vec<_>>();
        assert_eq!(got("AUT: 137755130"), ["13.775.513-0"]);
        assert_eq!(got("AUT: 1377S513O"), ["13.775.513-0"]);
        assert_eq!(got("RUN １３７７５５１３０"), ["13.775.513-0"]);
        assert_eq!(got("RUT 13.775.\n513-0"), ["13.775.513-0"]);
        assert!(got("Hb 137755130 mg").is_empty());
        assert!(got("Folio 137755131").is_empty());
        assert!(got("presión 120 80 72 36").is_empty());
        assert!(got("Valor 1377S513O").is_empty()); // confusiones sin etiqueta: no
    }
}
