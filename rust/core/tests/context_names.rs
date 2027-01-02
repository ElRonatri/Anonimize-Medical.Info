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
        // nombres que no están en ninguna lista, extranjeros, compuestos o en minúscula
        ("Acude con su madre renata Flores para control de salud.", "renata"),
        ("Acude con su madre renata flores para control de salud.", "flores"),
        // revisión de Codex 0a8f9e7: «rama» es un apellido, no un término clínico suelto
        ("Acude con su madre renata rama para control.", "rama"),
        ("Acude con su madre rama flores para control.", "flores"),
        ("Acompañado por kwame mensah boateng, vecino.", "mensah"),
        ("Se informa a su hija, maría de los ángeles soto.", "ángeles"),
        ("Se conversa con familiar responsable: ignacio errázuriz", "errázuriz"),
        ("Cuidador principal: esposa yolanda pérez-cotapos", "cotapos"),
        ("Contacto de emergencia: hermano jürgen müller (+56 9 1234 5678)", "müller"),
        ("Representante legal: aurelio sandoval", "sandoval"),
        ("Paciente identificado como facundo ñancupil", "ñancupil"),
        ("Derivado por su tía edelmira cárcamo", "cárcamo"),
        // RUT con la etiqueta deteriorada, confusiones de OCR, Unicode y saltos de línea
        ("AUT: 137755130", "137755130"),
        ("AUT: 1377S513O", "1377S513O"),
        ("RUN １３７７５５１３０", "１３７７５５"),
        ("RUT 13.775.\n513-0", "513-0"),
        ("Paciente Ana. 13775513 0 cama 2", "13775513"),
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
        ("Antecedentes familiares: madre diabetes mellitus tipo 2, padre hipertensión arterial.", "diabetes mellitus tipo 2"),
        ("Padre fallecido por infarto agudo al miocardio.", "Padre fallecido por infarto agudo al miocardio."),
        ("Derivado por dolor torácico atípico.", "Derivado por dolor torácico atípico."),
        ("Derivado por cardiología para ecocardiograma.", "Derivado por cardiología para ecocardiograma."),
        ("Acompañado por personal de enfermería.", "Acompañado por personal de enfermería."),
        ("Madre usuaria de insulina NPH 20 UI.", "Madre usuaria de insulina NPH 20 UI."),
        ("Abuela materna con enfermedad de Parkinson.", "Abuela materna con enfermedad de Parkinson."),
        ("Paciente identificado como portador de marcapasos.", "Paciente identificado como portador de marcapasos."),
        ("Tía con artritis reumatoide en tratamiento con metotrexato 15 mg semanal.", "metotrexato 15 mg semanal"),
        ("Hb 137755130 mg", "137755130"),
        ("Leucocitos 13.775.513 0 /uL", "13.775.513 0"),
        ("presión 120 80 72 36", "120 80 72 36"),
    ] {
        let got = out(text);
        assert!(got.contains(kept), "{text:?} -> {got:?}");
    }
}

#[test]
fn name_lists_match_python() {
    let py = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../backend/anonymizer/rules.py")).unwrap();
    for (name, rust) in [("PERSON_CONTEXT_LEAD", anonimizer_core::rules::PERSON_CONTEXT_LEAD), ("PERSON_CONTEXT_STOP", anonimizer_core::rules::PERSON_CONTEXT_STOP)] {
        let start = py.find(&format!("{name} = frozenset(\"\"\"")).unwrap() + name.len() + 16;
        let body = &py[start..start + py[start..].find("\"\"\"").unwrap()];
        assert_eq!(body.split_whitespace().collect::<Vec<_>>().join(" "), rust, "{name}");
    }
}

#[test]
fn a_sign_glued_to_the_surname_by_ocr_does_not_leave_it_visible() {
    // revisión de Codex 4f6731d (RapidOCR 200 ppp): «Núñez·» quedaba tras [PACIENTE_1] (como Python)
    for text in [
        "Laboratorio Clínico · Paciente: Isabel Soto Núñez· RUT 11242838-0",
        "Laboratorio Clínico · Paciente: Carmen Isabel Soto Espinoza·RUT 19.551.539-5",
        "Paciente: Isabel Soto Núñez•RUT 11242838-0",
    ] {
        let o = out(text);
        assert!(!o.contains("Núñez") && !o.contains("Espinoza") && !o.contains("Soto"), "{text} -> {o}");
    }
}

#[test]
fn a_split_address_after_av_is_hidden() {
    // fuzz-01234 (revisión de Codex f4e6f21): «DOMICILIO : AV.» y la dirección en la línea siguiente
    let o = out("RECETA MÉDICA\nRp: Atorvastatina 20 mg en la noche\nDOMICILIO : AV.\nPEDRO DE VALDIVIA 2552, BLOCK 1, PUENTE ALTO\n");
    assert!(!o.contains("VALDIVIA") && o.contains("Atorvastatina 20 mg"), "{o}");
}

#[test]
fn split_addresses_are_hidden_and_clinical_lines_are_kept() {
    // revisión de Codex 9291a09 (como Python)
    let o = out("DOMICILIO : AV.\n\nBRASIL 1234\nDiagnóstico: HTA");
    assert!(!o.contains("BRASIL 1234") && o.contains("HTA"), "{o}");
    let o = out("DOMICILIO : AV. PEDRO\nDE VALDIVIA 2552, BLOCK 1, PUENTE ALTO\nDiagnóstico: HTA");
    assert!(!o.contains("VALDIVIA 2552") && o.contains("HTA"), "{o}");
    for (line, kept) in [
        ("Diagnóstico: Neumonía", "Neumonía"),
        ("Glucosa 92 mg/dL", "Glucosa 92 mg/dL"),
        ("PA 120/80 mmHg", "PA 120/80 mmHg"),
        ("Atorvastatina 20 mg en la noche", "Atorvastatina 20 mg en la noche"),
    ] {
        let o = out(&format!("DOMICILIO : AV.\n{line}"));
        assert!(o.contains(kept) && !o.contains("[DIRECCION"), "{line} -> {o}");
    }
}

#[test]
fn an_equation_after_a_sensitive_field_is_kept() {
    // revisión de Codex 639e77f (como test_an_equation_after_a_sensitive_field_is_kept de Python)
    for (line, leaks, clinical) in [
        ("Domicilio= Los Aromos 1234 Hb= 13.2", &["Aromos", "1234"][..], "Hb= 13.2"),
        ("Nombre= Paula Soto pH = 7.35", &["Paula", "Soto"][..], "pH = 7.35"),
        ("RUT= 13.775.513-0 K= 4.1", &["13.775.513-0"][..], "K= 4.1"),
        ("Teléfono= +56 9 7123 4567 Na=139", &["7123 4567"][..], "Na=139"),
        ("Dirección: Los Leones 1234 PaCO2=40", &["Leones"][..], "PaCO2=40"),
        ("Domicilio= Los Aromos 1234 T°=37,2", &["Aromos", "1234"][..], "T°=37,2"),
        ("Domicilio= Los Aromos 1234 SatO2=98%", &["Aromos", "1234"][..], "SatO2=98%"),
        ("Domicilio: Los Aromos 1234 Na+=139", &["Aromos", "1234"][..], "Na+=139"),
        ("Domicilio: Los Aromos 1234 K+=4,1", &["Aromos", "1234"][..], "K+=4,1"),
        ("Domicilio: Los Aromos 1234 SpO₂=98%", &["Aromos", "1234"][..], "SpO₂=98%"),
        ("Domicilio: Los Aromos 1234 Tº=37,2", &["Aromos", "1234"][..], "Tº=37,2"),
    ] {
        let o = out(line);
        for leak in leaks {
            assert!(!o.contains(leak), "{o:?}");
        }
        assert!(o.contains(clinical), "{o:?}");
    }
}

#[test]
fn an_address_part_with_equals_is_not_a_lab_result() {
    // revisión de Codex 4d258f6 (como Python)
    for line in [
        "Domicilio: Los Aromos 1234 Depto=503, Providencia",
        "Domicilio: Los Aromos 1234 Block=2, Providencia",
        "Domicilio: Los Aromos 1234 Piso=5, Providencia",
        "Domicilio: Los Aromos 1234 Depto.=503, Providencia",
        "Domicilio: Los Aromos 1234 Interior=403, Providencia",
        "Domicilio: Los Aromos 1234 CP=7500000, Providencia",
        // revisión de Codex 8bb6657: otro campo del domicilio con «=»
        "Domicilio: Los Aromos 1234 Código postal=7500000",
        "Domicilio: Los Aromos 1234 Unidad=905",
    ] {
        let o = out(line);
        for leak in ["Aromos", "503", "=2", "=5", "403", "7500000", "Providencia", "905"] {
            assert!(!o.contains(leak), "{o:?}");
        }
    }
}

#[test]
fn a_postal_code_alone_is_hidden_with_its_label() {
    // revisión de Codex 8bb6657 (como Python)
    for (line, code) in [("Código postal: 7500000", "7500000"), ("Código postal=7500000", "7500000"), ("Zip code: 94110", "94110")] {
        let o = out(&format!("{line}\nPA 120/80 mmHg\nHb=13.2"));
        assert!(!o.contains(code) && o.contains("PA 120/80 mmHg") && o.contains("Hb=13.2"), "{o:?}");
    }
}

#[test]
fn a_result_with_a_charge_after_the_address_is_kept() {
    // Revisión de Codex aa02ac8 (#27): «Cl-=103» y «HCO3-=24» se perdían dentro del domicilio.
    for result in ["Cl-=103", "HCO3-=24", "Cl−=103", "HCO3⁻=24", "Na+=139"] {
        let o = out(&format!("Domicilio: Los Aromos 2345 {result}\nPA 120/80"));
        assert!(o.contains(result) && !o.contains("Aromos") && !o.contains("2345"), "{o}");
    }
}

#[test]
fn mobile_cl_single_block() {
    for phone in ["56 9 48142336", "56  9  48142336"] {
        let result = out(&format!("Contactar al {phone}, PA 120/80."));
        assert!(result.contains("Contactar al [TELEFONO_1], PA 120/80."));
    }
    for value in ["156 9 48142336", "56 9 481423369", "56 9 48142336.5", "56 9\n48142336"] {
        assert!(out(value).contains(value));
    }
}
