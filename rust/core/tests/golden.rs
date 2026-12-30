//! Pruebas doradas: cada caso de `rust/golden/corpus.jsonl` (grabado desde el motor Python con
//! `scripts/golden_rust.py`) debe dar exactamente el mismo resultado en Rust.

use anonimizer_core::document::Document;
use anonimizer_core::{lang, render};
use serde_json::Value;

fn corpus() -> Vec<Value> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../golden/corpus.jsonl");
    std::fs::read_to_string(path)
        .expect("falta rust/golden/corpus.jsonl (python scripts/golden_rust.py)")
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn doc(case: &Value) -> Document {
    serde_json::from_value(case["doc"].clone()).unwrap()
}

/// Compara y junta las diferencias (para ver todas de una vez, no sólo la primera).
fn check(failures: &mut Vec<String>, id: &str, what: &str, got: &str, want: &str) {
    if got != want {
        let line = got.lines().zip(want.lines()).position(|(a, b)| a != b).unwrap_or(0);
        failures.push(format!(
            "{id} [{what}] línea {line}:\n  rust:   {:?}\n  python: {:?}",
            got.lines().nth(line).unwrap_or(""),
            want.lines().nth(line).unwrap_or("")
        ));
    }
}

fn report(failures: Vec<String>, total: usize) {
    if !failures.is_empty() {
        panic!("{} de {total} casos distintos:\n{}", failures.len(), failures.join("\n"));
    }
}

#[test]
fn language_detection_matches_python() {
    let cases = corpus();
    let mut failures = vec![];
    for case in &cases {
        let got = lang::detect_language(&doc(case).full_text(), "es");
        let want = case["expected"]["detected_language"].as_str().unwrap();
        check(&mut failures, case["id"].as_str().unwrap(), "idioma", &got, want);
    }
    report(failures, cases.len());
}

#[test]
fn render_without_redaction_matches_python() {
    let cases = corpus();
    let mut failures = vec![];
    for case in &cases {
        let d = doc(case);
        let language = case["expected"]["language"].as_str().unwrap();
        let markers = case["options"]["page_markers"].as_bool().unwrap();
        for fmt in ["markdown", "text"] {
            let got = render::render(&d, &mut |s: &str| s.to_string(), fmt, language, markers);
            let want = case["expected"]["identity"][fmt].as_str().unwrap();
            check(&mut failures, case["id"].as_str().unwrap(), fmt, &got, want);
        }
    }
    report(failures, cases.len());
}

#[test]
fn strip_repeated_lines_keeps_python_behaviour() {
    // Igual que Python: membrete idéntico se conserva una vez; lo que sólo cambia en números
    // ("texto 2", "Página 3") se elimina siempre.
    use anonimizer_core::document::{Block, Page};
    let page = |n: u32, footer: &str| Page {
        number: n,
        blocks: vec![Block::line("CLÍNICA EJEMPLO"), Block::line(format!("texto {n}")), Block::line(if n == 1 { "uno" } else { "otro" }), Block::line(footer)],
        ocr: false,
        ocr_failed: false,
    };
    let d = Document { pages: vec![page(1, "Página 1"), page(2, "Página 2"), page(3, "Página 3")], ..Default::default() };
    let out = render::strip_repeated_lines(&d);
    let texts: Vec<Vec<&str>> = out.pages.iter().map(|p| p.blocks.iter().map(|b| b.text.as_str()).collect()).collect();
    assert_eq!(texts, vec![vec!["CLÍNICA EJEMPLO", "uno"], vec!["otro"], vec![]] as Vec<Vec<&str>>);
}

#[test]
fn anonymization_matches_python() {
    use anonimizer_core::{anonymize_document, Options};
    let cases = corpus();
    let mut failures = vec![];
    for case in &cases {
        let id = case["id"].as_str().unwrap();
        let result = anonymize_document(&doc(case), &Options::from_value(&case["options"]));
        let want = &case["expected"];
        check(&mut failures, id, "texto", result["text"].as_str().unwrap(), want["text"].as_str().unwrap());
        check(&mut failures, id, "idioma", result["language"].as_str().unwrap(), want["language"].as_str().unwrap());
        let (got_e, want_e) = (result["entities"].to_string(), want["entities"].to_string());
        if failures.last().is_none_or(|f| !f.starts_with(id)) {
            check(&mut failures, id, "entidades", &got_e, &want_e);
        }
    }
    report(failures, cases.len());
}

fn fnv1a64(data: &[u8]) -> String {
    let h = data.iter().fold(0xCBF2_9CE4_8422_2325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x0100_0000_01B3));
    format!("{h:016x}")
}

#[test]
fn exports_match_python() {
    use anonimizer_core::export::{document_xml, to_json};
    let cases: std::collections::HashMap<String, Value> =
        corpus().into_iter().map(|c| (c["id"].as_str().unwrap().to_string(), c)).collect();
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../golden/export.jsonl");
    let mut failures = vec![];
    let mut total = 0;
    for line in std::fs::read_to_string(path).unwrap().lines() {
        let want: Value = serde_json::from_str(line).unwrap();
        let case = &cases[want["id"].as_str().unwrap()];
        let exp = &case["expected"];
        let text = match want["variant"].as_str().unwrap() {
            "result" => exp["text"].as_str().unwrap(),
            "identity_md" => exp["identity"]["markdown"].as_str().unwrap(),
            _ => exp["identity"]["text"].as_str().unwrap(),
        };
        let markdown = want["markdown"].as_bool().unwrap();
        total += 1;
        let xml = document_xml(text, markdown);
        let tag = format!("{} {}", want["id"], want["variant"]);
        if fnv1a64(xml.as_bytes()) != want["document"].as_str().unwrap() {
            failures.push(format!("{tag}: document.xml distinto ({} vs {} bytes)", xml.len(), want["document_len"]));
        }
        let meta = serde_json::json!({
            "name": "documento.pdf", "language": exp["language"], "format": if markdown { "markdown" } else { "text" },
            "pages": case["doc"]["pages"].as_array().unwrap().len(), "ocr_pages": 0,
            "replacements": exp["replacements"], "entities": exp["entities"],
        });
        let json = to_json(text, &meta, "2026-01-01T00:00:00+00:00");
        if fnv1a64(json.as_bytes()) != want["json"].as_str().unwrap() {
            failures.push(format!("{tag}: JSON distinto"));
        }
    }
    assert!(total > 300);
    assert!(failures.is_empty(), "{} de {total}:\n{}", failures.len(), failures.join("\n"));
}
