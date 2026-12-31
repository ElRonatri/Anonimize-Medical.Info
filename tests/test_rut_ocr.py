"""RUT deteriorados por el OCR (backend/anonymizer/rut_ocr.py): módulo 11 + contexto."""

from __future__ import annotations

import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "backend"))

from anonymizer import rut_ocr  # noqa: E402
from anonymizer.validators import v_run_cl  # noqa: E402


def canon(text: str) -> list[str]:
    return [c.canonical for c in rut_ocr.find(text)]


def test_module_11_matches_the_existing_validator():
    for n in range(1_000_000, 30_000_000, 7_919):
        for dv in "0123456789K":
            assert rut_ocr.valid_dv(str(n), dv) == v_run_cl(f"{n}-{dv}")


@pytest.mark.parametrize("text", [
    "AUT: 137755130", "RUT: 137755130", "RU7 13 775 513-0", "R U T  13.775.5I3-O", "R.U.N. 13775513-0",
    "RUT:\n13.775.513-0", "RUT 13.775.\n513-0", "RUN １３７７５５１３０", "R.U.T\u00a013.775.513\u20130",
    "Cédula: 13775513O", "AUT: 1377S513O", "Paciente Ana. 13775513 0 cama 2", "Ficha 4521. 137755130",
])
def test_damaged_or_unformatted_ruts_are_found(text):
    assert canon(text) == ["13.775.513-0"]


@pytest.mark.parametrize("text", [
    "Hb 137755130 mg", "Leucocitos 13.775.513 0 /uL", "Carga viral 137755130 copias/mL", "Folio 137755131",
    "presión 120 80 72 36", "Valor 1377551,30", "Valor 1377S513O",  # confusiones sin etiqueta: no
    "Lote 13775513\n0", "AUT: 1S7SSSlSO",  # demasiadas confusiones
])
def test_clinical_numbers_and_unsafe_guesses_are_not_ruts(text):
    assert canon(text) == []


def test_positions_are_those_of_the_original_text():
    text = "RUN １３７７５５１３０ fin"
    (c,) = rut_ocr.find(text)
    assert text[c.start:c.end] == "１３７７５５１３０" == c.raw


def test_labels():
    for word in ("RUT", "R.U.T.", "AUT", "RU7", "RUI", "Cédula", "C.I.", "run"):
        assert rut_ocr.is_id_label(word), word
    for word in ("Hb", "Folio", "Lote", "PA", "Cama"):
        assert not rut_ocr.is_id_label(word), word
