//! Nombres con letras latinas fuera del español (como `tests/test_latin_names.py`). Datos inventados.

use anonimizer_core::detector::Options;
use anonimizer_core::document::{Block, Document, Page};
use anonimizer_core::pipeline::anonymize_document;
use serde_json::json;

fn out(text: &str) -> String {
    let page = Page { number: 1, blocks: text.split('\n').map(Block::line).collect(), ocr: false, ocr_failed: false };
    let doc = Document { name: "x.txt".into(), pages: vec![page], ..Default::default() };
    anonymize_document(&doc, &Options::from_value(&json!({"region": "CL"})))["text"].as_str().unwrap().to_string()
}

#[test]
fn names_with_other_latin_letters_are_hidden() {
    let names = ["João Conceição Magalhães", "Łukasz Wiśniewski", "Ayşe Çelik", "Nguyễn Văn An",
                 "Ștefan Țurcanu", "Marián Žáková", "Søren Ågård"];
    let templates = ["Paciente: {}\nDiagnóstico: HTA", "Se adjuntan antecedentes de {}, RUT 12.345.678-5.",
                     "Derivo a {} por dolor torácico.", "Cama 3: {}, RUT 12.345.678-5. Dg: Neumonía."];
    for name in names {
        for t in templates {
            let text = t.replace("{}", name);
            let o = out(&text);
            for word in name.split_whitespace() {
                assert!(!o.contains(word), "quedó {word:?} en {o:?}");
            }
        }
    }
    for s in ["Reflejo de Babiński positivo a derecha.", "Síndrome de Sjögren en control.",
              "Síndrome de Ménière, vértigo recurrente.", "Signo de Lasègue negativo.", "Enfermedad de Crohn en remisión."] {
        assert!(out(s).contains(s), "{s}");
    }
}
