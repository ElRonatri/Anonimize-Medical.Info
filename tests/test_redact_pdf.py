"""PDF censurado: misma página, datos tapados de forma irreversible."""

from __future__ import annotations

import io
import json
from pathlib import Path

import pytest

pdfium = pytest.importorskip("pypdfium2")
canvas_mod = pytest.importorskip("reportlab.pdfgen.canvas")

from anonymizer import load_bytes, load_text, ocr  # noqa: E402
from anonymizer.redact_pdf import ALLOWED_DPI, DEFAULT_DPI, redact_pdf  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
NAME = "Zxqwerty Vadremkuz Fuentes"
LINES = [
    ("Paciente: {name}", 700),
    ("RUT: 15.234.567-K", 680),
    ("Diagnostico: Neumonia adquirida en la comunidad.", 660),
    ("La paciente Vadremkuz evoluciona bien.", 640),
]


def make_pdf(name: str = NAME, *, title: str | None = None, annotation: str | None = None,
             rotation: int = 0, crop: tuple[float, float, float, float] | None = None,
             extra: list[tuple[str, int]] | None = None) -> bytes:
    from reportlab.lib.pagesizes import A4

    buf = io.BytesIO()
    c = canvas_mod.Canvas(buf, pagesize=A4)
    if title:
        c.setTitle(title)
    c.setFont("Helvetica", 14)
    for text, y in LINES + (extra or []):
        c.drawString(80, y, text.format(name=name))
    if annotation:
        c.textAnnotation(annotation, Rect=(400, 400, 500, 450))
    c.showPage()
    c.save()
    if not rotation and not crop:
        return buf.getvalue()
    doc = pdfium.PdfDocument(buf.getvalue())
    page = doc[0]
    if rotation:
        page.set_rotation(rotation)
    if crop:
        page.set_cropbox(*crop)
    out = io.BytesIO()
    doc.save(out)
    return out.getvalue()


@pytest.fixture(scope="module")
def sample_pdf(tmp_path_factory) -> bytes:
    """Epicrisis ficticia de scripts/make_samples.py (samples/ no se versiona)."""
    import make_samples

    path = tmp_path_factory.mktemp("muestras") / "epicrisis_ejemplo.pdf"
    make_samples.epicrisis_es(path)
    return path.read_bytes()


def render(data: bytes, scale: float = 1.0):
    return pdfium.PdfDocument(data)[0].render(scale=scale, draw_annots=False).to_pil().convert("L")


def redact(data: bytes, **kwargs):
    doc = load_bytes("x.pdf", data, ocr_mode="off")
    return redact_pdf(data, doc, {"region": "CL"}, **kwargs)


def ink_difference(with_name: bytes, without_name: bytes) -> list[tuple[int, int]]:
    """Píxeles que pinta el nombre: diferencia entre la página con y sin él."""
    a, b = render(with_name), render(without_name)
    pa, pb = a.load(), b.load()
    return [(x, y) for x in range(a.width) for y in range(a.height) if pb[x, y] - pa[x, y] > 80]


# --------------------------------------------------------------------------- cobertura geométrica

@pytest.mark.parametrize("rotation", [0, 90, 180, 270])
@pytest.mark.parametrize("crop", [None, (40, 480, 520, 790)])
def test_name_ink_is_fully_covered(rotation, crop):
    """Con cualquier rotación y cropbox, cada píxel del nombre queda negro en el PDF censurado."""
    original = make_pdf(rotation=rotation, crop=crop)
    blank = make_pdf(name=" " * len(NAME), rotation=rotation, crop=crop)
    ink = ink_difference(original, blank)
    assert len(ink) > 50  # el nombre está en la página
    out, report = redact(original, dpi=DEFAULT_DPI, labels=False)
    red = render(out, scale=1.0)
    px = red.load()
    uncovered = [p for p in ink if px[min(p[0], red.width - 1), min(p[1], red.height - 1)] > 60]
    assert not uncovered, f"{len(uncovered)} píxeles del nombre sin tapar"
    assert report["unlocated"] == []
    assert red.size == render(original).size  # misma página, mismo tamaño


def test_clinical_text_is_not_covered():
    original = make_pdf()
    with_diag = render(original)
    blank = make_pdf(extra=[], name=NAME)
    out, _ = redact(blank, labels=False)
    red = render(out)
    # Franja de "Diagnostico: Neumonia..." (y = 660 en coordenadas PDF -> ~182 px desde arriba).
    band = red.crop((80, 170, 400, 186))
    assert sum(band.tobytes()) / (band.width * band.height) > 150  # mayormente blanco: no se tapó
    assert with_diag.size == red.size


# --------------------------------------------------------------------------- irreversibilidad

def test_output_has_no_text_metadata_or_annotations():
    data = make_pdf(title=f"Epicrisis {NAME}", annotation=f"Llamar a {NAME}")
    out, report = redact(data)
    doc = pdfium.PdfDocument(out)
    assert all(doc[i].get_textpage().get_text_range() == "" for i in range(len(doc)))
    assert b"Vadremkuz" not in out and "Vadremkuz".encode("utf-16-be") not in out
    assert "Vadremkuz" not in json.dumps(doc.get_metadata_dict(), ensure_ascii=False)
    assert report["annotations_removed"] >= 1
    assert "Vadremkuz" not in json.dumps(report)  # el informe nunca lleva valores


def test_sample_epicrisis_end_to_end(sample_pdf):
    data = sample_pdf
    out, report = redact(data)
    src, dst = pdfium.PdfDocument(data), pdfium.PdfDocument(out)
    assert len(dst) == len(src) == report["pages"]
    for i in range(len(src)):
        assert dst[i].get_size() == pytest.approx(src[i].get_size(), abs=1.0)
    assert report["redactions"] >= 10 and report["unlocated"] == [] and report["page_errors"] == []
    for value in (b"ROJAS", b"15.234.567", b"Acacias"):
        assert value not in out


# --------------------------------------------------------------------------- decisiones y opciones

def test_whitelist_is_respected():
    data = make_pdf(name="Rosa Perez Soto", extra=[("Derivada desde Clinica Santa Rosa.", 620)])
    doc = load_bytes("x.pdf", data, ocr_mode="off")
    out, _ = redact_pdf(data, doc, {"whitelist": ["Clinica Santa Rosa"]}, labels=False)
    red = render(out)
    # Línea de la clínica (y = 620 -> ~222 px desde arriba): sin recuadros negros.
    band = red.crop((80, 210, 420, 226))
    assert min(band.tobytes()) > 0 or sum(1 for p in band.tobytes() if p < 30) < 60


def test_labels_are_drawn_inside_boxes():
    data = make_pdf()
    with_labels, _ = redact(data, labels=True, dpi=300)
    without, _ = redact(data, labels=False, dpi=300)
    a, b = render(with_labels), render(without)
    box = (150, 125, 300, 145)  # zona del nombre en la línea "Paciente:"
    whites = sum(1 for p in a.crop(box).tobytes() if p > 150)
    assert whites > sum(1 for p in b.crop(box).tobytes() if p > 150)


def test_unlocated_values_are_reported_by_placeholder_only():
    data = make_pdf()
    doc = load_text(f"Paciente: {NAME}\nAcompañante: Bernarda Quiroga Lillo")  # no está en el PDF
    out, report = redact_pdf(data, doc, {})
    assert report["unlocated"] and all(u.startswith("[") for u in report["unlocated"])
    assert "Quiroga" not in json.dumps(report)


@pytest.mark.parametrize("dpi,expected", [(150, 150), (300, 300), (123, DEFAULT_DPI)])
def test_dpi_controls_image_resolution(dpi, expected):
    out, report = redact(make_pdf(), dpi=dpi)
    assert report["dpi"] == expected and expected in ALLOWED_DPI
    page = pdfium.PdfDocument(out)[0]
    image = next(o for o in page.get_objects() if isinstance(o, pdfium.PdfImage))
    width_px, _ = image.get_px_size()
    assert width_px == pytest.approx(page.get_width() * expected / 72, abs=2)


@pytest.mark.skipif("tesseract" not in ocr.available_engines(), reason="Tesseract no disponible")
def test_scanned_page_is_redacted_with_ocr_boxes():
    from PIL import Image, ImageDraw, ImageFont

    img = Image.new("RGB", (1240, 1754), "white")
    draw = ImageDraw.Draw(img)
    font = ImageFont.load_default(size=34)
    for i, line in enumerate(["EPICRISIS", f"Paciente: {NAME}", "Diagnostico: Neumonia."]):
        draw.text((100, 120 + 70 * i), line, fill="black", font=font)
    buf = io.BytesIO()
    img.save(buf, format="PDF", resolution=150)
    data = buf.getvalue()
    doc = load_bytes("scan.pdf", data, ocr_mode="force", ocr_engine="tesseract")
    out, report = redact_pdf(data, doc, {}, labels=False)
    assert report["ocr_pages"] == 1 and report["redactions"] >= 1 and report["unlocated"] == []
    red = render(out, scale=150 / 72)
    name_band = red.crop((300, 190, 800, 225))  # línea "Paciente: ..." en píxeles a 150 ppp
    assert sum(1 for p in name_band.tobytes() if p < 40) > 0.5 * name_band.width * name_band.height


# --------------------------------------------------------------------------- API

def test_api_exports_pdf_only_for_pdf_documents(tmp_path, monkeypatch, sample_pdf):
    import appdata
    from api import Api

    monkeypatch.setenv(appdata.ENV_DATA_DIR, str(tmp_path / "datos"))
    api = Api()
    sample = sample_pdf
    import base64
    import time

    job = api.start_batch([{"name": "epicrisis.pdf", "data": base64.b64encode(sample).decode()}], {})
    state = api.get_job(job["job_id"])
    while not state["done"]:
        time.sleep(0.05)
        state = api.get_job(job["job_id"])
    pdf_id = state["items"][0]["id"]
    text_id = api.process_text("Paciente: Juan Perez Soto", {})["item"]["id"]
    try:
        res = api.export_to_folder(str(tmp_path), [{"id": pdf_id, "name": "epicrisis.pdf"},
                                                   {"id": text_id, "name": "texto"}], "pdf", {"pdf_dpi": 150})
        assert res["ok"] and res["count"] == 1 and res["skipped"] == 1
        assert res["report"]["pages"] == 2 and res["report"]["unlocated"] == []
        written = Path(res["written"][0])
        assert written.suffix == ".pdf" and b"ROJAS" not in written.read_bytes()
        assert "pdf" in api.get_app_info()["export_formats"]
    finally:
        api.shutdown()


def test_pdf_prefs_are_allowed(tmp_path, monkeypatch):
    import appdata

    monkeypatch.setenv(appdata.ENV_DATA_DIR, str(tmp_path))
    store = appdata.PrefStore()
    store.set("options", {"pdf_dpi": 300, "pdf_labels": False, "pdf_mode": "original"})
    assert store.load()["options"] == {"pdf_dpi": 300, "pdf_labels": False, "pdf_mode": "original"}
    store.set("options", {"pdf_dpi": 123, "pdf_labels": "si"})
    assert store.load()["options"] == {}


@pytest.mark.parametrize("rotation", [90, 180, 270])
def test_text_export_of_rotated_pages_hides_the_name(rotation, monkeypatch):
    """Páginas con /Rotate: antes el texto salía desordenado o al revés y el nombre se filtraba."""
    from anonymizer import anonymize_document, extract

    data = make_pdf(rotation=rotation)
    text = anonymize_document(load_bytes("x.pdf", data, ocr_mode="off"), {})["text"]
    assert "Vadremkuz" not in text and "Paciente:" in text
    # Control negativo: sin leer la capa de texto desde la copia sin rotar, el nombre se filtra.
    monkeypatch.setattr(extract, "unrotated_copy", lambda _: None)
    leaked = anonymize_document(load_bytes("x.pdf", data, ocr_mode="off"), {})["text"]
    assert "Vadremkuz" in leaked or "zukmerdaV" in leaked  # a 180°/270° sale escrito al revés


def test_only_custom_words_in_redacted_pdf():
    """En el PDF censurado también se tapa exactamente la lista del usuario, y nada más."""
    data = make_pdf()
    doc = load_bytes("x.pdf", data, ocr_mode="off")
    out, report = redact_pdf(data, doc, {"custom_terms": ["vadremkuz"], "only_custom": True}, labels=False)
    assert report["redactions"] == 2 and report["unlocated"] == []  # línea del paciente y evolución
    out_all, report_all = redact_pdf(data, doc, {"region": "CL"}, labels=False)
    assert report_all["redactions"] > report["redactions"]  # en modo normal también RUT, nombre completo...


# --------------------------------------------------------------------------- fallos: censura segura

def _light_fraction(data: bytes, index: int = 0, top_share: float = 1.0) -> float:
    """Fracción de píxeles claros (de la parte superior de la página, si `top_share` < 1)."""
    img = pdfium.PdfDocument(data)[index].render(scale=1.0).to_pil().convert("L")
    img = img.crop((0, 0, img.width, int(img.height * top_share)))
    hist = img.histogram()
    return sum(hist[101:]) / (img.width * img.height)


def _failing_ocr(*_args, **_kwargs):
    raise RuntimeError("ocr_failed (simulado)")


def _empty_ocr(*_args, **_kwargs):
    """Revisión de Codex: el OCR responde bien pero sin ninguna palabra."""
    return []


def _as_ocr(doc):
    for page in doc.pages:
        page.ocr = True
    doc.ocr_engine = "tesseract"
    return doc


@pytest.mark.parametrize("broken_ocr", [_failing_ocr, _empty_ocr])
def test_page_whose_ocr_fails_is_hidden_entirely(monkeypatch, broken_ocr):
    """Si no se pueden ubicar las palabras (el OCR falla o vuelve vacío), la página sale tapada entera."""
    data = make_pdf()
    out, report = redact(data)
    assert report["redactions"] >= 1 and report["pages_hidden"] == 0
    assert _light_fraction(out) > 0.5
    monkeypatch.setattr(ocr, "ocr_word_lines", broken_ocr)
    doc = _as_ocr(load_bytes("x.pdf", data, ocr_mode="off"))
    out, report = redact_pdf(data, doc, {"region": "CL"})
    assert _light_fraction(out) < 0.001, "la página con OCR fallido no debe mostrar su contenido"
    assert report["page_errors"] == [1] and report["pages_hidden"] == 1 and report["pages"] == 1


@pytest.mark.parametrize("broken_ocr", [_failing_ocr, _empty_ocr])
def test_combined_export_hides_only_the_failing_page(monkeypatch, broken_ocr):
    from anonymizer.redact_pdf import redact_pdfs_combined

    monkeypatch.setattr(ocr, "ocr_word_lines", broken_ocr)
    d1, d2 = make_pdf(), make_pdf(name="Qwmzk Ylbertso Prueba")
    doc1 = load_bytes("uno.pdf", d1, ocr_mode="off")
    doc2 = _as_ocr(load_bytes("dos.pdf", d2, ocr_mode="off"))
    out, report = redact_pdfs_combined([(d1, doc1), (d2, doc2)], [doc1, doc2], {"region": "CL"})
    assert _light_fraction(out, 0) > 0.5 and _light_fraction(out, 1) < 0.001
    assert report["page_errors"] == [2] and report["pages_hidden"] == 1


def _text_words(page, _engine):
    """OCR falso: las palabras de la capa de texto, agrupadas por línea (como ocr_word_lines)."""
    lines: dict[int, list] = {}
    for w in page.extract_words():
        lines.setdefault(round(w["top"]), []).append((w["text"], w["x0"], w["top"], w["x1"], w["bottom"]))
    return [lines[k] for k in sorted(lines)]


def _partial_ocr(page, engine):
    """Revisión de Codex: el OCR sólo devuelve la línea del diagnóstico (sin datos del paciente)."""
    return _text_words(page, engine)[2:3]


def test_page_whose_ocr_loses_the_patient_is_hidden(monkeypatch):
    data = make_pdf()
    doc = _as_ocr(load_bytes("x.pdf", data, ocr_mode="off"))
    monkeypatch.setattr(ocr, "ocr_word_lines", _text_words)
    out, report = redact_pdf(data, doc, {"region": "CL"})
    assert report["redactions"] >= 2 and report["pages_hidden"] == 0, report
    assert _light_fraction(out) > 0.5
    monkeypatch.setattr(ocr, "ocr_word_lines", _partial_ocr)
    out, report = redact_pdf(data, doc, {"region": "CL"})
    assert _light_fraction(out) < 0.001, "la página con datos sin ubicar no debe mostrarse"
    assert report["page_errors"] == [1] and report["pages_hidden"] == 1


def test_same_name_on_two_pages_partial_ocr_hides_only_that_page(monkeypatch):
    """El nombre ubicado en la página 1 no cubre la página 2: se revisa página por página."""
    from anonymizer.redact_pdf import redact_pdfs_combined

    calls = []

    def first_full_then_partial(page, engine):
        calls.append(1)
        return _text_words(page, engine) if len(calls) == 1 else _partial_ocr(page, engine)

    monkeypatch.setattr(ocr, "ocr_word_lines", first_full_then_partial)
    d1, d2 = make_pdf(), make_pdf()
    doc1 = _as_ocr(load_bytes("uno.pdf", d1, ocr_mode="off"))
    doc2 = _as_ocr(load_bytes("dos.pdf", d2, ocr_mode="off"))
    out, report = redact_pdfs_combined([(d1, doc1), (d2, doc2)], [doc1, doc2], {"region": "CL"})
    assert _light_fraction(out, 0) > 0.5 and _light_fraction(out, 1) < 0.001
    assert report["page_errors"] == [2] and report["pages_hidden"] == 1


def _drop_last_line(page, engine):
    """Revisión de Codex: el OCR pierde sólo la última línea (la segunda aparición del paciente)."""
    return _text_words(page, engine)[:-1]


REPEATED = [("Paciente: " + NAME, 550)]


def test_losing_the_second_occurrence_of_the_patient_hides_the_page(monkeypatch):
    data = make_pdf(extra=REPEATED)
    doc = _as_ocr(load_bytes("x.pdf", data, ocr_mode="off"))
    monkeypatch.setattr(ocr, "ocr_word_lines", _text_words)
    _, control = redact_pdf(data, doc, {"region": "CL"})
    assert control["pages_hidden"] == 0, control
    monkeypatch.setattr(ocr, "ocr_word_lines", _drop_last_line)
    out, report = redact_pdf(data, doc, {"region": "CL"})
    assert report["redactions"] < control["redactions"], "el OCR falso debe perder una aparición"
    assert _light_fraction(out) < 0.001, "una aparición sin tapar no debe quedar visible"
    assert report["page_errors"] == [1] and report["pages_hidden"] == 1


def test_combined_export_losing_a_repeated_occurrence_hides_that_page(monkeypatch):
    from anonymizer.redact_pdf import redact_pdfs_combined

    monkeypatch.setattr(ocr, "ocr_word_lines", _drop_last_line)
    d1, d2 = make_pdf(), make_pdf(extra=REPEATED)
    doc1 = load_bytes("uno.pdf", d1, ocr_mode="off")
    doc2 = _as_ocr(load_bytes("dos.pdf", d2, ocr_mode="off"))
    out, report = redact_pdfs_combined([(d1, doc1), (d2, doc2)], [doc1, doc2], {"region": "CL"})
    assert _light_fraction(out, 0) > 0.5 and _light_fraction(out, 1) < 0.001
    assert report["page_errors"] == [2] and report["pages_hidden"] == 1


def _repeat_first_instead_of_last(page, engine):
    """Revisión de Codex: el OCR pierde la última línea y repite la primera en el mismo lugar."""
    lines = _text_words(page, engine)
    return lines[:-1] + [lines[0]]


def test_two_detections_in_the_same_place_do_not_cover_two_occurrences(monkeypatch):
    from anonymizer.redact_pdf import redact_pdfs_combined

    monkeypatch.setattr(ocr, "ocr_word_lines", _repeat_first_instead_of_last)
    data = make_pdf(extra=REPEATED)
    doc = _as_ocr(load_bytes("x.pdf", data, ocr_mode="off"))
    out, report = redact_pdf(data, doc, {"region": "CL"})
    assert _light_fraction(out) < 0.001, "la segunda aparición quedaría visible"
    assert report["page_errors"] == [1] and report["pages_hidden"] == 1
    d1 = make_pdf()
    doc1 = load_bytes("uno.pdf", d1, ocr_mode="off")
    out, report = redact_pdfs_combined([(d1, doc1), (data, doc)], [doc1, doc], {"region": "CL"})
    assert _light_fraction(out, 0) > 0.5 and _light_fraction(out, 1) < 0.001
    assert report["page_errors"] == [2]


def _repeat_first_shifted(page, engine):
    """Revisión de Codex: la copia de la primera línea, corrida 0,25 pt, en vez de la última."""
    lines = _text_words(page, engine)
    shifted = [(t, x0 + 0.25, top, x1 + 0.25, bottom) for t, x0, top, x1, bottom in lines[0]]
    return lines[:-1] + [shifted]


def test_a_slightly_shifted_duplicate_does_not_cover_a_lost_occurrence(monkeypatch):
    from anonymizer.redact_pdf import redact_pdfs_combined

    monkeypatch.setattr(ocr, "ocr_word_lines", _repeat_first_shifted)
    data = make_pdf(extra=REPEATED)
    doc = _as_ocr(load_bytes("x.pdf", data, ocr_mode="off"))
    out, report = redact_pdf(data, doc, {"region": "CL"})
    assert _light_fraction(out) < 0.001 and report["page_errors"] == [1]
    d1 = make_pdf()
    doc1 = load_bytes("uno.pdf", d1, ocr_mode="off")
    out, report = redact_pdfs_combined([(d1, doc1), (data, doc)], [doc1, doc], {"region": "CL"})
    assert _light_fraction(out, 0) > 0.5 and _light_fraction(out, 1) < 0.001
    assert report["page_errors"] == [2]


def test_two_real_occurrences_on_close_lines_are_two_zones(monkeypatch):
    """Control: dos líneas reales cercanas (sin solaparse) son dos apariciones bien tapadas."""
    monkeypatch.setattr(ocr, "ocr_word_lines", _text_words)
    data = make_pdf(extra=[("Paciente: " + NAME, 550), ("Paciente: " + NAME, 535)])
    doc = _as_ocr(load_bytes("x.pdf", data, ocr_mode="off"))
    out, report = redact_pdf(data, doc, {"region": "CL"})
    assert report["pages_hidden"] == 0 and not report["page_errors"], report
    assert _light_fraction(out) > 0.5


def _faint_scan():
    """Revisión de Codex: escaneo de muy bajo contraste (texto gris 225 sobre blanco)."""
    from PIL import Image, ImageDraw, ImageFont

    img = Image.new("RGB", (1240, 1754), "white")
    ImageDraw.Draw(img).text((100, 200), "Paciente: " + NAME, fill=(225, 225, 225),
                             font=ImageFont.load_default(size=45))
    return img


def _mixed_pdf(faint: bool = False) -> bytes:
    """Revisión de Codex: página 1 con capa de texto (sin datos del paciente), página 2 escaneada
    (imagen sin texto) con el paciente, página 3 en blanco de verdad."""
    from PIL import Image

    buf = io.BytesIO()
    c = canvas_mod.Canvas(buf)
    c.setFont("Helvetica", 14)
    c.drawString(80, 700, "Diagnostico: Neumonia adquirida en la comunidad.")
    c.drawString(80, 680, "Evolucion favorable con tratamiento antibiotico.")
    c.showPage()
    c.save()
    scan = _faint_scan() if faint else pdfium.PdfDocument(make_pdf())[0].render(scale=2).to_pil().convert("RGB")
    scan_pdf = io.BytesIO()
    scan.save(scan_pdf, "PDF", resolution=144)
    blank_pdf = io.BytesIO()
    Image.new("RGB", scan.size, "white").save(blank_pdf, "PDF", resolution=144)
    out = pdfium.PdfDocument.new()
    for part in (buf.getvalue(), scan_pdf.getvalue(), blank_pdf.getvalue()):
        out.import_pages(pdfium.PdfDocument(part))
    data = io.BytesIO()
    out.save(data)
    return data.getvalue()


def _first_read(monkeypatch, scan_result):
    """La primera lectura usa un OCR falso: `scan_result` para la página escaneada."""
    monkeypatch.setattr(ocr, "pick_engine", lambda *_a, **_k: "tesseract")

    def ocr_page(pdf_page, _engine=None):
        if pdf_page.page_number == 2:
            if isinstance(scan_result, Exception):
                raise scan_result
            return scan_result
        return []

    monkeypatch.setattr(ocr, "ocr_page", ocr_page)


def _uniform(data: bytes, index: int) -> int | None:
    """El valor de gris si la página es de un solo color; si no, None."""
    low, high = pdfium.PdfDocument(data)[index].render(scale=1.0).to_pil().convert("L").getextrema()
    return low if low == high else None


@pytest.mark.parametrize("faint", [False, True])
@pytest.mark.parametrize("scan_result", [[], RuntimeError("motor caído (simulado)")])
def test_a_scanned_page_whose_first_ocr_saw_nothing_is_hidden(monkeypatch, scan_result, faint):
    from anonymizer.redact_pdf import redact_pdfs_combined

    data = _mixed_pdf(faint)
    _first_read(monkeypatch, scan_result)
    doc = load_bytes("mixto.pdf", data, ocr_mode="auto")
    assert doc.pages[1].empty and not doc.pages[1].ocr, "la lectura no vio nada en el escaneo"
    out, report = redact_pdf(data, doc, {"region": "CL"})
    assert _light_fraction(out, 0) > 0.5, "la página con capa de texto se ve"
    assert _light_fraction(out, 1) < 0.001, "el escaneo sin texto verificable no debe mostrarse"
    assert _uniform(out, 1) == 0, "el escaneo sale negro uniforme (sin restos legibles)"
    assert _uniform(out, 2) == 255, "la página realmente blanca sale blanca uniforme"
    assert report["page_errors"] == [2] and report["pages_hidden"] == 1
    d1 = make_pdf()
    doc1 = load_bytes("uno.pdf", d1, ocr_mode="off")
    out, report = redact_pdfs_combined([(d1, doc1), (data, doc)], [doc1, doc], {"region": "CL"})
    assert _light_fraction(out, 0) > 0.5 and _uniform(out, 2) == 0 and _uniform(out, 3) == 255
    assert report["page_errors"] == [3]


LONG_FOOTER = "Informe clinico confidencial - Pagina 2"


def _hybrid_pdf(footer: bool | str, strip: bool = False) -> bytes:
    """Revisión de Codex: página 1 con capa de texto; página 2 con un escaneo de página completa
    (el paciente en negro) y, opcionalmente, un pie de página con texto nativo."""
    from reportlab.lib.utils import ImageReader

    scan = pdfium.PdfDocument(make_pdf())[0].render(scale=2).to_pil().convert("RGB")
    buf = io.BytesIO()
    c = canvas_mod.Canvas(buf, pagesize=(595, 842))
    c.setFont("Helvetica", 14)
    c.drawString(80, 700, "Diagnostico: Neumonia adquirida en la comunidad.")
    c.drawString(80, 680, "Evolucion favorable con tratamiento antibiotico.")
    c.showPage()
    if strip:  # franja escaneada arriba (21 % de la página) con el paciente
        band = scan.crop((0, 0, scan.width, scan.height * 180 // 842))
        c.drawImage(ImageReader(band), 0, 842 - 180, width=595, height=180)
    else:
        c.drawImage(ImageReader(scan), 0, 0, width=595, height=842)
    if footer:
        c.setFont("Helvetica", 10)
        c.drawString(45, 32, footer if isinstance(footer, str) else "Pagina 2")
    c.showPage()
    c.save()
    return buf.getvalue()


@pytest.mark.parametrize("footer", [True, False])
@pytest.mark.parametrize("scan_result", [[], RuntimeError("motor caído (simulado)")])
def test_a_scan_with_a_native_footer_whose_first_ocr_failed_is_hidden(monkeypatch, scan_result, footer):
    from anonymizer.redact_pdf import redact_pdfs_combined

    data = _hybrid_pdf(footer)
    _first_read(monkeypatch, scan_result)
    doc = load_bytes("hibrido.pdf", data, ocr_mode="auto")
    assert doc.pages[1].ocr_failed and not doc.pages[1].ocr
    assert doc.pages[1].empty is not footer, "con pie, la página conserva su texto nativo"
    out, report = redact_pdf(data, doc, {"region": "CL"})
    assert _light_fraction(out, 0) > 0.5
    assert _uniform(out, 1) == 0, "el escaneo no verificado no debe mostrarse"
    assert report["page_errors"] == [2] and report["pages_hidden"] == 1
    d1 = make_pdf()
    doc1 = load_bytes("uno.pdf", d1, ocr_mode="off")
    out, report = redact_pdfs_combined([(d1, doc1), (data, doc)], [doc1, doc], {"region": "CL"})
    assert _light_fraction(out, 0) > 0.5 and _light_fraction(out, 1) > 0.5 and _uniform(out, 2) == 0
    assert report["page_errors"] == [3]


def test_a_scan_whose_ocr_only_reads_the_native_footer_is_hidden(monkeypatch):
    """Revisión de Codex: el OCR sólo lee el pie «Pagina 2»; la imagen con el paciente quedó sin
    leer y no debe exportarse aunque el pie se ubique bien."""
    from anonymizer.redact_pdf import redact_pdfs_combined

    data = _hybrid_pdf(footer=True)
    _first_read(monkeypatch, ["Pagina 2"])

    def footer_only(page, engine):
        return [line for line in _text_words(page, engine) if line[0][2] > 700]

    monkeypatch.setattr(ocr, "ocr_word_lines", footer_only)
    doc = load_bytes("hibrido.pdf", data, ocr_mode="auto")
    assert doc.pages[1].ocr_failed and not doc.pages[1].ocr
    out, report = redact_pdf(data, doc, {"region": "CL"})
    assert _light_fraction(out, 0) > 0.5 and _uniform(out, 1) == 0
    assert report["page_errors"] == [2]
    d1 = make_pdf()
    doc1 = load_bytes("uno.pdf", d1, ocr_mode="off")
    out, report = redact_pdfs_combined([(d1, doc1), (data, doc)], [doc1, doc], {"region": "CL"})
    assert _uniform(out, 2) == 0 and report["page_errors"] == [3]


def test_ocr_that_adds_text_to_a_footer_page_is_used_normally(monkeypatch):
    """Control: si el OCR lee la imagen además del pie, la página se usa como OCR normal."""
    data = _hybrid_pdf(footer=True)
    _first_read(monkeypatch, ["Paciente: " + NAME, "Pagina 2"])
    doc = load_bytes("hibrido.pdf", data, ocr_mode="auto")
    assert doc.pages[1].ocr and not doc.pages[1].ocr_failed


def test_a_scan_with_a_long_native_footer_is_covered_without_ocr(monkeypatch):
    """Revisión de Codex: con un pie de 25 caracteres o más, el modo automático no hace OCR y el
    escaneo no se verifica. Al exportar se tapa la imagen (la página de texto sigue visible)."""
    from anonymizer.redact_pdf import redact_pdfs_combined

    data = _hybrid_pdf(LONG_FOOTER)

    def no_ocr(*_a, **_k):
        raise AssertionError("no debía hacer OCR")

    monkeypatch.setattr(ocr, "pick_engine", lambda *_a, **_k: "tesseract")
    monkeypatch.setattr(ocr, "ocr_page", no_ocr)
    doc = load_bytes("hibrido.pdf", data, ocr_mode="auto")
    assert not doc.pages[1].ocr and not doc.pages[1].ocr_failed and not doc.pages[1].empty
    out, report = redact_pdf(data, doc, {"region": "CL"})
    assert _light_fraction(out, 0) > 0.5, "la página de texto se ve"
    assert _light_fraction(out, 1) < 0.001, "el escaneo no verificado no debe mostrarse"
    assert report["images_covered"] == 1 and report["page_errors"] == []
    d1 = make_pdf()
    doc1 = load_bytes("uno.pdf", d1, ocr_mode="off")
    out, report = redact_pdfs_combined([(d1, doc1), (data, doc)], [doc1, doc], {"region": "CL"})
    assert _light_fraction(out, 0) > 0.5 and _light_fraction(out, 2) < 0.001


def test_forced_ocr_that_only_reads_a_long_footer_hides_the_scan(monkeypatch):
    data = _hybrid_pdf(LONG_FOOTER)
    _first_read(monkeypatch, [LONG_FOOTER])
    doc = load_bytes("hibrido.pdf", data, ocr_mode="force")
    assert doc.pages[1].ocr_failed and not doc.pages[1].ocr
    out, report = redact_pdf(data, doc, {"region": "CL"})
    assert _light_fraction(out, 1) < 0.001 and 2 in report["page_errors"]


def test_forced_ocr_matching_a_short_text_page_without_image_keeps_it(monkeypatch):
    """Revisión de Codex (regresión): una página sólo de texto breve, sin imagen, cuyo OCR
    coincide con el texto nativo no se tapa."""
    buf = io.BytesIO()
    c = canvas_mod.Canvas(buf)
    c.setFont("Helvetica", 14)
    c.drawString(80, 700, "Informe clinico normal")
    c.showPage()
    c.save()
    data = buf.getvalue()
    monkeypatch.setattr(ocr, "pick_engine", lambda *_a, **_k: "tesseract")
    monkeypatch.setattr(ocr, "ocr_page", lambda *_a, **_k: ["Informe clinico normal"])
    doc = load_bytes("breve.pdf", data, ocr_mode="force")
    assert not doc.pages[0].ocr_failed
    monkeypatch.setattr(ocr, "ocr_word_lines", _text_words)
    out, report = redact_pdf(data, doc, {"region": "CL"})
    assert report["page_errors"] == [] and _light_fraction(out) > 0.5


def test_forced_ocr_that_only_reads_the_footer_hides_a_small_scanned_strip(monkeypatch):
    """Revisión de Codex: una franja escaneada (21 % de la página) con el paciente y un pie largo
    que el OCR sí lee. La franja no se verificó: la página se tapa (individual y agrupada)."""
    from anonymizer.redact_pdf import redact_pdfs_combined

    data = _hybrid_pdf(LONG_FOOTER, strip=True)
    _first_read(monkeypatch, [LONG_FOOTER])

    def footer_only(page, engine):
        return [line for line in _text_words(page, engine) if line[0][2] > 700]

    monkeypatch.setattr(ocr, "ocr_word_lines", footer_only)
    doc = load_bytes("franja.pdf", data, ocr_mode="force")
    assert doc.pages[1].ocr_failed and not doc.pages[1].ocr
    out, report = redact_pdf(data, doc, {"region": "CL"})
    assert _uniform(out, 1) == 0 and 2 in report["page_errors"]
    d1 = make_pdf()
    doc1 = load_bytes("uno.pdf", d1, ocr_mode="off")
    out, report = redact_pdfs_combined([(d1, doc1), (data, doc)], [doc1, doc], {"region": "CL"})
    assert _uniform(out, 2) == 0 and 3 in report["page_errors"]


@pytest.mark.parametrize("strip", [True, False])
def test_a_misread_footer_is_not_evidence_that_the_scan_was_read(monkeypatch, strip):
    """Revisión de Codex: el OCR sólo lee el pie y con una letra mal («Paglna»). La palabra nueva
    hace aceptar el OCR, pero ninguna caja leída cae en la imagen fuera del texto nativo: la imagen
    se tapa (individual y agrupada)."""
    from anonymizer.redact_pdf import redact_pdfs_combined

    misread = LONG_FOOTER.replace("Pagina", "Paglna")
    data = _hybrid_pdf(LONG_FOOTER, strip=strip)
    _first_read(monkeypatch, [misread])

    def footer_only(page, engine):
        return [line for line in _text_words(page, engine) if line[0][2] > 700]

    monkeypatch.setattr(ocr, "ocr_word_lines", footer_only)
    doc = load_bytes("franja.pdf", data, ocr_mode="force")
    assert doc.pages[1].ocr, "la palabra mal leída hace aceptar el OCR"
    out, report = redact_pdf(data, doc, {"region": "CL"})
    top = _light_fraction(out, 1, top_share=0.2)
    assert top < 0.001, "la imagen no leída no debe mostrarse"
    assert report["images_covered"] == 1
    d1 = make_pdf()
    doc1 = load_bytes("uno.pdf", d1, ocr_mode="off")
    out, report = redact_pdfs_combined([(d1, doc1), (data, doc)], [doc1, doc], {"region": "CL"})
    assert _light_fraction(out, 2, top_share=0.2) < 0.001 and _light_fraction(out, 0) > 0.5


def test_an_ocr_word_inside_the_scan_keeps_it_visible(monkeypatch):
    """Control: si el OCR ubica palabras dentro de la imagen, la imagen no se tapa entera."""
    data = _hybrid_pdf(LONG_FOOTER, strip=True)
    _first_read(monkeypatch, ["Hallazgo", LONG_FOOTER])

    def with_scan_line(page, engine):
        return [[("Hallazgo", 80, 135, 150, 150)], *_text_words(page, engine)]

    monkeypatch.setattr(ocr, "ocr_word_lines", with_scan_line)
    doc = load_bytes("franja.pdf", data, ocr_mode="force")
    out, report = redact_pdf(data, doc, {"region": "CL"})
    assert "images_covered" not in report and 2 not in report["page_errors"]


def _light_in_ink_box(original: bytes, index_in: int, out: bytes, index_out: int,
                      band: tuple[int, int]) -> int:
    """Píxeles claros de la salida dentro del rectángulo que ocupa la tinta del original en la franja
    `band` (top, bottom en puntos). 0 = el rectángulo quedó tapado entero, fondo incluido."""
    src = pdfium.PdfDocument(original)[index_in].render(scale=1.0).to_pil().convert("L")
    dst = pdfium.PdfDocument(out)[index_out].render(scale=1.0).to_pil().convert("L")
    ink = [(x, y) for y in range(*band) for x in range(src.width) if src.getpixel((x, y)) < 128]
    assert ink, "la franja del original debe tener tinta"
    x0, x1 = min(x for x, _ in ink), max(x for x, _ in ink)
    y0, y1 = min(y for _, y in ink), max(y for _, y in ink)
    return sum(dst.getpixel((x, y)) > 128 for y in range(y0, y1 + 1) for x in range(x0, x1 + 1))


def _tesseract_text(data: bytes, index: int) -> str | None:
    """Relee una página con Tesseract real (None si no está instalado)."""
    import pdfplumber

    if "tesseract" not in _REAL_OCR["available_engines"]():
        return None
    with pdfplumber.open(io.BytesIO(data)) as pdf:
        return "\n".join(_REAL_OCR["ocr_page"](pdf.pages[index], "tesseract"))


_REAL_OCR = {"available_engines": ocr.available_engines, "ocr_page": ocr.ocr_page}


@pytest.mark.parametrize("strip", [False, True])
def test_lines_the_ocr_did_not_read_inside_a_scan_are_covered(monkeypatch, strip):
    """Revisión de Codex: el OCR sólo lee el diagnóstico y el pie; las líneas del paciente y del
    RUT, dentro de la imagen, quedaron sin leer y se tapan con una superficie uniforme (fondo
    incluido), individual y agrupada. El original sin tocar no pasa la misma comprobación."""
    from anonymizer.redact_pdf import redact_pdfs_combined

    data = _hybrid_pdf(LONG_FOOTER, strip=strip)
    misread = LONG_FOOTER.replace("Pagina", "Paglna")
    _first_read(monkeypatch, ["Diagnostico: Neumonia adquirida en la comunidad.", misread])
    import pdfplumber

    with pdfplumber.open(io.BytesIO(make_pdf())) as note:
        scan_lines = _text_words(note.pages[0], None)

    def diagnosis_and_footer(page, engine):
        return [scan_lines[2], *[line for line in _text_words(page, engine) if line[0][2] > 700]]

    monkeypatch.setattr(ocr, "ocr_word_lines", diagnosis_and_footer)
    doc = load_bytes("hibrido.pdf", data, ocr_mode="force")
    assert doc.pages[1].ocr
    out, report = redact_pdf(data, doc, {"region": "CL"})
    unread, diagnosis = [(128, 148), (150, 166)], (168, 186)  # «Paciente:», «RUT:» y diagnóstico
    for band in unread:
        assert _light_in_ink_box(data, 1, data, 1, band) > 0, "control: el original se lee"
        assert _light_in_ink_box(data, 1, out, 1, band) == 0, "las líneas sin leer deben quedar tapadas"
    assert _light_in_ink_box(data, 1, out, 1, diagnosis) > 0, "la línea leída sigue visible"
    d1 = make_pdf()
    doc1 = load_bytes("uno.pdf", d1, ocr_mode="off")
    combined, _ = redact_pdfs_combined([(d1, doc1), (data, doc)], [doc1, doc], {"region": "CL"})
    assert all(_light_in_ink_box(data, 1, combined, 2, band) == 0 for band in unread)
    for pdf, index in ((out, 1), (combined, 2)):
        text = _tesseract_text(pdf, index)
        if text is not None:
            assert "Vadremkuz" not in text and "15.234" not in text, text


GAP_LINE = ["Ingreso", "     ", "RUT: 15.234.567-K", "     ", "Estable"]


def _gap_scan(rut_color: tuple[int, int, int] = (0, 0, 0), noise: int = 0
              ) -> tuple[bytes, dict[str, tuple[float, float, float, float]]]:
    """Revisión de Codex: escaneo blanco 1240×1754 a 150 ppp con «Ingreso  RUT: …  Estable» en
    negro. Devuelve el PDF y la caja (puntos) de cada tramo de texto."""
    from PIL import Image, ImageDraw, ImageFont
    from reportlab.lib.utils import ImageReader

    img = Image.new("RGB", (1240, 1754), "white")
    if noise:  # fondo gris con ruido, como un escaneo real
        import random

        rng = random.Random(7)
        img.putdata([(v, v, v) for v in (240 + rng.randint(-noise, noise) for _ in range(1240 * 1754))])
    draw = ImageDraw.Draw(img)
    font = ImageFont.load_default(size=50)
    boxes, x = {}, 65.0
    for part in GAP_LINE:
        if part.strip():
            left, top, right, bottom = draw.textbbox((x, 160), part, font=font)
            boxes[part] = tuple(v * 72 / 150 for v in (left, top, right, bottom))
            draw.text((x, 160), part, fill=rut_color if "RUT" in part else (0, 0, 0), font=font)
        x += draw.textlength(part + " ", font=font)
    buf = io.BytesIO()
    c = canvas_mod.Canvas(buf, pagesize=(595.2, 841.92))
    c.drawImage(ImageReader(img), 0, 0, width=595.2, height=841.92)
    c.showPage()
    c.save()
    return buf.getvalue(), boxes


def _light_in(data: bytes, index: int, box: tuple[float, float, float, float]) -> int:
    """Píxeles claros dentro de `box` (puntos) en la página `index`."""
    img = pdfium.PdfDocument(data)[index].render(scale=1.0).to_pil().convert("L")
    x0, y0, x1, y1 = (int(v) for v in box)
    return sum(img.getpixel((x, y)) > 128 for y in range(y0, y1 + 1) for x in range(x0, x1 + 1))


def test_an_unread_value_between_two_read_words_is_covered(monkeypatch):
    """Revisión de Codex: el OCR lee «Ingreso» y «Estable» pero no el RUT que hay entre ambos. Sólo
    las palabras leídas quedan visibles; el RUT se tapa entero (individual y agrupada)."""
    from anonymizer.redact_pdf import redact_pdfs_combined

    data, boxes = _gap_scan()
    monkeypatch.setattr(ocr, "pick_engine", lambda *_a, **_k: "tesseract")
    monkeypatch.setattr(ocr, "ocr_page", lambda *_a, **_k: ["Ingreso Estable"])
    read = [[("Ingreso", *boxes["Ingreso"]), ("Estable", *boxes["Estable"])]]
    monkeypatch.setattr(ocr, "ocr_word_lines", lambda *_a, **_k: read)
    doc = load_bytes("hueco.pdf", data, ocr_mode="force")
    assert doc.pages[0].ocr
    out, report = redact_pdf(data, doc, {"region": "CL"})
    rut = boxes["RUT: 15.234.567-K"]
    assert _light_in(data, 0, rut) > 0, "control: en el original se ve el RUT"
    assert _light_in(out, 0, rut) == 0, "el RUT sin leer debe quedar tapado entero"
    assert _light_in(out, 0, boxes["Ingreso"]) > 0 and _light_in(out, 0, boxes["Estable"]) > 0
    d1 = make_pdf()
    doc1 = load_bytes("uno.pdf", d1, ocr_mode="off")
    combined, _ = redact_pdfs_combined([(d1, doc1), (data, doc)], [doc1, doc], {"region": "CL"})
    assert _light_in(combined, 1, rut) == 0
    assert "15.234" in (_tesseract_text(data, 0) or "15.234"), "control: Tesseract lee el original"
    for pdf, index in ((out, 0), (combined, 1)):
        text = _tesseract_text(pdf, index)
        if text is not None:
            assert "15.234" not in text and "567" not in text, text


def _tesseract_line(data: bytes, index: int, box: tuple[float, float, float, float]) -> str | None:
    """Como en la revisión de Codex: recorta `box` (puntos) a 150 ppp, sube el contraste y lee con
    Tesseract --psm 7. None si Tesseract no está instalado."""
    import shutil
    import subprocess

    from PIL import ImageOps

    cmd = shutil.which("tesseract")
    if cmd is None:
        return None
    img = pdfium.PdfDocument(data)[index].render(scale=150 / 72).to_pil().convert("L")
    crop = ImageOps.autocontrast(img.crop(tuple(int(v * 150 / 72) for v in box)))
    buf = io.BytesIO()
    crop.save(buf, format="PNG")
    proc = subprocess.run([cmd, "stdin", "stdout", "--psm", "7"], input=buf.getvalue(), capture_output=True,
                          timeout=60, check=False)
    return proc.stdout.decode("utf-8", "replace")


def _spread(data: bytes, index: int, box: tuple[float, float, float, float]) -> int:
    """Diferencia entre el píxel más claro y el más oscuro dentro de `box` (0 = uniforme)."""
    img = pdfium.PdfDocument(data)[index].render(scale=1.0).to_pil().convert("L")
    low, high = img.crop(tuple(int(v) for v in box)).getextrema()
    return high - low


def test_a_faint_unread_value_is_covered_even_after_raising_contrast(monkeypatch):
    """Revisión de Codex: el RUT en gris claro (230) entre dos palabras leídas. Debe quedar tapado
    con una superficie uniforme: ni subiendo el contraste se recupera (individual y agrupada)."""
    from anonymizer.redact_pdf import redact_pdfs_combined

    data, boxes = _gap_scan(rut_color=(230, 230, 230))
    monkeypatch.setattr(ocr, "pick_engine", lambda *_a, **_k: "tesseract")
    monkeypatch.setattr(ocr, "ocr_page", lambda *_a, **_k: ["Ingreso Estable"])
    read = [[("Ingreso", *boxes["Ingreso"]), ("Estable", *boxes["Estable"])]]
    monkeypatch.setattr(ocr, "ocr_word_lines", lambda *_a, **_k: read)
    doc = load_bytes("tenue.pdf", data, ocr_mode="force")
    out, _ = redact_pdf(data, doc, {"region": "CL"})
    rut = boxes["RUT: 15.234.567-K"]
    pad = (rut[0] - 3, rut[1] - 3, rut[2] + 3, rut[3] + 3)
    assert _spread(data, 0, rut) > 10, "control: el RUT tenue se distingue en el original"
    assert _spread(out, 0, rut) <= 2, "el RUT tenue debe quedar bajo una superficie uniforme"
    d1 = make_pdf()
    doc1 = load_bytes("uno.pdf", d1, ocr_mode="off")
    combined, _ = redact_pdfs_combined([(d1, doc1), (data, doc)], [doc1, doc], {"region": "CL"})
    assert _spread(combined, 1, rut) <= 2
    original = _tesseract_line(data, 0, pad)
    if original is not None:
        assert "15.234" in original.replace(" ", ""), f"control: con contraste se lee: {original!r}"
        for pdf, index in ((out, 0), (combined, 1)):
            text = _tesseract_line(pdf, index, pad) or ""
            assert "15.234" not in text.replace(" ", "") and "567" not in text, text


def test_the_noisy_background_of_a_read_scan_is_not_covered(monkeypatch):
    """Control: en un escaneo con fondo gris ruidoso cuyas palabras se leyeron todas, el fondo no se
    confunde con tinta y no se tapa."""
    data, boxes = _gap_scan(noise=4)
    monkeypatch.setattr(ocr, "pick_engine", lambda *_a, **_k: "tesseract")
    monkeypatch.setattr(ocr, "ocr_page", lambda *_a, **_k: ["Ingreso RUT: 15.234.567-K Estable"])
    read = [[(t, *b) for t, b in boxes.items()]]
    monkeypatch.setattr(ocr, "ocr_word_lines", lambda *_a, **_k: read)
    doc = load_bytes("ruido.pdf", data, ocr_mode="force")
    out, _ = redact_pdf(data, doc, {"region": "CL"})
    assert _light_fraction(out, 0) > 0.95, "el fondo leído no se ennegrece"
