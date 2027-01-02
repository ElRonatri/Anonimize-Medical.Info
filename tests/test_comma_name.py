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
