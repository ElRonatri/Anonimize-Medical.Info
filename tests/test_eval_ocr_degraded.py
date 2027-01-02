"""`scripts/eval_ocr_degraded.py`: la detección y la exportación se miden por separado.

Controles: una salida sin censurar cuenta todas las fugas; un bloqueo del control final no cuenta
como fuga exportada; una página vacía o leída en parte no entrega la imagen ni sus datos.
"""

from __future__ import annotations

import shutil
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "backend"))
sys.path.insert(0, str(ROOT / "scripts"))
sys.path.insert(0, str(ROOT / "tests"))

import eval_ocr_degraded as ev  # noqa: E402
from anonymizer import ocr, pipeline, rebuild_pdf  # noqa: E402
from test_corpus_eval import _text_pdf  # noqa: E402

CASE = {
    "id": "prueba",
    "pages": ["Paciente: Rosa Vadremkuz Soto\nRUT: 15.234.567-K\nDiagnostico: Neumonia."],
    "pii": [{"category": "PATIENT", "value": "Rosa Vadremkuz Soto"}, {"category": "ID", "value": "15.234.567-K"}],
}


def test_an_uncensored_export_counts_every_leak(monkeypatch):
    original = _text_pdf(CASE["pages"])
    monkeypatch.setattr(rebuild_pdf, "rebuild_pdf", lambda *a, **k: (original, {}))
    r = ev.evaluate_case(CASE, original, "tesseract")
    assert sorted(r["export_leaks"]) == ["ID", "PATIENT"] and not r["blocked"]
    assert r["detection_leaks"] == []  # la detección sí los encontró


def test_an_uncensored_detection_counts_every_leak(monkeypatch):
    original = _text_pdf(CASE["pages"])
    real = pipeline.anonymize_with_redactor

    def no_redaction(doc, options):
        result, redactor = real(doc, options)
        return {**result, "text": CASE["pages"][0]}, redactor

    monkeypatch.setattr(pipeline, "anonymize_with_redactor", no_redaction)
    r = ev.evaluate_case(CASE, original, "tesseract")
    assert sorted(r["detection_leaks"]) == ["ID", "PATIENT"]


def test_a_blocked_export_is_not_an_exported_leak(monkeypatch):
    def blocked(*_a, **_k):
        raise rebuild_pdf.PrivacyCheckError("bloqueado")

    monkeypatch.setattr(rebuild_pdf, "rebuild_pdf", blocked)
    r = ev.evaluate_case(CASE, _text_pdf(CASE["pages"]), "tesseract")
    assert r["blocked"] and r["export_leaks"] == [] and r["near_export"] == 0


@pytest.mark.skipif(not shutil.which("tesseract"), reason="sin Tesseract")
def test_empty_and_partially_read_pages_do_not_leak(monkeypatch):
    case = {**CASE, "pages": ["", CASE["pages"][0]]}
    data = ev.scanned_pdf(case["pages"], "limpio", 1)
    original = ocr.ocr_page

    def partial(pdf_page, engine=None):  # la página 2 sólo se lee en parte
        lines = original(pdf_page, engine)
        return lines[-1:] if pdf_page.page_number == 2 else lines

    monkeypatch.setattr(ocr, "ocr_page", partial)
    r = ev.evaluate_case(case, data, "tesseract")
    assert not r["blocked"] and r["export_leaks"] == [], r
    assert r["pages_without_text"] >= 1


def test_a_surname_left_with_a_glued_sign_counts_as_a_leak():
    """Revisión de Codex: «[PACIENTE_1] Vadremkuz· RUT» se contaba como sin fuga (distancia 1 con «·»)."""
    for text in ["[PACIENTE_1] Vadremkuz· RUT [RUN_CL_1]", "[PACIENTE_1] Vadremkuz|RUT", "[PACIENTE_1] Vadremkus RUT"]:
        assert ev.near_leaks(CASE, text) == ["PATIENT"], text
    assert ev.near_leaks(CASE, "[PACIENTE_1] · RUT [RUN_CL_1]") == []
