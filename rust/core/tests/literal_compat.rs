//! Valores con caracteres de compatibilidad («Nº», «2ª», «₂») (como tests/test_literal_compat.py).
//! Todos los datos son inventados.

use anonimizer_core::detector::Options;
use anonimizer_core::document::{Block, Document, Page};
use anonimizer_core::normalize::fuzzy_text_pattern;
use anonimizer_core::pipeline::anonymize_document;
use serde_json::json;

fn out(text: &str) -> String {
    let page = Page { number: 1, blocks: text.lines().map(Block::line).collect(), ocr: false, ocr_failed: false };
    let doc = Document { name: "nota.txt".into(), pages: vec![page], ..Default::default() };
    anonymize_document(&doc, &Options::from_value(&json!({"region": "CL"})))["text"].as_str().unwrap().to_string()
}

#[test]
fn values_with_compatibility_characters_are_hidden() {
    for (text, leaks) in [
        ("Domicilio: Los Aromos Nº 1234", &["Aromos", "1234"][..]),
        ("Domicilio: Calle 2ª 1234, Renca", &["1234", "Renca"][..]),
        ("Domicilio: Los Aromos 1234 Depto ₂", &["Aromos", "1234"][..]),
        ("Domicilio: Los Aromos Nº 1234\nVive en Los Aromos Nº 1234 con su hija.", &["Aromos", "1234"][..]),
        ("Domicilio: Los Aromos Nº 1234\nVive en Los Aromos No 1234 con su hija.", &["Aromos", "1234"][..]),
    ] {
        let o = out(text);
        for leak in leaks {
            assert!(!o.contains(leak), "{o:?}");
        }
    }
}

#[test]
fn plain_values_keep_the_same_pattern() {
    for value in ["Los Aromos 1234", "Peñalolén  2/3", "Pasaje Ñuble 45-B"] {
        let pattern = fuzzy_text_pattern(value, r"\s+");
        assert!(!pattern.contains("(?:"), "{pattern}");
        let re = fancy_regex::Regex::new(&format!("^{pattern}$")).unwrap();
        assert!(re.is_match(&value.to_lowercase()).unwrap(), "{value}");
    }
    assert!(fuzzy_text_pattern("Nº 5", r"\s+").contains("(?:º|"));
}

#[test]
fn a_result_after_the_address_keeps_both_properties() {
    // Revisión de Codex aa02ac8 (#33): la saturación se perdía dentro del domicilio.
    for result in ["SpO₂=98%", "SpO2=98%", "Na+=139", "T°=37,2"] {
        let o = out(&format!("Domicilio: Los Aromos 2345 {result}\nPA 120/80"));
        assert!(o.contains(result) && !o.contains("Aromos") && !o.contains("2345"), "{o}");
    }
}
