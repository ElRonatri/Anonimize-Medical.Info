"""Control independiente con el PDF sintético de la suite.

Si el OCR falla, vuelve vacío o pierde los datos del paciente en una página escaneada, la
exportación es segura si se bloquea (excepción) o si la página sale tapada entera (píxeles
oscuros e informe que lo dice). Nunca puede salir la página con sus datos visibles.
"""
import pytest

from anonymizer import load_bytes, ocr
from anonymizer.redact_pdf import redact_pdf, redact_pdfs_combined
from test_redact_pdf import _light_fraction, make_pdf


def _unavailable(*args, **kwargs):
    raise RuntimeError("synthetic OCR failure")


def _empty(*args, **kwargs):
    return []


_real_word_lines = ocr.ocr_word_lines


def _partial(page, engine):
    """El OCR real, pero sólo con la tercera línea (sin datos del paciente)."""
    return _real_word_lines(page, engine)[2:3]


def _scanned(filename="scan.pdf", **kwargs):
    data = make_pdf(**kwargs)
    doc = load_bytes(filename, data, ocr_mode="force", ocr_engine="tesseract")
    assert doc.pages[0].ocr
    return data, doc


def _blocked_or_hidden(export, page_index, page_number):
    try:
        out, report = export()
    except (RuntimeError, ValueError) as exc:
        assert any(w in str(exc).lower() for w in ("ocr", "redact", "censur", "page", "página"))
        return
    assert _light_fraction(out, page_index) < 0.001, "la página con OCR roto muestra su contenido"
    assert page_number in report["page_errors"] and report["pages_hidden"] >= 1


@pytest.mark.parametrize("broken", [_unavailable, _empty, _partial])
def test_ocr_failure_blocks_export(monkeypatch, broken):
    data, doc = _scanned()
    _, control = redact_pdf(data, doc, {}, labels=False)
    assert control["redactions"] > 0 and not control["page_errors"]

    monkeypatch.setattr(ocr, "ocr_word_lines", broken)
    _blocked_or_hidden(lambda: redact_pdf(data, doc, {}, labels=False), 0, 1)


@pytest.mark.parametrize("broken", [_unavailable, _empty, _partial])
def test_ocr_failure_blocks_combined_export(monkeypatch, broken):
    d1, d2 = make_pdf(), make_pdf(name="Qwmzk Ylbertso Prueba")
    doc1 = load_bytes("uno.pdf", d1, ocr_mode="off")
    _, doc2 = _scanned("dos.pdf", name="Qwmzk Ylbertso Prueba")

    monkeypatch.setattr(ocr, "ocr_word_lines", broken)
    _blocked_or_hidden(lambda: redact_pdfs_combined([(d1, doc1), (d2, doc2)], [doc1, doc2], {}, labels=False), 1, 2)


def _drop_last(page, engine):
    """El OCR real, pero sin su última línea (la segunda aparición del paciente)."""
    return _real_word_lines(page, engine)[:-1]


def test_losing_a_repeated_patient_blocks_export(monkeypatch):
    from test_redact_pdf import NAME

    extra = [("Paciente: " + NAME, 550)]
    data, doc = _scanned(extra=extra)
    monkeypatch.setattr(ocr, "ocr_word_lines", _drop_last)
    _blocked_or_hidden(lambda: redact_pdf(data, doc, {}, labels=False), 0, 1)

    d1 = make_pdf()
    doc1 = load_bytes("uno.pdf", d1, ocr_mode="off")
    _blocked_or_hidden(lambda: redact_pdfs_combined([(d1, doc1), (data, doc)], [doc1, doc], {}, labels=False), 1, 2)


def _repeat_first(page, engine):
    """El OCR real sin su última línea y con la primera repetida en el mismo lugar."""
    lines = _real_word_lines(page, engine)
    return lines[:-1] + [lines[0]]


def _repeat_first_shifted(page, engine):
    """Como `_repeat_first`, con la copia corrida 0,25 pt a la derecha."""
    lines = _real_word_lines(page, engine)
    shifted = [(t, x0 + 0.25, top, x1 + 0.25, bottom) for t, x0, top, x1, bottom in lines[0]]
    return lines[:-1] + [shifted]


@pytest.mark.parametrize("broken", [_repeat_first, _repeat_first_shifted])
def test_duplicated_detection_does_not_hide_a_lost_occurrence(monkeypatch, broken):
    from test_redact_pdf import NAME

    data, doc = _scanned(extra=[("Paciente: " + NAME, 550)])
    monkeypatch.setattr(ocr, "ocr_word_lines", broken)
    _blocked_or_hidden(lambda: redact_pdf(data, doc, {}, labels=False), 0, 1)
    d1 = make_pdf()
    doc1 = load_bytes("uno.pdf", d1, ocr_mode="off")
    _blocked_or_hidden(lambda: redact_pdfs_combined([(d1, doc1), (data, doc)], [doc1, doc], {}, labels=False), 1, 2)
