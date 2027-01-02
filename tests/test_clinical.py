"""Reconocedores clínicos (fase 2a de docs/arquitectura-deteccion-v2.md). Datos inventados.

Cada reconocedor tiene su control negativo: un dato personal nunca cae en un intervalo clínico."""

from __future__ import annotations

import pytest

from anonymizer import clinical


def _kinds(text: str) -> list[tuple[str, str]]:
    return [(text[s.start:s.end], s.kind) for s in clinical.find_clinical(text)]


def _covered(text: str, part: str) -> bool:
    i = text.index(part)
    return any(a <= i and i + len(part) <= b for a, b in clinical.protected_intervals(text))


@pytest.mark.parametrize("text,part", [
    ("Na+=139", "Na+=139"), ("K+=4,1", "K+=4,1"), ("SpO₂=98%", "SpO₂=98%"), ("T°=37,2", "T°=37,2"),
    ("Tº=37,2", "Tº=37,2"), ("PA 120/80 mmHg", "PA 120/80 mmHg"), ("Metformina 850 mg", "Metformina 850 mg"),
    ("Diabetes mellitus tipo 2", "Diabetes mellitus tipo 2"), ("Síndrome de Sjögren", "Síndrome de Sjögren"),
    ("Hb 13.2 g/dL", "Hb 13.2 g/dL"), ("TSH: 2.3 uUI/mL", "TSH: 2.3 uUI/mL"), ("ALBÚMINA 4,0", "ALBÚMINA 4,0"),
    ("Rango de referencia leucocitos: 4.500 - 11.000.", "4.500 - 11.000"),
    ("Losartán 50 mg cada 12 horas", "Losartán 50 mg cada 12 horas"),
    ("Amoxicilina 500 mg cada 8 horas por 7 días", "Amoxicilina 500 mg cada 8 horas por 7 días"),
    ("Rp: Atorvastatina", "Atorvastatina"), ("Dg: Neumonía adquirida en la comunidad", "Neumonía adquirida"),
    ("CIE-10: J18.9", "J18.9"), ("Códigos I10 E11.9", "E11.9"), ("Colecistectomía laparoscópica", "Colecistectomía"),
    ("Signo de Murphy positivo", "Signo de Murphy positivo"), ("Escala de Barthel 85", "Escala de Barthel 85"),
    ("Síndrome de Guillain Barré", "Síndrome de Guillain Barré"), ("38,5 °C axilar", "38,5 °C"),
    ("FC 88 lpm", "FC 88 lpm"), ("SAT 97 %", "SAT 97 %"),
])
def test_the_critical_clinical_values_are_recognized(text, part):
    assert _covered(text, part), _kinds(text)


@pytest.mark.parametrize("text", [
    "Domicilio: Los Aromos 1234", "RUT 13.775.513-0", "+56 9 8765 4321", "Sr. Parkinson", "Block 2, Depto 503",
    "CP=7500000", "Interior=403", "T 2345", "K 12", "Nombre: Ana Pérez Soto", "Fecha de nacimiento: 12/03/1961",
    "Teléfono: 22 456 7890", "correo ana.perez@correo.cl", "Ficha 45123987", "Calle Salvador 1234",
])
def test_personal_data_is_never_a_clinical_interval(text):
    assert clinical.find_clinical(text) == [], _kinds(text)


def test_a_drug_without_dose_or_prescription_is_not_protected():
    # un apellido que coincide con un fármaco («Litio») no queda protegido fuera de contexto
    assert _kinds("Paciente: Litio Pérez") == []


def test_a_diagnosis_label_stops_at_the_next_field():
    text = "Diagnóstico: HTA   RUT: 13.775.513-0"
    spans = [(text[s.start:s.end], s.rule) for s in clinical.find_clinical(text)]
    assert spans == [("HTA", "dx_label")]


def test_a_bare_code_without_context_is_not_icd10():
    assert all(k != "icd10" for _, k in _kinds("Patente J18 en el estacionamiento"))


def test_lab_name_normalization():
    assert [clinical.lab_name(n) for n in ("Tº", "SpO₂", "Na+", "K⁺", "ALBÚMINA")] == [
        "t", "spo2", "na", "k", "albúmina"]


@pytest.mark.parametrize("text, name", [("Diagnóstico: Neumonía Paciente= Jorge Rivera", "Jorge"),
                                        ("Dg: Diabetes mellitus tipo 2 RUT=12.345.678-5", "12.345"),
                                        ("Diagnóstico: Neumonía Nombre = Ana Soto", "Ana")])
def test_a_diagnosis_ends_before_another_label_with_equals(text, name):
    """Revisión de Codex aa02ac8 (#36 clinical.py:115): la protección clínica no debe cubrir al paciente."""
    start = text.index(name)
    assert not any(s.start <= start < s.end for s in clinical.find_clinical(text)), text
