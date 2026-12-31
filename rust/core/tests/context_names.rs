//! Reglas sin etiqueta y valores rotulados ilegibles (mismos casos que
//! `tests/test_corpus_eval.py` en Python). Todos los datos son inventados.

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
fn unlabelled_identifiers_are_hidden() {
    for (text, leak) in [
        ("Cama 2: Juan Pedro Rivera Flores, RUT 14.567.890-2. Dg: Neumonía.", "Rivera"),
        ("Estimado colega: derivo a Pedro Álvarez Díaz por dolor torácico.", "Álvarez"),
        ("Estimado colega: derivo a\nPedro Álvarez Díaz por dolor torácico.", "Álvarez"),
        ("Acompaña su hija Bernardita Quiroga, quien recibe indicaciones.", "Quiroga"),
        ("La paciente Rosa Tapia Jara refiere cefalea.", "Tapia"),
        ("Contactar al (2) 2333 1430 en horario hábil.", "2333"),
        ("Celular 9 8765 4321.", "8765"),
        // OCR: grupos separados y correo sin arroba
        ("Cama 3: Ana Mora, RUT 14. 029. 171-4,  Dg: Fractura.", "029"),
        ("Correo: tomas.munozSsalud cl", "munozSsalud"),
        ("Correo: tomas. munoz@salud. cl", "munoz"),
        ("Cama 2: Ana Ruiz RUT, 23. 613. 167 k.  Dg: Neumonía", "613"),
        ("Cama 2: Juan Rivera, RUT 14.782. 574-3.  Dg: Diabetes", "574"),
        ("Paciente: isabel Soto Nuñez - RUT 13.775.513-0", "isabel"),
        ("Cama 3: Cristóbal Morales Núñez. RUT 14.567.890-2. Dg: Fractura", "Morales"),
        ("Fecha de nacímiento: 28/05/1942", "1942"),
        ("Fecha denacimiento: 28/05/1942", "1942"),
        ("Cama 3: Cristóbal Morales Núñez. RUt 14.567.890-2. Dg: Fractura", "Morales"),
        ("Acude con su madre isabel Flores para control de salud.", "Flores"),
        ("Acude con su madre isabel flores para control de salud.", "flores"),
        ("Acude con su madre Isabel Flores para control de salud.", "Flores"),
    ] {
        let got = out(text);
        assert!(!got.contains(leak), "{text:?} -> {got:?}");
    }
}

#[test]
fn clinical_text_and_professionals_are_kept() {
    for (text, kept) in [
        ("Médico tratante: Dr. Andrés Valenzuela Ortiz RUT: 9.876.543-2", "Valenzuela"),
        ("Paciente Diabético Tipo 2 insulinorrequiriente.", "Diabético Tipo 2"),
        ("Signo de Murphy positivo. Escala de Glasgow 15.", "Murphy"),
        ("Plaquetas 245.000 /uL, leucocitos 7.200 /uL.", "245.000"),
        ("Su madre refiere dolor abdominal.", "Su madre refiere dolor abdominal."),
        ("su madre isabel refiere dolor", "su madre isabel refiere dolor"),
        ("Madre con diabetes tipo 2 e hipertensión.", "Madre con diabetes tipo 2 e hipertensión."),
        ("Hermano rosa tiene asma.", "Hermano rosa tiene asma."),
    ] {
        let got = out(text);
        assert!(got.contains(kept), "{text:?} -> {got:?}");
    }
}

#[test]
fn name_lists_match_python() {
    let py = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../backend/anonymizer/rules.py")).unwrap();
    for (name, rust) in [("GIVEN_NAMES", anonimizer_core::rules::GIVEN_NAMES), ("KIN_NAME_STOP", anonimizer_core::rules::KIN_NAME_STOP)] {
        let start = py.find(&format!("{name} = frozenset(\"\"\"")).unwrap() + name.len() + 16;
        let body = &py[start..start + py[start..].find("\"\"\"").unwrap()];
        assert_eq!(body.split_whitespace().collect::<Vec<_>>().join(" "), rust, "{name}");
    }
}
