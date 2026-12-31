//! Semáforo de revisión por documento y por página. Port de `backend/anonymizer/review.py`.
//!
//! - **red**: dato personal casi seguro. No se exporta ni se copia.
//! - **yellow**: alertas ambiguas pendientes. No se exporta ni se copia hasta resolver cada una.
//! - **gray**: páginas que no se pudieron leer ni verificar; bloqueado salvo que el usuario acepte
//!   esas páginas en ese documento.
//! - **green**: sin alertas y todas las páginas verificadas. No es una garantía.
//!
//! Nunca devuelve valores: sólo categoría, regla, severidad, página y posición (en caracteres).

use crate::document::Document;
use crate::guard::{self, CRITICAL, REVIEW};
use crate::rx::{captures_all, fancy};
use fancy_regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::sync::LazyLock;

pub const RED: &str = "red";
pub const YELLOW: &str = "yellow";
pub const GRAY: &str = "gray";
pub const GREEN: &str = "green";
const NO_TEXT: [&str; 3] = ["no_text", "no_text_after_ocr", "some_pages_without_text"];

static PAGE_RE: LazyLock<Regex> =
    LazyLock::new(|| fancy(r"(?im)^(?:-{3}\s*)?[*=\s]*(?:P[áa]gina|Page)\s+(\d+)\b").expect("regex"));
static DOC_RE: LazyLock<Regex> =
    LazyLock::new(|| fancy(r"(?im)^[#=\s]*(?:Documento|Document)\s+(\d+)\s+(?:de|of)\s+\d+").expect("regex"));

/// «3» en un documento; «2:3» (documento 2, página 3) en la vista «todo junto».
pub fn page_label(doc_index: Option<usize>, page: u32) -> String {
    match doc_index {
        Some(d) => format!("{d}:{page}"),
        None => page.to_string(),
    }
}

/// Páginas sin verificar: OCR fallido o sin texto reconocido, página dañada, o escaneo sin texto.
pub fn incomplete_pages(docs: &[&Document]) -> Vec<String> {
    let combined = docs.len() > 1;
    let mut out = vec![];
    for (n, doc) in docs.iter().enumerate() {
        let mut errors = HashSet::new();
        for w in &doc.warnings {
            let parts: Vec<&str> = w.split(':').collect();
            if matches!(parts[0], "page_error" | "ocr_error") && parts.len() > 1 {
                if let Ok(p) = parts[1].parse::<u32>() {
                    errors.insert(p);
                }
            }
        }
        let no_text = doc.warnings.iter().any(|w| NO_TEXT.contains(&w.as_str()));
        for page in &doc.pages {
            if (page.ocr_failed && !page.ocr) || errors.contains(&page.number) || (no_text && page.empty()) {
                out.push(page_label(combined.then_some(n + 1), page.number));
            }
        }
    }
    out
}

pub fn page_labels(docs: &[&Document]) -> Vec<String> {
    let combined = docs.len() > 1;
    docs.iter()
        .enumerate()
        .flat_map(|(n, d)| d.pages.iter().map(move |p| page_label(combined.then_some(n + 1), p.number)))
        .collect()
}

fn chars_before(text: &str, byte: usize) -> usize {
    text[..byte].chars().count()
}

/// Inicio (en caracteres) de cada página marcada en el texto y su etiqueta, en orden.
fn locate(text: &str, combined: bool) -> Vec<(usize, String)> {
    let docs: Vec<(usize, usize)> = if combined {
        captures_all(&DOC_RE, text)
            .filter_map(|c| {
                let m = c.get(0)?;
                Some((chars_before(text, m.start()), c.get(1)?.as_str().parse().ok()?))
            })
            .collect()
    } else {
        vec![]
    };
    let mut marks = vec![];
    for c in captures_all(&PAGE_RE, text) {
        let (Some(m), Some(num)) = (c.get(0), c.get(1).and_then(|g| g.as_str().parse::<u32>().ok())) else {
            continue;
        };
        let start = chars_before(text, m.start());
        let doc = if combined {
            match docs.iter().rev().find(|(s, _)| *s <= start) {
                Some((_, d)) => Some(*d),
                None => continue,
            }
        } else {
            None
        };
        marks.push((start, page_label(doc, num)));
    }
    if combined {
        // un documento de una sola página no tiene marcador: su encabezado lo es
        for (start, d) in &docs {
            let prefix = format!("{d}:");
            if !marks.iter().any(|(_, l)| l.starts_with(&prefix)) {
                marks.push((*start, page_label(Some(*d), 1)));
            }
        }
        marks.sort();
    }
    marks
}

fn page_at(marks: &[(usize, String)], pos: usize, single: Option<&str>) -> Option<String> {
    let mut label = single.map(str::to_string);
    for (start, l) in marks {
        if *start > pos {
            break;
        }
        label = Some(l.clone());
    }
    label
}

/// Estado del semáforo para el texto que se exportaría (o copiaría).
pub fn review(text: &str, source: Option<&str>, docs: &[&Document], whitelist: &[String], accepted: &[String]) -> Value {
    let combined = docs.len() > 1;
    let mut labels = page_labels(docs);
    if labels.is_empty() {
        labels.push("1".into());
    }
    let findings = guard::scan(text, source, "text", whitelist);
    let marks = locate(text, combined);
    let single = (labels.len() == 1).then(|| labels[0].as_str());
    let placed: Vec<(Option<String>, &guard::Finding)> =
        findings.iter().map(|f| (page_at(&marks, f.start, single), f)).collect();
    let accepted: HashSet<&str> = accepted.iter().map(String::as_str).collect();
    let incomplete = incomplete_pages(docs);
    let pending: Vec<&String> = incomplete.iter().filter(|p| !accepted.contains(p.as_str())).collect();

    let mut pages = Map::new();
    let mut counts = [0usize; 4]; // green yellow red gray
    for l in &labels {
        let on = |sev: &str| placed.iter().any(|(p, f)| p.as_deref() == Some(l.as_str()) && f.severity == sev);
        let (level, i) = if on(CRITICAL) {
            (RED, 2)
        } else if on(REVIEW) {
            (YELLOW, 1)
        } else if pending.contains(&l) {
            (GRAY, 3)
        } else {
            (GREEN, 0)
        };
        counts[i] += 1;
        pages.insert(l.clone(), json!(level));
    }
    let status = if findings.iter().any(|f| f.severity == CRITICAL) {
        RED
    } else if !findings.is_empty() {
        YELLOW
    } else if !pending.is_empty() {
        GRAY
    } else {
        GREEN
    };
    let alerts: Vec<Value> = placed
        .iter()
        .map(|(p, f)| {
            let mut a = f.public();
            a["page"] = json!(p);
            a
        })
        .collect();
    json!({
        "status": status, "alerts": alerts, "pages": pages,
        "page_counts": {"green": counts[0], "yellow": counts[1], "red": counts[2], "gray": counts[3]},
        "total_pages": labels.len(), "incomplete_pages": incomplete, "pending_incomplete": pending,
        "unplaced_alerts": placed.iter().filter(|(p, _)| p.is_none()).count(),
    })
}

/// Páginas sin verificar que el usuario no aceptó en ese documento (vacío: se puede entregar).
pub fn incomplete_error(docs: &[&Document], accepted: &[String]) -> Vec<String> {
    incomplete_pages(docs).into_iter().filter(|p| !accepted.contains(p)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Block, Page};

    fn doc(pages: &[&str], warnings: &[&str], ocr_failed: &[u32]) -> Document {
        Document {
            name: "x".into(),
            warnings: warnings.iter().map(|s| s.to_string()).collect(),
            pages: pages
                .iter()
                .enumerate()
                .map(|(i, t)| Page {
                    number: i as u32 + 1,
                    blocks: if t.is_empty() { vec![] } else { vec![Block::line(*t)] },
                    ocr: false,
                    ocr_failed: ocr_failed.contains(&(i as u32 + 1)),
                })
                .collect(),
            ocr_engine: None,
        }
    }

    #[test]
    fn colors_per_page_and_document() {
        let d = doc(&["a", "b", "c"], &[], &[]);
        let text = "*Página 1*\n\nRUT: 13.775.513-0\n\n---\n\n*Página 2*\n\nSe adjunta 137755130\n\n---\n\n*Página 3*\n\nOk.\n";
        let r = review(text, None, &[&d], &[], &[]);
        assert_eq!(r["status"], json!("red"));
        assert_eq!(r["pages"], json!({"1": "red", "2": "yellow", "3": "green"}));
        assert!(!r.to_string().contains("137755130"));
        let r = review(text, None, &[&d], &["137755130".into()], &[]);
        assert_eq!((r["pages"]["2"].clone(), r["status"].clone()), (json!("green"), json!("red")));
        let clean = review("*Página 1*\n\nOk.\n\n---\n\n*Página 2*\n\nOk.\n\n---\n\n*Página 3*\n\nOk.\n", None, &[&d], &[], &[]);
        assert_eq!(clean["status"], json!("green"));
    }

    #[test]
    fn gray_pages_until_accepted() {
        let text = "*Página 1*\n\nOk.\n\n---\n\n*Página 2*\n\n> Página sin texto\n";
        for d in [doc(&["a", ""], &["some_pages_without_text"], &[]), doc(&["a", "b"], &[], &[2]), doc(&["a", ""], &["page_error:2:x"], &[])] {
            let r = review(text, None, &[&d], &[], &[]);
            assert_eq!((r["status"].clone(), r["pending_incomplete"].clone()), (json!("gray"), json!(["2"])));
            assert_eq!(review(text, None, &[&d], &[], &["2".into()])["status"], json!("green"));
        }
        assert!(incomplete_pages(&[&doc(&["a", ""], &[], &[])]).is_empty());
    }

    #[test]
    fn combined_and_text_markers() {
        let text = "# Documento 1 de 2\n\nDiagnóstico: asma.\n\n# Documento 2 de 2\n\n*Página 1*\n\nOk.\n\n---\n\n*Página 2*\n\nSe adjunta 137755130\n";
        let (a, b) = (doc(&["a"], &[], &[]), doc(&["b", "c"], &[], &[]));
        let r = review(text, None, &[&a, &b], &[], &[]);
        assert_eq!(r["pages"], json!({"1:1": "green", "2:1": "green", "2:2": "yellow"}));
        let plain = "===== Página 1 =====\n\nOk.\n\n===== Página 2 =====\n\nSe adjunta 137755130\n";
        assert_eq!(review(plain, None, &[&b], &[], &[])["pages"], json!({"1": "green", "2": "yellow"}));
    }
}
