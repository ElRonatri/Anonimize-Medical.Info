"""«paciente: díaz quispe, paula»: el nombre de pila tras la coma quedaba visible (fuzz, minúsculas).

El nombre rotulado en minúscula se leía hasta la coma. Ahora también se toman una o dos palabras tras la
coma si terminan el campo y no son términos clínicos: el estado del paciente sigue visible."""

from __future__ import annotations

import pytest

from anonymizer import load_text
from anonymizer.pipeline import anonymize_document


def _out(text: str) -> str:
    return anonymize_document(load_text(text, "nota.txt"), {"region": "CL", "output_format": "text"})["text"]


@pytest.mark.parametrize("text, leaks", [
    ("paciente: díaz quispe, paula\nEdad: 40 años", ["díaz", "quispe", "paula"]),
    ("Paciente: díaz quispe, paula andrea | Edad: 40", ["díaz", "paula", "andrea"]),
    ("nombre: rojas soto, camila\nPA 120/80", ["rojas", "camila"]),
])
def test_the_given_name_after_the_comma_is_hidden(text, leaks):
    out = _out(text)
    for leak in leaks:
        assert leak not in out.lower(), out


@pytest.mark.parametrize("text, kept", [
    ("paciente: rojas soto, diabetico\nEdad 3", "diabetico"),
    ("paciente: rojas soto, consciente y orientada", "consciente y orientada"),
    ("paciente: juan soto, hipertenso", "hipertenso"),
    ("paciente: rojas soto, 54 años", "54 años"),
    ("paciente: rojas soto, afebril\nPA 120/80", "afebril"),
])
def test_a_clinical_word_after_the_comma_is_kept(text, kept):
    out = _out(text)
    assert kept in out and "rojas" not in out.lower() and "soto" not in out.lower(), out


@pytest.mark.parametrize("text, leaks", [
    ("Cama 1: Diaz Cortes, Sebastian, RUT 16.841.988 - 0. Dg: Insuficiencia cardíaca.", ["Diaz", "Sebastian"]),
    ("Cama 2: castillo zuniga, diego, RUT 10.577.154-1. Dg: Asma bronquial.", ["castillo", "diego"]),
    ("Cama 3: agustina carmen castro pérez, RUT 19.683.493-1. Dg: Fractura de radio distal.", ["agustina", "castro"]),
    ("Cama 4: Sebastián Prado Delgado | J18.9 | Neumonía", ["Prado", "Sebastián"]),
    ("- Cama 5: Tapia Quispe, Renata | 54 años", ["Tapia", "Renata"]),
])
def test_the_patient_in_a_bed_list_is_hidden(text, leaks):
    """Listado de camas (turnos del fuzz): el campo tras «Cama N:» es el paciente si tiene forma de nombre."""
    out = _out(text)
    for leak in leaks:
        assert leak not in out, out
    assert "Dg:" not in text or text.split("Dg:")[1].strip() in out, out


@pytest.mark.parametrize("text", [
    "Cama 3: Paciente estable", "Cama 4: Sin cambios. Control mañana", "Cama 5: Neumonía adquirida en comunidad",
    "Cama 6: Libre", "Cama 7: Post operado colecistectomía", "Cama 8: apendicitis aguda operada",
    "Cama 9: Insuficiencia Cardiaca Descompensada", "Cama 10: Hipertensión arterial | control",
])
def test_a_clinical_field_in_a_bed_list_is_kept(text):
    assert _out(text).strip() == text


@pytest.mark.parametrize("text, leaks", [
    ("Paciente - González Quispe, Camila\nEdad: 3 años", ["González", "Camila"]),
    ("paciente - valentina vasquez castro", ["valentina", "castro"]),
    ("Dirección – Av. Grecia 2418\nPA 120/80", ["Grecia", "2418"]),
])
def test_a_dash_after_a_label_that_opens_the_line_separates(text, leaks):
    out = _out(text)
    for leak in leaks:
        assert leak not in out, out


@pytest.mark.parametrize("text", [
    "Paciente - ingresa por dolor abdominal", "Paciente - 54 años", "Nombre: Sin datos",
    "Paciente - Sin antecedentes", "Nombre - Sin datos\nSin antecedentes mórbidos",
    "Control post operatorio - sin complicaciones",
])
def test_a_dash_or_an_empty_value_keeps_the_text(text):
    assert _out(text).strip() == text
