//! Revisión de Codex aa02ac8 (como tests/test_review_aa02ac8.py). Datos inventados.

use anonimizer_core::detector::Options;
use anonimizer_core::document::{Block, Document, Page};
use anonimizer_core::guard;
use anonimizer_core::pipeline::anonymize_document;
use serde_json::json;

fn out(text: &str) -> String {
    let page = Page { number: 1, blocks: text.lines().map(Block::line).collect(), ocr: false, ocr_failed: false };
    let doc = Document { name: "x.txt".into(), pages: vec![page], ..Default::default() };
    anonymize_document(&doc, &Options::from_value(&json!({"region": "CL"})))["text"].as_str().unwrap().to_string()
}

fn verdict(text: &str) -> &'static str {
    guard::verdict(&guard::scan(text, None, "text", &[]))
}

#[test]
fn the_name_that_continues_below_the_label_is_hidden_and_a_diagnosis_is_kept() {
    let o = out("Nombre: Jara\nRojas, Diego\nPA 120/80");
    assert!(!["Jara", "Rojas", "Diego"].iter().any(|h| o.contains(h)) && o.contains("PA 120/80"), "{o}");
    let o = out("Nombre: Juan Pérez\nDiabetes Mellitus tipo 2");
    assert!(o.contains("Diabetes Mellitus tipo 2"), "{o}");
}

#[test]
fn a_result_after_the_address_is_kept_and_the_address_hidden() {
    for result in ["Na+=139", "Cl-=103", "HCO3-=24", "SpO₂=98%", "K: 4,1", "T°=37,2"] {
        let o = out(&format!("Domicilio: Los Aromos 2345 {result}\nPA 120/80"));
        assert!(o.contains(result) && !o.contains("Aromos") && !o.contains("2345"), "{o}");
    }
    let o = out("Domicilio: Los Aromos 2345 Dpto=5\nPA 120/80");
    assert!(!o.lines().any(|l| l.contains("Dpto") && l.contains('5')), "{o}");
}

#[test]
fn the_guard_checks_a_name_below_and_the_rest_of_a_street() {
    assert_ne!(verdict("Nombre: [PACIENTE_1]\nRojas, Diego\nPA 120/80"), "pass");
    assert_eq!(verdict("Nombre: [PACIENTE_1]\nDiabetes Mellitus\nPA 120/80"), "pass");
    assert_eq!(verdict("[DIRECCION_1] de Julio 4532\nPA 120/80"), "block");
    assert_eq!(verdict("[DIRECCION_1] de Mayo 12"), "block");
    for text in ["[DIRECCION_1] 5U de insulina", "[DIRECCION_1] de Metformina 850 mg", "Domicilio: [DIRECCION_1] de Ñuñoa"] {
        assert_ne!(verdict(text), "block", "{text}");
    }
}

#[test]
fn the_guard_reads_a_dash_after_a_label_as_a_separator() {
    for text in ["paciente - valentina vasquez castro\nEdad: 54 años", "Dirección - Av. Grecia 2418\nPA 120/80", "Teléfono – +56 9 8765 4321"] {
        assert_eq!(verdict(text), "block", "{text}");
    }
    for text in ["Paciente - ingresa por dolor abdominal", "Calle - sin datos", "Diagnóstico - Neumonía", "Paciente: [PACIENTE_1]"] {
        assert_eq!(verdict(text), "pass", "{text}");
    }
}

#[test]
fn a_given_name_after_a_person_marker_is_not_green() {
    for text in ["Estimado colega: derivo a [PERSONA_1], Yerko, contactar al [TELEFONO_1].", "Paciente: [PACIENTE_1], Francisco."] {
        assert_ne!(verdict(text), "pass", "{text}");
    }
    for text in ["[PACIENTE_1], 54 años.", "[PACIENTE_1], Diabetes Mellitus.", "Control: [PACIENTE_1], Control en 1 mes."] {
        assert_eq!(verdict(text), "pass", "{text}");
    }
}

#[test]
fn a_mobile_with_ocr_letters_is_blocked() {
    for text in ["Contactar al 56 9 14l45470.", "fono 9 68B4 8449", "llamar al 9 3891 B163 hoy", "+5698633845l", "+S6-9-5B32-1366"] {
        assert_eq!(verdict(text), "block", "{text}");
    }
    for text in ["PA 120/80 FC 88 T 36,5", "Dosis 9 BOLSILLO", "Contactar al [TELEFONO_1]."] {
        assert_eq!(verdict(text), "pass", "{text}");
    }
}
