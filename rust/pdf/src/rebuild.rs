//! PDF reconstruido (modo de privacidad estricta, predeterminado). Igual que
//! `backend/anonymizer/rebuild_pdf.py`.
//!
//! En lugar de copiar las páginas originales (píxeles, imágenes, objetos), crea un PDF nuevo y
//! limpio con el texto ya anonimizado de cada página: el contenido original no verificado nunca
//! llega a la salida. No usa pdfium.
//!
//! - Una página de salida (o más, si no cabe) por cada página del original, en el mismo orden.
//! - Títulos en negrita, tablas con columnas alineadas, párrafos y listas como líneas de texto.
//! - Courier estándar (sin fuentes incrustadas): ancho fijo, mismo diseño que en Python.
//! - Sin imágenes, anotaciones, formularios, adjuntos, capas, metadatos ni revisiones.
//! - Una página sin texto verificable (sin texto, OCR fallido o vacío) sale con un aviso.
//!
//! Antes de devolver el PDF, un control independiente busca en el texto escrito cada valor
//! ocultado (fuera de la lista de excepciones): si queda alguno, error `privacy_check_failed` y no
//! hay salida. El informe sólo tiene conteos, números de página y marcadores.

use anonimizer_core::detector::Redactor;
use anonimizer_core::document::{Document, Page};
use anonimizer_core::lang::{no_text_page, page_label};
use anonimizer_core::normalize::norm;
use anonimizer_core::render::is_heading;
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};

use crate::redact::{literal_hits, originals_of};
use crate::writer::winansi;

const PAGE_W: f64 = 595.0;
const PAGE_H: f64 = 842.0;
const MARGIN: f64 = 50.0;
const FONT_SIZE: f64 = 10.0;
const LEADING: f64 = 12.5;
const COLUMNS: usize = 82; // (595 − 100) / 6 (Courier: 600/1000 del cuerpo)
const ROWS: usize = 59; // (842 − 100) / 12,5
const CELL_MAX: usize = 40;

/// Error del control final (el mensaje nunca incluye valores).
pub const PRIVACY_CHECK_FAILED: &str = "privacy_check_failed";

type Line = (String, bool); // (texto, negrita)

fn header(lang: &str) -> &'static str {
    if lang == "en" { "Anonymized document" } else { "Documento anonimizado" }
}
fn source_label(lang: &str) -> &'static str {
    if lang == "en" { "Document" } else { "Documento" }
}
fn note(lang: &str) -> &'static str {
    if lang == "en" {
        "Rebuilt from the anonymized text: images, signatures and stamps are not included."
    } else {
        "Reconstruido a partir del texto anonimizado: no incluye imágenes, firmas ni sellos."
    }
}
fn unverified(lang: &str) -> &'static str {
    if lang == "en" {
        "[OCR could not read the image on this page: its content was left out]"
    } else {
        "[El OCR no pudo leer la imagen de esta página: su contenido se omitió]"
    }
}

fn len(s: &str) -> usize {
    s.chars().count()
}

/// Corta en palabras; una palabra más larga que la línea se parte.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut out = vec![];
    let mut current = String::new();
    for word in text.split(' ') {
        let mut word: String = word.to_string();
        while len(&word) > width {
            if !current.is_empty() {
                out.push(std::mem::take(&mut current));
            }
            let head: String = word.chars().take(width).collect();
            word = word.chars().skip(width).collect();
            out.push(head);
        }
        if current.is_empty() {
            current = word;
        } else if len(&current) + 1 + len(&word) <= width {
            current.push(' ');
            current.push_str(&word);
        } else {
            out.push(std::mem::replace(&mut current, word));
        }
    }
    if !current.is_empty() || out.is_empty() {
        out.push(current);
    }
    out
}

fn pad(s: &str, width: usize) -> String {
    format!("{s}{}", " ".repeat(width.saturating_sub(len(s))))
}

fn table_lines(rows: &[Vec<String>]) -> Vec<Line> {
    let n = rows.iter().map(Vec::len).max().unwrap_or(0);
    if n == 0 {
        return vec![];
    }
    let rows: Vec<Vec<String>> =
        rows.iter().map(|r| (0..n).map(|i| r.get(i).cloned().unwrap_or_default()).collect()).collect();
    let widths: Vec<usize> = (0..n).map(|i| rows.iter().map(|r| len(&r[i])).max().unwrap_or(0).min(CELL_MAX)).collect();
    if widths.iter().sum::<usize>() + 3 * (n - 1) > COLUMNS {
        return rows.iter().flat_map(|r| wrap(&r.join(" | "), COLUMNS)).map(|t| (t, false)).collect();
    }
    let mut lines = vec![];
    for r in &rows {
        let cells: Vec<Vec<String>> =
            r.iter().enumerate().map(|(i, c)| if c.is_empty() { vec![String::new()] } else { wrap(c, widths[i]) }).collect();
        let height = cells.iter().map(Vec::len).max().unwrap_or(1);
        for k in 0..height {
            let parts: Vec<String> = (0..n).map(|i| pad(cells[i].get(k).map_or("", String::as_str), widths[i])).collect();
            lines.push((parts.join(" | ").trim_end().to_string(), false));
        }
    }
    lines
}

/// Líneas (ya anonimizadas) de una página, con su estilo.
fn page_lines(page: &Page, redact: &mut dyn FnMut(&str) -> String, lang: &str) -> Vec<Line> {
    let mut lines: Vec<Line> = vec![];
    for block in &page.blocks {
        if block.kind == "table" {
            let rows: Vec<Vec<String>> =
                block.rows.iter().map(|row| row.iter().map(|c| redact(c).trim().to_string()).collect()).collect();
            lines.extend(table_lines(&rows));
            lines.push((String::new(), false));
            continue;
        }
        let raw = block.text.split_whitespace().collect::<Vec<_>>().join(" ");
        if raw.is_empty() {
            if lines.last().is_some_and(|l| !l.0.is_empty()) {
                lines.push((String::new(), false));
            }
            continue;
        }
        let text = redact(&raw);
        let bold = is_heading(text.trim_end_matches(':'));
        lines.extend(wrap(&text, COLUMNS).into_iter().map(|t| (t, bold)));
    }
    while lines.last().is_some_and(|l| l.0.is_empty()) {
        lines.pop();
    }
    if page.empty() {
        lines.push((no_text_page(lang).to_string(), false));
    } else if page.ocr_failed && !page.ocr {
        lines.push((String::new(), false));
        lines.push((unverified(lang).to_string(), false));
    }
    lines
}

/// Texto que de verdad se escribe: WinAnsi. Un carácter fuera de WinAnsi se escribe en su forma
/// compatible si cabe («SpO₂» → «SpO2», «Na⁺» → «Na+», «−» → «-»); si no, '?'. Sin caracteres de control.
/// Como Python `_encode` (revisión de Codex aa02ac8).
fn encode(text: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let mut out = String::new();
    for c in text.chars().map(|c| if c < ' ' { ' ' } else { c }) {
        if winansi(c) != b'?' || c == '?' {
            out.push(c);
            continue;
        }
        let compat: String = std::iter::once(c).nfkc().collect();
        let fits = !compat.is_empty() && compat.chars().all(|x| x >= ' ' && winansi(x) != b'?');
        match c {
            '−' | '‐' | '‑' | '‒' | '⁻' | '₋' => out.push('-'),
            _ if fits => out.push_str(&compat),
            _ => out.push('?'),
        }
    }
    out
}

fn escape(text: &str) -> Vec<u8> {
    let mut out = vec![];
    for c in text.chars() {
        match winansi(c) {
            b @ (b'(' | b')' | b'\\') => out.extend_from_slice(&[b'\\', b]),
            b @ 0x20..=0x7E => out.push(b),
            b => out.extend_from_slice(format!("\\{b:03o}").as_bytes()),
        }
    }
    out
}

struct Info {
    pages: usize,
    without_text: Vec<usize>,
    unverified: Vec<usize>,
    ocr_pages: usize,
}

fn layout(sources: &[&Document], redactor: &mut Redactor) -> (Vec<Vec<Line>>, Info) {
    let lang = redactor.lang().to_string();
    let mut out: Vec<Vec<Line>> = vec![];
    let mut info = Info { pages: 0, without_text: vec![], unverified: vec![], ocr_pages: 0 };
    for (k, doc) in sources.iter().enumerate() {
        for page in &doc.pages {
            info.pages += 1;
            let number = info.pages;
            if page.empty() {
                info.without_text.push(number);
            } else if page.ocr_failed && !page.ocr {
                info.unverified.push(number);
            }
            if page.ocr {
                info.ocr_pages += 1;
            }
            let place = if sources.len() > 1 { format!("{} {} · ", source_label(&lang), k + 1) } else { String::new() };
            let title = format!("{} · {place}{} {}", header(&lang), page_label(&lang), page.number);
            let mut body = page_lines(page, &mut |s: &str| redactor.redact(s), &lang);
            let mut first = true;
            while first || !body.is_empty() {
                let mut head: Vec<Line> = vec![(title.clone(), true)];
                if out.is_empty() {
                    head.push((note(&lang).to_string(), false));
                }
                head.push((String::new(), false));
                let room = ROWS - head.len();
                let rest = body.split_off(room.min(body.len()));
                head.extend(body);
                out.push(head);
                body = rest;
                first = false;
            }
        }
    }
    (out, info)
}

fn num(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// PDF mínimo: catálogo, páginas, contenido y dos fuentes estándar. Sin /Info ni metadatos.
fn write(pages: &[Vec<Line>]) -> Vec<u8> {
    let mut objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        vec![],
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Courier /Encoding /WinAnsiEncoding >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Courier-Bold /Encoding /WinAnsiEncoding >>".to_vec(),
    ];
    let mut kids = vec![];
    for lines in pages {
        let mut stream = b"BT\n".to_vec();
        let mut y = PAGE_H - MARGIN - FONT_SIZE;
        for (text, bold) in lines {
            if !text.is_empty() {
                let font = if *bold { 2 } else { 1 };
                stream.extend_from_slice(format!("/F{font} {FONT_SIZE} Tf 1 0 0 1 {MARGIN} {} Tm (", num(y)).as_bytes());
                stream.extend(escape(text));
                stream.extend_from_slice(b") Tj\n");
            }
            y -= LEADING;
        }
        stream.extend_from_slice(b"ET\n");
        let content = objects.len() + 1;
        let mut body = format!("<< /Length {} >>\nstream\n", stream.len()).into_bytes();
        body.extend(stream);
        body.extend_from_slice(b"endstream");
        objects.push(body);
        kids.push(objects.len() + 1);
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {PAGE_W} {PAGE_H}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {content} 0 R >>"
            )
            .into_bytes(),
        );
    }
    let refs: Vec<String> = kids.iter().map(|k| format!("{k} 0 R")).collect();
    objects[1] = format!("<< /Type /Pages /Kids [{}] /Count {} >>", refs.join(" "), kids.len()).into_bytes();
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = vec![];
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
    out
}

/// Control final: marcadores de los valores ocultados que siguen en `text` (fuera de la lista de
/// excepciones). Vacío = sin hallazgos. Nunca devuelve los valores.
pub fn check_text(text: &str, redactor: &Redactor, result: &Value) -> Vec<String> {
    let originals = originals_of(result);
    let keys: HashMap<String, &str> = originals.iter().map(|(v, l)| (norm(v), l.as_str())).collect();
    let found: BTreeSet<String> = literal_hits(text, redactor, &originals)
        .into_iter()
        .map(|(s, e)| keys.get(&norm(&text[s..e])).map_or("?".into(), |l| l.to_string()))
        .collect();
    found.into_iter().collect()
}

/// PDF reconstruido de `sources` con las decisiones de `result`/`redactor`. Error
/// `privacy_check_failed` si el control final encuentra un valor ocultado en la salida.
pub fn rebuild_pdf(sources: &[&Document], result: &Value, redactor: &mut Redactor) -> Result<(Vec<u8>, Value), String> {
    let (pages, info) = layout(sources, redactor);
    let pages: Vec<Vec<Line>> = pages.into_iter().map(|l| l.into_iter().map(|(t, b)| (encode(&t), b)).collect()).collect();
    let written: String = pages.iter().flatten().map(|(t, _)| t.as_str()).collect::<Vec<_>>().join("\n");
    if !check_text(&written, redactor, result).is_empty() {
        return Err(PRIVACY_CHECK_FAILED.into());
    }
    let placeholders: BTreeSet<&str> =
        result["entities"].as_array().into_iter().flatten().filter_map(|e| e["placeholder"].as_str()).collect();
    let redactions: usize = placeholders.iter().map(|p| written.matches(p).count()).sum();
    let manual = !info.without_text.is_empty() || !info.unverified.is_empty() || info.ocr_pages > 0;
    let report = json!({
        "mode": "rebuilt",
        "pages": info.pages,
        "pages_out": pages.len(),
        "pages_verified": info.pages - info.without_text.len() - info.unverified.len(),
        "pages_without_text": info.without_text,
        "pages_unverified": info.unverified,
        "ocr_pages": info.ocr_pages,
        "redactions": redactions,
        "images_included": 0,
        "privacy_check": "passed",
        "manual_review": manual,
    });
    Ok((write(&pages), report))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_splits_on_words_and_long_words() {
        assert_eq!(wrap("uno dos tres", 7), vec!["uno dos", "tres"]);
        assert_eq!(wrap("abcdefghij", 4), vec!["abcd", "efgh", "ij"]);
        assert_eq!(wrap("", 4), vec![""]);
    }

    #[test]
    fn tables_are_padded_into_columns() {
        let rows = vec![vec!["Examen".into(), "Resultado".into()], vec!["Hb".into(), "13.1".into()]];
        let lines = table_lines(&rows);
        assert_eq!(lines[0].0, "Examen | Resultado");
        assert_eq!(lines[1].0, "Hb     | 13.1");
    }

    #[test]
    fn encode_replaces_what_winansi_cannot_write() {
        assert_eq!(encode("Página · ñ\u{1}✓"), "Página · ñ ?");
    }

    #[test]
    fn encode_writes_the_compatible_form() {
        // revisión de Codex aa02ac8: «SpO₂=98%» se escribía «SpO?=98%» (como Python)
        for (raw, written) in [
            ("SpO₂=98%", "SpO2=98%"),
            ("Na⁺=139", "Na+=139"),
            ("Cl−=103", "Cl-=103"),
            ("HCO3⁻=24", "HCO3-=24"),
            ("T°=37,2", "T°=37,2"),
            ("Sjögren", "Sjögren"),
            ("日本", "??"),
            ("a\u{1}b", "a b"),
        ] {
            assert_eq!(encode(raw), written, "{raw}");
        }
    }
}
