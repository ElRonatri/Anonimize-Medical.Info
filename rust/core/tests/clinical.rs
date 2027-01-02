//! Reconocedores clínicos (como tests/test_clinical.py). Datos inventados.

use anonimizer_core::clinical::{find_clinical, protected_intervals};

fn covered(text: &str, part: &str) -> bool {
    let i = text.find(part).unwrap();
    protected_intervals(text).iter().any(|&(a, b)| a <= i && i + part.len() <= b)
}

#[test]
fn the_critical_clinical_values_are_recognized() {
    for (text, part) in [
        ("Na+=139", "Na+=139"),
        ("K+=4,1", "K+=4,1"),
        ("SpO₂=98%", "SpO₂=98%"),
        ("T°=37,2", "T°=37,2"),
        ("Tº=37,2", "Tº=37,2"),
        ("PA 120/80 mmHg", "PA 120/80 mmHg"),
        ("Metformina 850 mg", "Metformina 850 mg"),
        ("Diabetes mellitus tipo 2", "Diabetes mellitus tipo 2"),
        ("Síndrome de Sjögren", "Síndrome de Sjögren"),
        ("Rango de referencia leucocitos: 4.500 - 11.000.", "4.500 - 11.000"),
        ("Losartán 50 mg cada 12 horas", "Losartán 50 mg cada 12 horas"),
        ("CIE-10: J18.9", "J18.9"),
        ("Signo de Murphy positivo", "Signo de Murphy positivo"),
    ] {
        assert!(covered(text, part), "{text}");
    }
}

#[test]
fn personal_data_is_never_a_clinical_interval() {
    for text in [
        "Domicilio: Los Aromos 1234",
        "RUT 13.775.513-0",
        "+56 9 8765 4321",
        "Sr. Parkinson",
        "Block 2, Depto 503",
        "CP=7500000",
        "Interior=403",
        "T 2345",
        "K 12",
        "Paciente: Litio Pérez",
        "Calle Salvador 1234",
    ] {
        assert!(find_clinical(text).is_empty(), "{text}");
    }
}

#[test]
fn a_diagnosis_ends_before_another_label_with_equals() {
    // Revisión de Codex aa02ac8 (#36): la protección clínica no debe cubrir al paciente.
    for (text, name) in [
        ("Diagnóstico: Neumonía Paciente= Jorge Rivera", "Jorge"),
        ("Dg: Diabetes mellitus tipo 2 RUT=12.345.678-5", "12.345"),
        ("Diagnóstico: Neumonía Nombre = Ana Soto", "Ana"),
    ] {
        assert!(!covered(text, name), "{text}");
    }
}
