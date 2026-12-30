"""Batería consolidada de privacidad del PDF reconstruido (modo estricto, predeterminado).

Todos los documentos son sintéticos. Cada caso de fuga que encontró la revisión de Codex se pasa por
el PDF reconstruido y se audita la salida de forma independiente:

- extracción de texto (pdfplumber),
- objetos del PDF (imágenes, anotaciones, adjuntos, metadatos, /Info),
- contraste aumentado, brillo e inversión sobre la página renderizada,
- relectura con Tesseract real, si está instalado.

Cada auditoría tiene su control negativo: el documento original sin censurar debe fallar.
"""

from __future__ import annotations

import io
import shutil
import subprocess
from pathlib import Path

import pypdfium2 as pdfium
import pytest

from anonymizer import load_bytes, ocr
from anonymizer.pipeline import anonymize_combined, anonymize_with_redactor
from anonymizer.rebuild_pdf import PrivacyCheckError, check_text, rebuild_pdf
from test_redact_pdf import (
    LONG_FOOTER,
    NAME,
    _gap_scan,
    _hybrid_pdf,
    make_pdf,
)

RUT = "15.234.567-K"
SECRETS = ["Vadremkuz", "Zxqwerty", "15.234", "234.567"]
CLINICAL = "Neumonia"
TESSERACT = shutil.which("tesseract")


# --------------------------------------------------------------------------- auditoría

def _ocr_variants(data: bytes) -> list[str]:
    """Texto que Tesseract lee en cada página renderizada, normal, con más contraste, más brillo,
    invertida y binarizada (sin Tesseract: lista vacía)."""
    if TESSERACT is None:
        return []
    from PIL import ImageEnhance, ImageOps

    texts = []
    doc = pdfium.PdfDocument(data)
    for page in doc:
        img = page.render(scale=150 / 72).to_pil().convert("L")
        binary = img.point(lambda v: 0 if v < 250 else 255)  # revela tinta muy clara
        for variant in (img, ImageOps.autocontrast(img, cutoff=1), ImageEnhance.Brightness(img).enhance(1.8),
                        ImageOps.invert(img), binary):
            buf = io.BytesIO()
            variant.save(buf, format="PNG")
            proc = subprocess.run([TESSERACT, "stdin", "stdout", "--psm", "3"], input=buf.getvalue(),
                                  capture_output=True, timeout=120, check=False)
            texts.append(proc.stdout.decode("utf-8", "replace"))
    return texts


def audit(data: bytes, secrets: list[str] = SECRETS, *, deep: bool = True) -> list[str]:
    """Fugas encontradas en `data` (vacío = ninguna). `deep` incluye la relectura con OCR."""
    import pdfplumber

    found: list[str] = []
    with pdfplumber.open(io.BytesIO(data)) as pdf:
        text = "\n".join(p.extract_text() or "" for p in pdf.pages)
        found += [f"texto:{s}" for s in secrets if s in text]
        if any(v for v in (pdf.metadata or {}).values() if isinstance(v, str) and v.strip()):
            found.append("metadatos")
        if any(p.annots for p in pdf.pages):
            found.append("anotaciones")
    doc = pdfium.PdfDocument(data)
    if any(isinstance(o, pdfium.PdfImage) for page in doc for o in page.get_objects()):
        found.append("imagenes")
    if doc.count_attachments():
        found.append("adjuntos")
    if b"/Info" in data or b"/Metadata" in data or b"/AcroForm" in data or b"/EmbeddedFile" in data:
        found.append("objetos")
    if deep:
        for read in _ocr_variants(data):
            found += [f"ocr:{s}" for s in secrets if s in read.replace(" ", "")]
    return sorted(set(found))


def rebuilt(*docs, options=None) -> tuple[bytes, dict]:
    if len(docs) == 1:
        result, redactor = anonymize_with_redactor(docs[0], options or {"region": "CL"})
    else:
        result, redactor = anonymize_combined(list(docs), options or {"region": "CL"})
    return rebuild_pdf(list(docs), result, redactor)


def _text(data: bytes) -> str:
    import pdfplumber

    with pdfplumber.open(io.BytesIO(data)) as pdf:
        return "\n".join(p.extract_text() or "" for p in pdf.pages)


def _first_read(monkeypatch, page_number: int, lines: list[str] | Exception) -> None:
    """La lectura con OCR de la página `page_number` devuelve `lines` (o lanza la excepción)."""
    original = ocr.ocr_page

    def fake(pdf_page, engine=None):
        if pdf_page.page_number == page_number:
            if isinstance(lines, Exception):
                raise lines
            return list(lines)
        return original(pdf_page, engine)

    monkeypatch.setattr(ocr, "pick_engine", lambda *_a, **_k: "tesseract")
    monkeypatch.setattr(ocr, "ocr_page", fake)


# --------------------------------------------------------------------------- controles negativos

def test_the_audit_flags_the_uncensored_text_pdf():
    assert "texto:Vadremkuz" in audit(make_pdf(), deep=False)


def test_the_audit_flags_an_uncensored_scan():
    findings = audit(_hybrid_pdf(LONG_FOOTER))
    assert "imagenes" in findings
    if TESSERACT:
        assert any(f.startswith("ocr:") for f in findings), findings


def test_the_audit_flags_a_faint_value_only_visible_with_contrast():
    data, _ = _gap_scan(rut_color=(230, 230, 230))
    findings = audit(data, ["15.234"])
    assert "imagenes" in findings
    if TESSERACT:
        assert "ocr:15.234" in findings, findings


def test_the_final_check_finds_a_value_left_in_the_text():
    doc = load_bytes("x.pdf", make_pdf(), ocr_mode="off")
    result, redactor = anonymize_with_redactor(doc, {"region": "CL"})
    originals = {v: e["placeholder"] for e in result["entities"] for v in e["values"]}
    assert check_text(f"Paciente {NAME}", redactor, originals) == ["[PACIENTE_1]"]
    assert check_text("Paciente [PACIENTE_1]", redactor, originals) == []


def test_a_failing_anonymizer_never_produces_a_rebuilt_pdf(monkeypatch):
    """Si algo dejara pasar un valor (aquí, un redactor que no oculta nada), no hay salida."""
    doc = load_bytes("x.pdf", make_pdf(), ocr_mode="off")
    result, redactor = anonymize_with_redactor(doc, {"region": "CL"})
    monkeypatch.setattr(redactor, "redact", lambda text: text)
    with pytest.raises(PrivacyCheckError) as err:
        rebuild_pdf([doc], result, redactor)
    assert "Vadremkuz" not in str(err.value) and RUT not in str(err.value)


# --------------------------------------------------------------------------- casos

def test_text_pdf_keeps_clinical_content_and_hides_identifiers():
    doc = load_bytes("x.pdf", make_pdf(), ocr_mode="off")
    pdf, report = rebuilt(doc)
    assert audit(pdf) == []
    text = _text(pdf)
    assert CLINICAL in text and "[PACIENTE_1]" in text and "[RUN_CL_1]" in text
    assert report["privacy_check"] == "passed" and report["redactions"] == 3
    assert report["pages_verified"] == 1 and not report["manual_review"]


@pytest.mark.parametrize("rotation", [90, 180, 270])
def test_rotated_and_cropped_pages(rotation):
    doc = load_bytes("x.pdf", make_pdf(rotation=rotation, crop=(40, 40, 555, 802)), ocr_mode="off")
    pdf, _ = rebuilt(doc)
    assert audit(pdf, deep=False) == []
    assert CLINICAL in _text(pdf)


def test_repeated_patient_on_a_page_and_across_pages():
    extra = [(f"Control: {NAME} acude con {NAME}.", 620)]
    doc = load_bytes("x.pdf", make_pdf(extra=extra), ocr_mode="off")
    doc.pages.append(load_bytes("y.pdf", make_pdf(), ocr_mode="off").pages[0])
    doc.pages[1].number = 2
    pdf, report = rebuilt(doc)
    assert audit(pdf, deep=False) == []
    assert report["pages"] == 2 and _text(pdf).count("[PACIENTE_1]") >= 6


@pytest.mark.parametrize("lines", [[], RuntimeError("motor caído (simulado)"), ["Pagina 2"],
                                   ["Diagnostico: Neumonia adquirida en la comunidad.", "Paglna 2"]])
def test_scans_whose_ocr_fails_or_is_partial(monkeypatch, lines):
    """Escaneo con pie nativo: OCR vacío, caído, que sólo lee el pie o que omite al paciente. Nada
    de la imagen llega a la salida; lo no leído simplemente no está."""
    data = _hybrid_pdf(LONG_FOOTER)
    _first_read(monkeypatch, 2, lines)
    doc = load_bytes("hibrido.pdf", data, ocr_mode="force")
    pdf, report = rebuilt(doc)
    assert audit(pdf) == []
    assert report["manual_review"]


def test_small_scanned_strip_and_value_between_read_words(monkeypatch):
    strip = _hybrid_pdf(LONG_FOOTER, strip=True)
    _first_read(monkeypatch, 2, [LONG_FOOTER])
    pdf, _ = rebuilt(load_bytes("franja.pdf", strip, ocr_mode="force"))
    assert audit(pdf) == []
    gap, _boxes = _gap_scan()
    _first_read(monkeypatch, 1, ["Ingreso Estable"])
    pdf, _ = rebuilt(load_bytes("hueco.pdf", gap, ocr_mode="force"))
    assert audit(pdf, ["15.234"]) == []
    assert "Ingreso Estable" in _text(pdf)


def test_faint_and_white_on_dark_values_never_reach_the_output(monkeypatch):
    from PIL import Image, ImageDraw, ImageFont
    from reportlab.lib.utils import ImageReader
    from reportlab.pdfgen import canvas

    img = Image.new("RGB", (1240, 1754), "white")
    draw = ImageDraw.Draw(img)
    draw.rectangle((40, 120, 1200, 260), fill=(20, 20, 60))
    font = ImageFont.load_default(size=50)
    draw.text((65, 160), f"RUT: {RUT}", fill="white", font=font)
    draw.text((65, 400), f"RUT: {RUT}", fill=(235, 235, 235), font=font)
    buf = io.BytesIO()
    c = canvas.Canvas(buf, pagesize=(595.2, 841.92))
    c.drawImage(ImageReader(img), 0, 0, width=595.2, height=841.92)
    c.save()
    data = buf.getvalue()
    assert "imagenes" in audit(data, ["15.234"], deep=False), "control"
    _first_read(monkeypatch, 1, ["Ingreso"])
    pdf, _ = rebuilt(load_bytes("oscuro.pdf", data, ocr_mode="force"))
    assert audit(pdf, ["15.234"]) == []


def test_combined_export_with_text_and_scans(monkeypatch):
    _first_read(monkeypatch, 2, ["Diagnostico: Neumonia adquirida en la comunidad."])
    text_doc = load_bytes("uno.pdf", make_pdf(), ocr_mode="off")
    scan_doc = load_bytes("hibrido.pdf", _hybrid_pdf(LONG_FOOTER), ocr_mode="force")
    pdf, report = rebuilt(text_doc, scan_doc)
    assert audit(pdf) == []
    text = _text(pdf)
    assert "Documento 1" in text and "Documento 2" in text and CLINICAL in text
    assert "uno.pdf" not in text and "hibrido.pdf" not in text, "sin nombres de archivo"
    assert report["pages"] == 3


def test_a_page_without_text_becomes_a_neutral_notice():
    from reportlab.pdfgen import canvas

    buf = io.BytesIO()
    c = canvas.Canvas(buf)
    c.showPage()
    c.save()
    doc = load_bytes("vacio.pdf", buf.getvalue(), ocr_mode="off")
    pdf, report = rebuilt(doc)
    assert report["pages_without_text"] == [1] and report["manual_review"]
    assert "sin texto" in _text(pdf)


def test_long_documents_flow_onto_more_pages_and_tables_stay_aligned():
    from anonymizer.document import Block, Document, Page

    rows = [["Examen", "Resultado", "Unidad"], ["Hemoglobina", "13.1", "g/dL"], ["Leucocitos", "7.200", "/uL"]]
    page = Page(number=1, blocks=[Block("line", text="LABORATORIO"), Block("table", rows=rows)]
                + [Block("line", text=f"Linea clinica {i} sin datos personales.") for i in range(120)])
    pdf, report = rebuilt(Document(name="lab.txt", pages=[page]))
    assert report["pages"] == 1 and report["pages_out"] >= 3
    import re

    import pdfplumber

    text = _text(pdf)
    assert re.search(r"Hemoglobina\s*\|\s*13\.1\s*\|\s*g/dL", text) and "LABORATORIO" in text
    with pdfplumber.open(io.BytesIO(pdf)) as doc:
        bars: dict[float, list[float]] = {}
        for ch in doc.pages[0].chars:
            if ch["text"] == "|":
                bars.setdefault(round(ch["top"]), []).append(round(ch["x0"], 1))
    assert len(bars) == 3 and len({tuple(v) for v in bars.values()}) == 1, "columnas alineadas"


# --------------------------------------------------------------------------- TXT, MD, JSON, DOCX

def _api_with(tmp_path, monkeypatch, name, data):
    import base64
    import time

    import appdata
    from api import Api

    monkeypatch.setenv(appdata.ENV_DATA_DIR, str(tmp_path / "datos"))
    api = Api()
    job = api.start_batch([{"name": name, "data": base64.b64encode(data).decode()}], {"region": "CL"})
    state = api.get_job(job["job_id"])
    while not state["done"]:
        time.sleep(0.05)
        state = api.get_job(job["job_id"])
    item = state["items"][0]["id"]
    return api, {"id": item, "name": name, "text": state["results"][item]["text"], "edited": False,
                 "meta": state["results"][item]}


def _exported_text(fmt: str, path) -> str:
    from api import _export_text

    return _export_text(fmt, open(path, "rb").read())


# Nombres de archivo con el apellido o el RUT sintéticos, con separadores variados (revisión de
# Codex: "15.234.567-K_epicrisis.pdf" conservaba el RUT entero en la salida y en el .json).
FILE_NAMES = {
    "Vadremkuz_epicrisis.pdf": "PACIENTE_1_epicrisis",
    "Fuentes-epicrisis.pdf": "PACIENTE_1_epicrisis",
    "15.234.567-K_epicrisis.pdf": "RUN_CL_1_epicrisis",
    "epicrisis 15234567K.pdf": "epicrisis_RUN_CL_1",
    "15_234_567-k Vadremkuz.pdf": "RUN_CL_1_PACIENTE_1",
}


def _skeleton(text: str) -> str:
    import unicodedata

    return "".join(c for c in unicodedata.normalize("NFKD", text).lower() if c.isalnum())


def _identifiers_in(text: str) -> list[str]:
    """Apellidos y RUT sintéticos en `text`, con cualquier separador."""
    flat = _skeleton(text)
    return [s for s in ("vadremkuz", "fuentes", "zxqwerty", "15234567k", "15234567") if s in flat]


@pytest.mark.parametrize("fmt", ["md", "txt", "json", "docx"])
@pytest.mark.parametrize("name", list(FILE_NAMES))
def test_text_exports_hide_values_and_the_file_name(tmp_path, monkeypatch, fmt, name):
    """El nombre del archivo suele traer el del paciente o su RUT: no debe llegar al nombre del
    archivo exportado, al `source_file` del .json ni a la sugerencia del diálogo."""
    api, doc = _api_with(tmp_path, monkeypatch, name, make_pdf())
    try:
        assert _identifiers_in(doc["name"]), "control: el nombre original lo trae"
        res = api.export_document(tmp_path / f"x.{fmt}", doc, fmt, {"region": "CL"})
        assert res["ok"], res
        text = _exported_text(fmt, res["path"])
        assert not _identifiers_in(text) and CLINICAL in text, _identifiers_in(text)
        # Carpeta: genéricos por defecto; con los nombres originales, sin el dato.
        for generic, expected in ((None, "documento_01_anonimizado"), (False, f"{FILE_NAMES[name]}_anonimizado")):
            out = tmp_path / f"carpeta_{generic}"
            out.mkdir()
            kwargs = {} if generic is None else {"generic_names": generic}
            res = api.export_to_folder(str(out), [doc], fmt, {"region": "CL"}, **kwargs)
            written = res["written"][0]
            assert res["ok"] and Path(written).stem == expected, written
            assert not _identifiers_in(Path(written).name)
            assert not _identifiers_in(_exported_text(fmt, written))
        # Diálogo de guardar: la sugerencia tampoco lo lleva.
        asked = {}

        class Window:
            def create_file_dialog(self, _kind, **kwargs):
                asked.update(kwargs)
                return [str(tmp_path / f"dialogo.{fmt}")]

        import api as api_module

        monkeypatch.setattr(api_module, "_dialog_type", lambda n: n)
        api._set_window(Window())
        assert api.export_file(doc, fmt, {"region": "CL"})["ok"]
        assert asked["save_filename"] == f"{FILE_NAMES[name]}_anonimizado.{fmt}", asked
    finally:
        api.shutdown()


def test_scrubbed_names_fall_back_to_a_generic_name():
    from api import name_leaks, scrub_name

    meta = {"entities": [{"placeholder": "[RUN_CL_1]", "values": [RUT]},
                         {"placeholder": "[PACIENTE_1]", "values": [NAME]}]}
    assert name_leaks("15.234.567-K.pdf", meta) and name_leaks("x15_234_567k.pdf", meta)
    assert not name_leaks("RUN_CL_1_informe.pdf", meta) and not name_leaks("informe.pdf", meta)
    for raw in ("VADREMKUZ15234567K.pdf", "a.15.234.567-K.b.pdf", "Zxqwerty.Vadremkuz.Fuentes.txt"):
        out = scrub_name(raw, meta)
        assert out and not _identifiers_in(out) and not name_leaks(out, meta), out
    assert scrub_name("informe.pdf", meta) == "informe.pdf"


@pytest.mark.parametrize("fmt", ["md", "txt", "json", "docx"])
def test_an_edit_that_brings_back_a_hidden_value_is_not_saved(tmp_path, monkeypatch, fmt):
    api, doc = _api_with(tmp_path, monkeypatch, "a.pdf", make_pdf())
    try:
        edited = {**doc, "edited": True, "text": doc["text"] + f"\nNota: control de {NAME}."}
        target = tmp_path / f"x.{fmt}"
        res = api.export_document(target, edited, fmt, {"region": "CL"})
        assert res["error"] == "privacy_check_failed" and not target.exists()
        assert "Vadremkuz" not in str(res)
        # En la lista de excepciones, el usuario decidió conservarlo: se guarda.
        res = api.export_document(target, edited, fmt, {"region": "CL", "whitelist": [NAME]})
        assert res["ok"], res
    finally:
        api.shutdown()
