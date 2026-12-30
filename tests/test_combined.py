"""Vista "todo junto": varios documentos anonimizados, copiados y exportados como uno solo."""

from __future__ import annotations

import base64
import io
import json
import time
from pathlib import Path

import pytest

from anonymizer import anonymize_document, load_text
from anonymizer.pipeline import anonymize_combined

pdfium = pytest.importorskip("pypdfium2")
pytest.importorskip("reportlab.pdfgen.canvas")

from test_redact_pdf import make_pdf  # noqa: E402


def pdf_with_lines(lines: list[str]) -> bytes:
    import io

    from reportlab.lib.pagesizes import A4
    from reportlab.pdfgen import canvas

    buf = io.BytesIO()
    c = canvas.Canvas(buf, pagesize=A4)
    c.setFont("Helvetica", 14)
    for i, line in enumerate(lines):
        c.drawString(80, 700 - 20 * i, line)
    c.showPage()
    c.save()
    return buf.getvalue()

NAME = "Zxqwerty Vadremkuz Fuentes"
# El nombre sólo lleva etiqueta ("Paciente:") en el primer documento.
DOC_A = f"Paciente: {NAME}\nRUT: 15.234.567-K\nDiagnostico: Neumonia."
DOC_B = f"Control ambulatorio.\nSe revisa a {NAME} sin fiebre.\nIndicaciones: reposo."


def docs() -> list:
    return [load_text(DOC_A, name=f"epicrisis_{NAME}.txt"), load_text(DOC_B, name=f"control_{NAME}.txt")]


# --------------------------------------------------------------------------- motor

def test_same_person_gets_the_same_placeholder_in_every_document():
    result, _ = anonymize_combined(docs(), {"region": "CL"})
    text = result["text"]
    assert "Vadremkuz" not in text and "Zxqwerty" not in text
    first, second = text.split("# Documento 2 de 2")
    assert first.startswith("# Documento 1 de 2")
    patient = next(e["placeholder"] for e in result["entities"] if e["category"] == "PATIENT")
    assert patient in first and patient in second
    assert result["documents"] == 2 and result["pages"] == 2


def test_a_name_labelled_in_one_document_is_hidden_in_the_others():
    """Control negativo: anonimizado por separado, el segundo documento filtra el nombre."""
    alone = anonymize_document(load_text(DOC_B), {"region": "CL"})["text"]
    assert "Vadremkuz" in alone
    combined, _ = anonymize_combined(docs(), {"region": "CL"})
    assert "Vadremkuz" not in combined["text"]


def test_headings_never_include_file_names_and_follow_format_and_language():
    text_fmt, _ = anonymize_combined(docs(), {"output_format": "text"})
    assert "########## Documento 1 de 2 ##########" in text_fmt["text"]
    assert "epicrisis" not in text_fmt["text"] and "control_" not in text_fmt["text"]
    english, _ = anonymize_combined([load_text("Patient: John Smith"), load_text("Follow-up visit.")],
                                    {"language": "en"})
    assert english["text"].startswith("# Document 1 of 2")


def test_order_is_preserved():
    one, two = load_text("Primero: alergia a penicilina."), load_text("Segundo: control normal.")
    text = anonymize_combined([two, one], {})[0]["text"]
    assert text.index("Segundo") < text.index("Primero")


# --------------------------------------------------------------------------- API

def wait(api, job_id):
    state = api.get_job(job_id)
    while not state["done"]:
        time.sleep(0.05)
        state = api.get_job(job_id)
    return state


@pytest.fixture
def api(tmp_path, monkeypatch):
    import appdata
    from api import Api

    monkeypatch.setenv(appdata.ENV_DATA_DIR, str(tmp_path / "datos"))
    instance = Api()
    yield instance
    instance.shutdown()


def load_pdfs(api, *pdfs: bytes) -> list[str]:
    files = [{"name": f"{NAME}_{i}.pdf", "data": base64.b64encode(data).decode()} for i, data in enumerate(pdfs)]
    state = wait(api, api.start_batch(files, {})["job_id"])
    assert all(i["status"] == "done" for i in state["items"])
    return [i["id"] for i in state["items"]]


def test_combine_items_keeps_order_and_skips_unknown_ids(api):
    a = api.process_text(DOC_A, {"region": "CL"})["item"]["id"]
    b = api.process_text(DOC_B, {"region": "CL"})["item"]["id"]
    res = api.combine_items([b, "no-existe", a, b], {"region": "CL"})
    assert res["ok"]
    result = res["result"]
    assert result["id"] == "combined" and result["ids"] == [b, a] and result["documents"] == 2
    assert "Vadremkuz" not in result["text"]
    assert result["text"].index("Control ambulatorio") < result["text"].index("Neumonia")
    assert api.combine_items(["no-existe"], {}) == {"ok": False, "error": "no_document", "detail": ""}


def test_export_combined_text_formats(api, tmp_path):
    a = api.process_text(DOC_A, {"region": "CL"})["item"]["id"]
    b = api.process_text(DOC_B, {"region": "CL"})["item"]["id"]
    result = api.combine_items([a, b], {"region": "CL"})["result"]
    meta = {k: v for k, v in result.items() if k != "text"}
    document = {"id": "combined", "ids": [a, b], "name": "x", "text": result["text"], "edited": False, "meta": meta}

    txt = api.export_document(tmp_path / "todo.txt", document, "txt", {"region": "CL"})
    content = Path(txt["path"]).read_text(encoding="utf-8")
    assert "########## Documento 2 de 2 ##########" in content and "Vadremkuz" not in content

    out = api.export_document(tmp_path / "todo.json", document, "json", {"region": "CL"})
    data = json.loads(Path(out["path"]).read_text(encoding="utf-8"))
    assert data["source_file"] == "documentos_agrupados"
    assert "Vadremkuz" not in json.dumps(data)

    edited = api.export_document(tmp_path / "editado.md", {**document, "text": "a mano", "edited": True}, "md")
    assert Path(edited["path"]).read_text(encoding="utf-8").strip() == "a mano"


def test_combined_redacted_pdf_has_every_page_and_shares_decisions(api, tmp_path):
    labelled = make_pdf()  # "Paciente: <nombre>"
    unlabelled = pdf_with_lines([f"Se revisa a {NAME} sin fiebre.", "Indicaciones: reposo."])
    ids = load_pdfs(api, labelled, unlabelled)
    pasted = api.process_text("Nota: sin cambios.", {})["item"]["id"]
    document = {"id": "combined", "ids": [*ids, pasted], "name": "x", "text": "", "edited": False, "meta": {}}

    original = {"region": "CL", "pdf_dpi": 150, "pdf_mode": "original"}
    res = api.export_document(tmp_path / "todo.pdf", document, "pdf", original)
    assert res["ok"], res
    report = res["report"]
    assert report["pages"] == 2 and report["skipped"] == 1 and report["unlocated"] == []
    out = Path(res["path"]).read_bytes()
    pdf = pdfium.PdfDocument(out)
    assert len(pdf) == 2
    assert all(pdf[i].get_textpage().get_text_range() == "" for i in range(2))
    assert b"Vadremkuz" not in out and "Vadremkuz" not in json.dumps(report)

    # Control negativo: censurado por separado, el nombre sin etiqueta queda a la vista.
    alone = api.export_document(tmp_path / "solo.pdf", {"id": ids[1], "name": "b.pdf"}, "pdf",
                                {"region": "CL", "pdf_mode": "original"})
    assert alone["report"]["redactions"] == 0
    assert report["redactions"] >= alone["report"]["redactions"] + 2


def test_combined_rebuilt_pdf_includes_every_document_and_shares_decisions(api, tmp_path):
    """Modo predeterminado (reconstruido): un PDF nuevo con el texto anonimizado de todos los
    documentos del grupo, también el texto pegado, sin imágenes ni nombres de archivo."""
    import pdfplumber

    labelled = make_pdf()
    unlabelled = pdf_with_lines([f"Se revisa a {NAME} sin fiebre.", "Indicaciones: reposo."])
    ids = load_pdfs(api, labelled, unlabelled)
    pasted = api.process_text("Nota: sin cambios.", {})["item"]["id"]
    document = {"id": "combined", "ids": [*ids, pasted], "name": "x", "text": "", "edited": False, "meta": {}}
    res = api.export_document(tmp_path / "todo.pdf", document, "pdf", {"region": "CL"})
    assert res["ok"], res
    report = res["report"]
    assert report["mode"] == "rebuilt" and report["privacy_check"] == "passed"
    assert report["pages"] == 3 and report["skipped"] == 0
    out = Path(res["path"]).read_bytes()
    with pdfplumber.open(io.BytesIO(out)) as pdf:
        text = "\n".join(p.extract_text() or "" for p in pdf.pages)
        assert not any(p.images for p in pdf.pages)
    assert "Vadremkuz" not in text and "Vadremkuz" not in json.dumps(report)
    assert "Indicaciones: reposo." in text and "Nota: sin cambios." in text
    assert "Se revisa a [PACIENTE_1] sin fiebre." in text, "decisiones compartidas en el grupo"


def test_original_mode_blocks_a_pdf_with_unlocated_values(api, tmp_path, monkeypatch):
    """Modo original: si un dato detectado no se ubicó en las páginas podría seguir visible; no se
    guarda nada y se informa sin valores."""
    import api as api_module

    ids = load_pdfs(api, make_pdf())
    real = api_module.redact_pdf

    def unlocated(*args, **kwargs):
        pdf, report = real(*args, **kwargs)
        return pdf, {**report, "unlocated": ["[PACIENTE_1]"]}

    monkeypatch.setattr(api_module, "redact_pdf", unlocated)
    target = tmp_path / "x.pdf"
    res = api.export_document(target, {"id": ids[0], "name": "a.pdf"}, "pdf", {"pdf_mode": "original"})
    assert res["error"] == "privacy_check_failed" and not target.exists()
    assert "Vadremkuz" not in json.dumps(res)


def test_combined_pdf_requires_at_least_one_pdf(api, tmp_path):
    pasted = api.process_text(DOC_A, {})["item"]["id"]
    document = {"id": "combined", "ids": [pasted], "name": "x", "text": "", "edited": False, "meta": {}}
    assert api.export_document(tmp_path / "x.pdf", document, "pdf", {})["error"] == "not_pdf"


def test_export_file_suggests_a_generic_name(api, tmp_path, monkeypatch):
    import api as api_module

    monkeypatch.setattr(api_module, "_dialog_type", lambda name: name)
    a = api.process_text(DOC_A, {})["item"]["id"]
    asked = {}

    class Window:
        def create_file_dialog(self, _kind, **kwargs):
            asked.update(kwargs)
            return [str(tmp_path / kwargs["save_filename"])]

    api._set_window(Window())
    document = {"id": "combined", "ids": [a], "name": f"{NAME}.pdf", "text": "x", "edited": True, "meta": {}}
    assert api.export_file(document, "md", {})["ok"]
    assert asked["save_filename"] == "documentos_agrupados_anonimizado.md"
    assert api.export_file(document, "pdf", {})["error"] == "not_pdf"


def test_loaded_pdf_documents_combine(api):
    ids = load_pdfs(api, make_pdf(), make_pdf(name="Rosa Perez Soto"))
    result = api.combine_items(ids, {"region": "CL"})["result"]
    assert result["pages"] == 2 and "Vadremkuz" not in result["text"] and "Perez" not in result["text"]
