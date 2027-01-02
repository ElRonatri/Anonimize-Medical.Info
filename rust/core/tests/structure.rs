//! Analizador estructural (como tests/test_structure.py). Datos inventados.

use anonimizer_core::structure::{analyze, Field, MAX_FIELD_LINES};

const CLINICAL: &[&str] = &["glucosa", "neumonia", "neumonía", "atorvastatina", "hta", "hemoglobina"];

fn address(text: &str, pages: &[usize]) -> (Vec<String>, Field) {
    let lay = analyze(text, pages, &|w: &str| CLINICAL.contains(&w));
    let f = lay.fields.into_iter().find(|f| f.kind == "address").expect("address");
    (f.segments.iter().map(|&(a, b)| text[a..b].to_string()).collect(), f)
}

#[test]
fn an_address_continues_by_shape_not_by_a_fixed_number_of_lines() {
    for (text, expected) in [
        (
            "DOMICILIO : AV.\nLos Aromos\n2345, Depto 601, Providencia\nDiagnóstico: HTA",
            &["AV.", "Los Aromos", "2345, Depto 601, Providencia"][..],
        ),
        ("DOMICILIO : AV.\nLos Aromos\n2345 Providencia", &["AV.", "Los Aromos", "2345 Providencia"][..]),
        ("DOMICILIO : AV.\nLos Aromos\nN° 2345, Providencia", &["AV.", "Los Aromos", "N° 2345, Providencia"][..]),
        ("DOMICILIO : AV.\nLos Aromos\n2345 Providencia Hb=13.2", &["AV.", "Los Aromos", "2345 Providencia"][..]),
        ("DOMICILIO : AV.\n\nBRASIL 1234\nDiagnóstico: HTA", &["AV.", "BRASIL 1234"][..]),
        ("Domicilio: Los Aromos 1234\nDepto 503, Providencia\nGlucosa 92 mg/dL", &["Los Aromos 1234", "Depto 503, Providencia"][..]),
    ] {
        assert_eq!(address(text, &[0]).0, expected, "{text:?}");
    }
}

#[test]
fn clinical_lines_and_other_fields_never_join_the_address() {
    for line in [
        "Glucosa 92 mg/dL",
        "PA 120/80 mmHg",
        "Atorvastatina 20 mg en la noche",
        "Diagnóstico: Neumonía",
        "38,5 °C axilar",
        "2 comprimidos cada 8 horas",
        "## Indicaciones",
        "Cama 2: Luis Soto",
        "| Luis | HTA |",
    ] {
        let (values, f) = address(&format!("DOMICILIO : AV.\n{line}"), &[0]);
        assert_eq!(values, ["AV."], "{line}");
        assert!(!f.ambiguous);
    }
}

#[test]
fn limits_and_pages_send_the_field_to_review() {
    let text = "Domicilio: Av.\nLos Aromos\n2345\nDepto 601\nBlock 4\nTorre 2\nCasa 9\nPiso 3";
    let (values, f) = address(text, &[0]);
    assert!(values.len() == MAX_FIELD_LINES && f.ambiguous && f.closed_by == "limit");
    let text = "Domicilio: Los Aromos 1234\nDepto 503";
    let (values, f) = address(text, &[0, text.find("Depto").unwrap()]);
    assert!(values == ["Los Aromos 1234"] && f.ambiguous && f.closed_by == "page");
}

#[test]
fn a_result_on_the_first_line_closes_the_address() {
    // revisión de Codex 8bb6657 (como Python)
    // y con carga negativa (revisión de Codex aa02ac8)
    for line in [
        "Domicilio: Av. Los Aromos 2345 Na+=139",
        "Domicilio: Av. Los Aromos 2345 SpO₂=98%\nDepto 5",
        "Domicilio: Av. Los Aromos 2345 Cl-=103",
        "Domicilio: Av. Los Aromos 2345 HCO3⁻=24",
    ] {
        let (values, f) = address(line, &[0]);
        assert!(values == ["Av. Los Aromos 2345"] && !f.ambiguous, "{values:?}");
    }
}
