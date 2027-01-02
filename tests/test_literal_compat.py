"""Valores con caracteres de compatibilidad («Nº», «2ª», «₂»): el literal se busca tal cual en el texto.

Antes el patrón se armaba con la forma normalizada («no 1234») y no coincidía con el original
(«Nº 1234»): la dirección completa quedaba a la vista. Todos los datos son inventados."""

from __future__ import annotations

import re

import pytest

from anonymizer import load_text
from anonymizer.detector import fuzzy_text_pattern
from anonymizer.pipeline import anonymize_document

CASES = [
    ("Domicilio: Los Aromos Nº 1234", ["Aromos", "1234"]),
    ("Domicilio: Calle 2ª 1234, Renca", ["1234", "Renca"]),
    ("Domicilio: Los Aromos 1234 Depto ₂", ["Aromos", "1234"]),
    ("Domicilio: Los Aromos Nº 1234\nVive en Los Aromos Nº 1234 con su hija.", ["Aromos", "1234"]),
    ("Domicilio: Los Aromos Nº 1234\nVive en Los Aromos No 1234 con su hija.", ["Aromos", "1234"]),
]


def _out(text: str) -> str:
    return anonymize_document(load_text(text), {"output_format": "text", "region": "CL"})["text"]


@pytest.mark.parametrize("text,leaks", CASES)
def test_values_with_compatibility_characters_are_hidden(text, leaks):
    out = _out(text)
    for leak in leaks:
        assert leak not in out, out


def test_plain_values_keep_the_same_pattern():
    # sin caracteres de compatibilidad, igual que antes: sin alternativas y con las mismas equivalencias
    for value in ("Los Aromos 1234", "Peñalolén  2/3", "Pasaje Ñuble 45-B"):
        pattern = fuzzy_text_pattern(value)
        assert "(?:" not in pattern
        assert re.fullmatch(pattern, value.lower()), value
    assert "(?:º|" in fuzzy_text_pattern("Nº 5")
