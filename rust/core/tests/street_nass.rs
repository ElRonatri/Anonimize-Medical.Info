//! Calles sin etiqueta, NASS y superposiciones (mismos casos que `tests/test_street_nass.py`).
//! Todos los datos son inventados, con la forma de MEDDOCAN train.

use anonimizer_core::detector::Options;
use anonimizer_core::document::{Block, Document, Page};
use anonimizer_core::pipeline::anonymize_document;
use serde_json::{json, Value};

fn out(text: &str, opts: Value) -> String {
    let page = Page { number: 1, blocks: text.lines().map(Block::line).collect(), ocr: false, ocr_failed: false };
    let doc = Document { name: "nota.txt".into(), pages: vec![page], ..Default::default() };
    anonymize_document(&doc, &Options::from_value(&opts))["text"].as_str().unwrap().to_string()
}

#[test]
fn an_unlabelled_street_is_hidden_with_its_floor_and_door() {
    for street in [
        "Calle Antracita 7, 4 Izq",
        "Paseo Vall d´Hebron, 119-129",
        "Avda. Collado De Tirobarra, 3, 2 C",
        "Calle de Verín, 19, 1B",
        "Avenida de Córdoba s/n",
        "Calle Tudela, 27, 4 der.",
        "Plaza de la Encarnación, 32",
        "Rúa do Vilar, 18",
        "Ctra. de Valencia, 21",
    ] {
        let o = out(&format!("Remitido por: Dra. Ana Gil Soto {street} 28036 Madrid. Control en 3 días."), json!({"region": "ES"}));
        assert!(!o.contains(street) && o.contains("Control en 3 días"), "{o}");
    }
    let o = out("domicilio= calle los aromos 2978 casa 25, ñuñoa\nPCR 12.4 mg/L", json!({"region": "CL"}));
    assert!(!o.contains("aromos") && o.contains("PCR 12.4 mg/L"), "{o}");
}

#[test]
fn the_social_security_number_is_hidden_and_clinical_text_is_kept() {
    for line in ["NASS: 26 63514095.", "NASS: 55-55012378-99.", "NUSS: 28 12345678 90", "Nº de afiliación: 28/12345678/90"] {
        let o = out(&format!("{line}\nPA 120/80 mmHg"), json!({"region": "ES"}));
        assert!(!o.contains("12345678") && !o.contains("63514095") && !o.contains("55012378"), "{o}");
        assert!(o.contains("PA 120/80 mmHg"), "{o}");
    }
    for (text, kept) in [("Se indica paseo de 30 minutos diarios.", "30 minutos"), ("Calle Sol 12, 3 a 5 veces al día", "5 veces")] {
        let o = out(text, json!({"region": "ES"}));
        assert!(o.contains(kept), "{o}");
    }
}

#[test]
fn when_two_data_touch_the_one_that_loses_is_not_left_visible() {
    let text = "Remitido por: Dra. Begoña Zalba Etayo Avda. San Juan Bosco, no 15 Hospital Clínico 50009 Zaragoza";
    let o = out(text, json!({"region": "ES", "anonymize_professionals": true}));
    for h in ["Begoña", "Zalba", "Etayo", "Bosco"] {
        assert!(!o.contains(h), "{o}");
    }
}

#[test]
fn doses_after_a_street_are_kept_and_a_date_in_the_street_name_is_hidden() {
    for (text, kept, hidden) in [
        ("Calle Norte 1234, 5 U de insulina", "5 U de insulina", "Norte"),
        ("Calle Norte 1234, 2 L de oxígeno", "2 L de oxígeno", "Norte"),
        ("Calle Sol 12 5U de insulina", "5U de insulina", "Sol 12"),
        ("Calle de 9 de Julio 4532\nPA 120/80", "PA 120/80", "Julio"),
        ("Avenida 21 de Mayo 1250, 3 B", "", "Mayo"),
        ("Calle Los Aromos 1234 de Ñuñoa", "", "1234"),
    ] {
        let o = out(text, json!({"region": "CL"}));
        assert!(o.contains(kept) && !o.contains(hidden), "{o}");
    }
}
