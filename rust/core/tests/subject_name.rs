//! Nombre como sujeto de una oración con verbo clínico (como tests/test_subject_name.py). Datos inventados.

use anonimizer_core::detector::Options;
use anonimizer_core::document::{Block, Document, Page};
use anonimizer_core::pipeline::anonymize_document;
use serde_json::json;

fn two_pages(p1: &str, p2: &str) -> String {
    let page = |n: u32, t: &str| Page { number: n, blocks: vec![Block::line(t)], ocr: true, ocr_failed: false };
    let doc = Document { name: "x.pdf".into(), pages: vec![page(1, p1), page(2, p2)], ..Default::default() };
    let opts = Options::from_value(&json!({"region": "CL", "output_format": "text"}));
    anonymize_document(&doc, &opts)["text"].as_str().unwrap().to_string()
}

#[test]
fn the_name_on_page_two_is_hidden_when_ocr_breaks_page_one() {
    for p1 in [
        "Estimado colega: deriv0 a Marta Rojas Soto por neumonía.",
        "Estimado colega: derivo aMarta Rojas Soto por neumonía.",
        "Estimado colega: derivo a Marta R0jas Soto por neumonía.",
    ] {
        let out = two_pages(p1, "Se adjuntan antecedentes. Marta Rojas no presenta alergias conocidas.");
        assert!(!out.contains("Marta Rojas") && out.contains("alergias"), "{out}");
    }
}

#[test]
fn clinical_subjects_are_kept() {
    for s in [
        "Control. Diabetes Mellitus presenta descompensación.",
        "Insuficiencia Cardiaca se encuentra compensada.",
        "Escala Glasgow se mantiene en 15.",
        "Unidad Coronaria recibe traslado.",
        "Lupus Eritematoso cursa estable.",
    ] {
        assert!(two_pages("Sin datos.", s).trim_end().ends_with(s), "{s}");
    }
}

#[test]
fn a_subject_name_damaged_by_ocr_is_hidden_but_clinical_digits_are_not_names() {
    for (text, leak) in [
        ("Se adjuntan antecedentes. Marta R0jas no presenta alergias conocidas.", "R0jas"),
        ("Evolución. Ro5a Tapia refiere cefalea leve.", "Ro5a"),
        ("Control. Pedro Mu8oz Díaz acude a control.", "Mu8oz"),
    ] {
        let o = two_pages(text, "Sin otros hallazgos.");
        assert!(!o.contains(leak), "{o}");
    }
    let o = two_pages("Se adjuntan antecedentes. Marta R0jas no presenta alergias.", "Llamar a Marta mañana.");
    assert!(!o.contains("Marta"), "{o}");
    for text in [
        "Diabetes Tipo1 presenta buen control.",
        "Hemoglobina A1c presenta descenso.",
        "Vitamina B12 presenta valores bajos.",
        "Covid19 Positivo presenta fiebre.",
        "Marta R00jas no presenta alergias.",
    ] {
        let o = two_pages(text, "Sin otros hallazgos.");
        assert!(o.contains(text), "{o}");
    }
}

#[test]
fn the_name_read_through_ocr_is_hidden_wherever_it_repeats() {
    for (p1, p2, hidden) in [
        ("Marta R0jas no presenta alergias.", "Marta Rojas.", &["Rojas", "Marta"][..]),
        ("Marta R0jas no presenta alergias.", "Firma: R0jas.", &["R0jas"][..]),
        ("Pedro Gonza1ez Díaz refiere cefalea.", "Control de Pedro González.", &["González", "Gonza1ez"][..]),
        ("Ana Mar1a Soto acude a control.", "Llamar a María Soto.", &["Mar1a", "Soto"][..]),
    ] {
        let o = two_pages(p1, p2);
        assert!(!hidden.iter().any(|h| o.contains(h)), "{o}");
    }
}
