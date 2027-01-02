"""PDF reconstruido: «SpO₂=98%» ya no se escribe «SpO?=98%» (revisión de Codex aa02ac8, rebuild_pdf.py:124).

Un carácter fuera de WinAnsi se escribe en su forma compatible si cabe; lo que se verifica es ese texto."""

from __future__ import annotations

import pypdfium2 as pdfium
import pytest

from anonymizer import load_text
from anonymizer.pipeline import anonymize_with_redactor
from anonymizer.rebuild_pdf import _encode, rebuild_pdf


@pytest.mark.parametrize("raw, written", [
    ("SpO₂=98%", "SpO2=98%"), ("Na⁺=139", "Na+=139"), ("Cl−=103", "Cl-=103"), ("HCO3⁻=24", "HCO3-=24"),
    ("T°=37,2", "T°=37,2"), ("Sjögren", "Sjögren"), ("日本", "??"), ("a\u0001b", "a b"),
])
def test_encode_writes_the_compatible_form(raw, written):
    assert _encode(raw) == written


def _pdf_text(data: bytes) -> str:
    pdf = pdfium.PdfDocument(data)
    try:
        return "\n".join(page.get_textpage().get_text_range() for page in pdf)
    finally:
        pdf.close()


def test_the_rebuilt_pdf_keeps_clinical_subscripts_and_still_hides_the_patient():
    doc = load_text("Paciente: Marta Rojas Soto\nSpO₂=98%  Na⁺=139  Cl−=103\nPA 120/80 mmHg", "x.txt")
    result, redactor = anonymize_with_redactor(doc, {"region": "CL"})
    pdf, _ = rebuild_pdf([doc], result, redactor)
    text = _pdf_text(pdf)
    for kept in ("SpO2=98%", "Na+=139", "Cl-=103", "PA 120/80 mmHg"):
        assert kept in text, text
    assert "?" not in text and "Rojas" not in text, text
