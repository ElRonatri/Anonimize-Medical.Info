"""Nombres con letras latinas fuera del español (portugués, polaco, rumano, turco, checo, nórdico,
vietnamita). Antes quedaban a la vista con etiqueta y en prosa. Todos los datos son inventados."""
from __future__ import annotations

import pytest

from anonymizer import load_text
from anonymizer.pipeline import anonymize_document

NAMES = ["João Conceição Magalhães", "Łukasz Wiśniewski", "Ayşe Çelik", "Nguyễn Văn An",
         "Ștefan Țurcanu", "Marián Žáková", "Søren Ågård"]
TEMPLATES = ["Paciente: {}\nDiagnóstico: HTA", "Se adjuntan antecedentes de {}, RUT 12.345.678-5.",
             "Derivo a {} por dolor torácico.", "Cama 3: {}, RUT 12.345.678-5. Dg: Neumonía."]


def _out(text: str) -> str:
    return anonymize_document(load_text(text, "x.txt"), {"region": "CL"})["text"]


@pytest.mark.parametrize("name", NAMES)
@pytest.mark.parametrize("template", TEMPLATES)
def test_names_with_other_latin_letters_are_hidden(name, template):
    text = template.format(name)
    assert name.split()[0] in text  # control: el original lo muestra
    out = _out(text)
    for word in name.split():
        assert word not in out, f"quedó {word!r} en {out!r}"


@pytest.mark.parametrize("sentence", [
    "Reflejo de Babiński positivo a derecha.",
    "Síndrome de Sjögren en control.",
    "Síndrome de Ménière, vértigo recurrente.",
    "Signo de Lasègue negativo.",
    "Enfermedad de Crohn en remisión.",
])
def test_clinical_eponyms_with_those_letters_are_kept(sentence):
    assert sentence in _out(sentence)
