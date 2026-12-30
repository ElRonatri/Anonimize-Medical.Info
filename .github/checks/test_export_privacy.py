"""Control independiente con el PDF sintético de la suite."""
import pytest
from test_redact_pdf import make_pdf

from anonymizer import load_bytes, ocr
from anonymizer.redact_pdf import redact_pdf


def test_ocr_failure_blocks_export(monkeypatch):
    data = make_pdf()
    doc = load_bytes("scan.pdf", data, ocr_mode="force", ocr_engine="tesseract")
    assert doc.pages[0].ocr
    _, control = redact_pdf(data, doc, {}, labels=False)
    assert control["redactions"] > 0 and not control["page_errors"]

    def unavailable(*args, **kwargs):
        raise RuntimeError("synthetic OCR failure")

    monkeypatch.setattr(ocr, "ocr_word_lines", unavailable)
    with pytest.raises((RuntimeError, ValueError), match="(?i)(ocr|redact|censur|page|página)"):
        redact_pdf(data, doc, {}, labels=False)
