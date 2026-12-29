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
