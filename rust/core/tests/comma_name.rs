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

#[test]
fn the_patient_in_a_bed_list_is_hidden() {
    for (text, leaks) in [
        ("Cama 1: Diaz Cortes, Sebastian, RUT 16.841.988 - 0. Dg: Insuficiencia cardíaca.", &["Diaz", "Sebastian"][..]),
        ("Cama 2: castillo zuniga, diego, RUT 10.577.154-1. Dg: Asma bronquial.", &["castillo", "diego"][..]),
        ("Cama 3: agustina carmen castro pérez, RUT 19.683.493-1. Dg: Fractura de radio distal.", &["agustina", "castro"][..]),
        ("Cama 4: Sebastián Prado Delgado | J18.9 | Neumonía", &["Prado", "Sebastián"][..]),
        ("- Cama 5: Tapia Quispe, Renata | 54 años", &["Tapia", "Renata"][..]),
    ] {
        let o = out(text);
        for leak in leaks {
            assert!(!o.contains(leak), "{text} -> {o}");
        }
        if let Some((_, dg)) = text.split_once("Dg:") {
            assert!(o.contains(dg.trim()), "{text} -> {o}");
        }
    }
}

#[test]
fn a_clinical_field_in_a_bed_list_is_kept() {
    for text in [
        "Cama 3: Paciente estable",
        "Cama 4: Sin cambios. Control mañana",
        "Cama 5: Neumonía adquirida en comunidad",
        "Cama 6: Libre",
        "Cama 7: Post operado colecistectomía",
        "Cama 8: apendicitis aguda operada",
        "Cama 9: Insuficiencia Cardiaca Descompensada",
        "Cama 10: Hipertensión arterial | control",
    ] {
        assert_eq!(out(text).trim(), text);
    }
}

#[test]
fn a_dash_after_a_label_that_opens_the_line_separates() {
    for (text, leaks) in [
        ("Paciente - González Quispe, Camila\nEdad: 3 años", &["González", "Camila"][..]),
        ("paciente - valentina vasquez castro", &["valentina", "castro"][..]),
        ("Dirección – Av. Grecia 2418\nPA 120/80", &["Grecia", "2418"][..]),
    ] {
        let o = out(text);
        for leak in leaks {
            assert!(!o.contains(leak), "{text} -> {o}");
        }
    }
    for text in [
        "Paciente - ingresa por dolor abdominal",
        "Paciente - 54 años",
        "Nombre: Sin datos",
        "Paciente - Sin antecedentes",
        "Nombre - Sin datos\nSin antecedentes mórbidos",
        "Control post operatorio - sin complicaciones",
    ] {
        // la salida puede dar formato Markdown a «Etiqueta: valor»: se comprueba que no haya marcador
        let o = out(text);
        let kept = text.rsplit(&[':', '-'][..]).next().unwrap().trim();
        assert!(!o.contains('[') && o.contains(kept), "{text} -> {o}");
    }
}
