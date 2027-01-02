"""Revisión de Codex aa02ac8 en #20/#21: nombre invertido en la línea de abajo, analitos pegados al
domicilio y resto de calle con fecha. Cada caso comprueba la salida y que el verificador detectaría la fuga
(el texto sin censurar debe fallar). Datos inventados."""

from __future__ import annotations

import pytest

from anonymizer import guard, load_text
from anonymizer.pipeline import anonymize_document


def _out(text: str) -> str:
    return anonymize_document(load_text(text, "x.txt"), {"region": "CL", "output_format": "text"})["text"]


@pytest.mark.parametrize("text, hidden, kept", [
    ("Nombre: Jara\nRojas, Diego\nPA 120/80", ["Jara", "Rojas", "Diego"], "PA 120/80"),
    ("Paciente: Juan\nPérez Soto\nDg: Neumonía", ["Juan", "Pérez", "Soto"], "Dg: Neumonía"),
])
def test_the_name_that_continues_below_the_label_is_hidden(text, hidden, kept):
    out = _out(text)
    assert not any(h in out for h in hidden) and kept in out, out


@pytest.mark.parametrize("text", ["Nombre: Juan Pérez\nDiabetes Mellitus tipo 2",
                                  "Nombre: Ana Soto\nHipertensión Arterial"])
def test_a_diagnosis_below_the_name_is_kept(text):
    assert text.split("\n")[1] in _out(text)


@pytest.mark.parametrize("result", ["Na+=139", "Cl-=103", "HCO3-=24", "SpO₂=98%", "SpO2=98%", "K: 4,1", "T°=37,2"])
def test_a_result_after_the_address_is_kept_and_the_address_hidden(result):
    out = _out(f"Domicilio: Los Aromos 2345 {result}\nPA 120/80")
    assert result in out and "Aromos" not in out and "2345" not in out and "PA 120/80" in out, out


@pytest.mark.parametrize("unit", ["Dpto=5", "Interior=403", "Casa=12"])
def test_a_unit_after_the_address_is_still_hidden(unit):
    out = _out(f"Domicilio: Los Aromos 2345 {unit}\nPA 120/80")
    assert unit.split("=")[1] not in out.split("\n")[0], out


def test_the_guard_reviews_a_name_left_below_a_hidden_name():
    left = "Nombre: [PACIENTE_1]\nRojas, Diego\nPA 120/80"
    assert guard.verdict(guard.scan(left)) != "pass"
    for text in ("Nombre: [PACIENTE_1]\nDiabetes Mellitus\nPA 120/80", "Nombre: [PACIENTE_1]\nPA 120/80"):
        assert guard.verdict(guard.scan(text)) == "pass", text


def test_the_guard_blocks_the_rest_of_a_street_after_an_address_marker():
    assert guard.verdict(guard.scan("[DIRECCION_1] de Julio 4532\nPA 120/80")) == "block"
    assert guard.verdict(guard.scan("[DIRECCION_1] de Mayo 12")) == "block"
    for text in ("[DIRECCION_1] 5U de insulina", "[DIRECCION_1] de Metformina 850 mg",
                 "Domicilio: [DIRECCION_1] de Ñuñoa"):
        assert guard.verdict(guard.scan(text)) != "block", text


@pytest.mark.parametrize("text", ["paciente - valentina vasquez castro\nEdad: 54 años",
                                  "Dirección - Av. Grecia 2418\nPA 120/80", "Teléfono – +56 9 8765 4321"])
def test_the_guard_reads_a_dash_after_a_label_as_a_separator(text):
    """Integración #20 + #27: con el domicilio ya oculto, quedaba «paciente - valentina …» en verde."""
    assert guard.verdict(guard.scan(text)) == "block", text


@pytest.mark.parametrize("text", ["Paciente - ingresa por dolor abdominal", "Calle - sin datos",
                                  "Diagnóstico - Neumonía", "Paciente: [PACIENTE_1]"])
def test_a_dash_after_a_label_with_no_data_passes(text):
    assert guard.verdict(guard.scan(text)) == "pass", text


@pytest.mark.parametrize("text", ["Estimado colega: derivo a [PERSONA_1], Yerko, contactar al [TELEFONO_1].",
                                  "Paciente: [PACIENTE_1], Francisco."])
def test_a_given_name_after_a_person_marker_is_not_green(text):
    """Integración con #41: «[PERSONA_1], Yerko,» se entregaba sin aviso."""
    assert guard.verdict(guard.scan(text)) != "pass", text


@pytest.mark.parametrize("text", ["[PACIENTE_1], 54 años.", "[PACIENTE_1], Diabetes Mellitus.",
                                  "Control: [PACIENTE_1], Control en 1 mes."])
def test_a_clinical_phrase_after_a_person_marker_passes(text):
    assert guard.verdict(guard.scan(text)) == "pass", text


@pytest.mark.parametrize("text", ["Contactar al 56 9 14l45470.", "fono 9 68B4 8449", "llamar al 9 3891 B163 hoy",
                                  "+5698633845l", "+S6-9-5B32-1366"])
def test_a_mobile_with_ocr_letters_is_blocked(text):
    """Integración con #41: los móviles con letras del OCR se entregaban sin aviso."""
    assert guard.verdict(guard.scan(text)) == "block", text


@pytest.mark.parametrize("text", ["PA 120/80 FC 88 T 36,5", "Dosis 9 BOLSILLO", "Contactar al [TELEFONO_1]."])
def test_clinical_text_without_a_mobile_passes(text):
    assert guard.verdict(guard.scan(text)) == "pass", text
