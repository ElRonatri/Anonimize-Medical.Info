// «paciente: díaz quispe, paula»: el nombre de pila tras la coma (como tests/test_comma_name.py).
use anonimizer_core::detector::Options;
use anonimizer_core::document::{Block, Document, Page};
use anonimizer_core::pipeline::anonymize_document;
use serde_json::json;

fn out(text: &str) -> String {
    let page = Page { number: 1, blocks: text.lines().map(Block::line).collect(), ocr: false, ocr_failed: false };
    let doc = Document { name: "nota.txt".into(), pages: vec![page], ..Default::default() };
    let opts = Options::from_value(&json!({"region": "CL"}));
    anonymize_document(&doc, &opts)["text"].as_str().unwrap().to_string()
}

#[test]
fn the_given_name_after_the_comma_is_hidden() {
    for (text, leaks) in [
        ("paciente: díaz quispe, paula\nEdad: 40 años", &["díaz", "quispe", "paula"][..]),
        ("Paciente: díaz quispe, paula andrea | Edad: 40", &["díaz", "paula", "andrea"][..]),
        ("nombre: rojas soto, camila\nPA 120/80", &["rojas", "camila"][..]),
    ] {
        let o = out(text).to_lowercase();
        for leak in leaks {
            assert!(!o.contains(leak), "{text} -> {o}");
        }
    }
}

#[test]
fn a_clinical_word_after_the_comma_is_kept() {
    for (text, kept) in [
        ("paciente: rojas soto, diabetico\nEdad 3", "diabetico"),
        ("paciente: rojas soto, consciente y orientada", "consciente y orientada"),
        ("paciente: juan soto, hipertenso", "hipertenso"),
        ("paciente: rojas soto, 54 años", "54 años"),
        ("paciente: rojas soto, afebril\nPA 120/80", "afebril"),
    ] {
        let o = out(text);
        assert!(o.contains(kept) && !o.to_lowercase().contains("rojas") && !o.to_lowercase().contains("soto"), "{text} -> {o}");
    }
}
