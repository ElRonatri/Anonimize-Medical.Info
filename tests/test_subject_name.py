"""Nombre como sujeto de una oración con verbo clínico (revisión de Codex 8bb6657, synth_corpus.py:209).

Con OCR malo, el contexto de la página 1 («derivo a …») puede perderse y el nombre de la página 2 («Se
adjuntan antecedentes. Marta Rojas no presenta alergias») quedaba visible. Datos inventados."""

from __future__ import annotations

import pytest

from anonymizer.document import Block, Document, Page
from anonymizer.pipeline import anonymize_document

PAGE2 = "Se adjuntan antecedentes. Marta Rojas no presenta alergias conocidas."


def _two_pages(p1: str, p2: str) -> str:
    doc = Document(name="x.pdf", pages=[Page(1, [Block("line", p1)], ocr=True), Page(2, [Block("line", p2)], ocr=True)])
    return anonymize_document(doc, {"region": "CL", "output_format": "text"})["text"]


@pytest.mark.parametrize("page1", [
    "Estimado colega: deriv0 a Marta Rojas Soto por neumonía.",  # OCR: «0» por «o» en el contexto
    "Estimado colega: denvo a Marta Rojas Soto por neumonía.",
    "Estimado colega: derivo aMarta Rojas Soto por neumonía.",  # OCR: espacio perdido
    "Estimado colega: derivo a Marta R0jas Soto por neumonía.",  # OCR: apellido dañado en la página 1
])
def test_the_name_on_page_two_is_hidden_when_ocr_breaks_page_one(page1):
    out = _two_pages(page1, PAGE2)
    assert "Marta Rojas" not in out and "alergias" in out, out


@pytest.mark.parametrize("sentence", [
    "Evolución: Juan Pérez refiere dolor.", "Ana María Soto Pérez acude a control.",
    "Control. Pedro Salas niega fiebre.",
])
def test_a_subject_name_with_a_clinical_verb_is_hidden(sentence):
    out = _two_pages("Sin datos.", sentence)
    name = " ".join(sentence.split(": ")[-1].split(". ")[-1].split()[:2])
    assert name not in out, out


@pytest.mark.parametrize("sentence", [
    "Control. Diabetes Mellitus presenta descompensación.", "Síndrome Guillain Barré presenta mejoría.",
    "Insuficiencia Cardiaca se encuentra compensada.", "Enfermedad Crohn cursa en remisión.",
    "Control: Presión Arterial se mantiene estable.", "Escala Glasgow se mantiene en 15.",
    "Hipertensión Arterial se mantiene controlada.", "Artritis Reumatoide se encuentra activa.",
    "Lupus Eritematoso cursa estable.", "Unidad Coronaria recibe traslado.",
    "Médico tratante: Dr. Pedro Salinas Mora. Dr. Salinas Mora refiere buena evolución.",
])
def test_clinical_subjects_are_kept(sentence):
    assert _two_pages("Sin datos.", sentence).strip().endswith(sentence), sentence
