//! Invisibles, ancho completo y tildes separadas (mismos casos que `tests/test_unicode_clean.py`).
//! Todos los datos son inventados.

use anonimizer_core::detector::Options;
use anonimizer_core::document::{Block, Document, Page};
use anonimizer_core::normalize::{clean_text, clean_with_map};
use anonimizer_core::pipeline::anonymize_document;
use serde_json::json;

fn out(text: &str) -> String {
    let page = Page { number: 1, blocks: text.split('\n').map(Block::line).collect(), ocr: false, ocr_failed: false };
    let doc = Document { name: "x.txt".into(), pages: vec![page], ..Default::default() };
    anonymize_document(&doc, &Options::from_value(&json!({"region": "CL"})))["text"].as_str().unwrap().to_string()
}

const CASES: &[(&str, &[&str], Option<&str>)] = &[
    ("RUT: 12.3\u{200b}45.678-5\nDiagnóstico: Neumonía", &["45.678", "12.3"], Some("Neumonía")),
    (
        "Se adjuntan antecedentes de Ju\u{200b}an Pé\u{200b}rez Soto, RUT 12.345.678-5.\nPA 120/80 mmHg",
        &["Ju", "rez Soto", "Pérez"],
        Some("PA 120/80 mmHg"),
    ),
    ("Paciente: Ju\u{200b}an Pé\u{200b}rez Soto\nGlucosa 92 mg/dL", &["Ju", "rez", "Soto"], Some("Glucosa 92 mg/dL")),
    ("Paciente: Mar\u{ad}ía Gonzá\u{ad}lez\nRUT: 12.345.678-5", &["Mar", "lez"], None),
    ("Correo: juan\u{2060}.perez@mail.cl\nHTA", &["juan", "perez"], Some("HTA")),
    ("\u{feff}Paciente: Rosa Elvira Muñoz\nHTA", &["Rosa", "Muñoz"], Some("HTA")),
    ("Paciente: Jose\u{301} Nu\u{301}n\u{303}ez\nHTA", &["Jos", "ez"], Some("HTA")),
    ("RUT: \u{202a}12.345.678-5\u{202c}\nHTA", &["345.678"], Some("HTA")),
    ("RUT: １２.３４５.６７８-５\nHTA", &["３４５", "345.678"], Some("HTA")),
];

#[test]
fn invisible_characters_do_not_leave_data_visible() {
    for (source, leaks, clinical) in CASES {
        // control: sin anonimizar, la fuga se ve
        assert!(leaks.iter().any(|l| clean_text(source).contains(l)), "{source:?}");
        let text = out(source);
        let visible = clean_text(&text);
        for leak in *leaks {
            assert!(!visible.contains(leak), "quedó {leak:?} en {text:?}");
        }
        if let Some(c) = clinical {
            assert!(visible.contains(c), "{text:?}");
        }
    }
}

#[test]
fn clean_text_rules_match_python() {
    assert_eq!(clean_text("a\u{200b}b\u{ad}c\u{2060}d\u{feff}e\u{200e}f"), "abcdef");
    assert_eq!(clean_text("１２３ＡＢＣ\u{3000}x"), "123ABC x");
    assert_eq!(clean_text("Jose\u{301}"), "José");
    assert_eq!(clean_text("línea\u{2028}otra"), "línea otra");
    let plain = "Paciente: José Núñez, PA 120/80 mmHg, SatO2 98 %, 37,5 °C";
    assert!(matches!(clean_text(plain), std::borrow::Cow::Borrowed(_)));
    let text = "Ju\u{200b}an Jose\u{301}";
    let (cleaned, index) = clean_with_map(text);
    assert_eq!(cleaned, "Juan José");
    let chars: Vec<char> = text.chars().collect();
    assert_eq!(index.iter().map(|&i| chars[i]).collect::<String>(), "Juan Jose");
    assert_eq!(Block::line("Ju\u{200b}an").text, "Juan");
    assert_eq!(Block::table(vec![vec!["1\u{200b}2".into(), "Ｘ".into()]]).rows, vec![vec!["12", "X"]]);
    let b: Block = serde_json::from_value(json!({"kind": "line", "text": "Ju\u{200b}an"})).unwrap();
    assert_eq!(b.text, "Juan");
}
