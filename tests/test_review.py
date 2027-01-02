"""Semáforo de revisión (fase 3): estados por documento y por página, y bloqueos en el backend.

Cada prueba incluye su control: el mismo caso sin el problema da verde y se puede exportar, y el
caso con el problema no se exporta, no se copia y no deja archivos.
"""

from __future__ import annotations

import base64
import io
import time

import pytest

from anonymizer import review
from anonymizer.document import Block, Document, Page


def _doc(*pages: str, warnings=(), ocr_failed=()) -> Document:
    return Document(name="x", warnings=list(warnings), pages=[
        Page(number=i, blocks=[Block("line", text=t)] if t else [], ocr_failed=i in ocr_failed)
        for i, t in enumerate(pages, start=1)])


def test_green_only_without_alerts_and_with_every_page_verified():
    r = review.review("*Página 1*\n\nDiagnóstico: asma.\n\n---\n\n*Página 2*\n\nControl en 2 semanas.\n",
                      source=None, docs=[_doc("a", "b")])
    assert r["status"] == "green" and r["page_counts"] == {"green": 2, "yellow": 0, "red": 0, "gray": 0}


def test_red_yellow_and_page_attribution():
    text = "*Página 1*\n\nRUT: 13.775.513-0\n\n---\n\n*Página 2*\n\nSe adjunta 111111110\n\n---\n\n*Página 3*\n\nOk.\n"
    r = review.review(text, source=None, docs=[_doc("a", "b", "c")])
    assert r["status"] == "red"
    assert r["pages"] == {"1": "red", "2": "yellow", "3": "green"}
    assert {(a["page"], a["severity"]) for a in r["alerts"]} == {("1", "critical"), ("2", "review")}
    # sin valores en el informe: sólo posiciones para resaltar localmente
    assert "13.775.513-0" not in repr(r) and "111111110" not in repr(r)
    a = next(a for a in r["alerts"] if a["page"] == "2")
    assert text[a["start"]:a["end"]] == "111111110"
    # resolver el amarillo conservando ese valor concreto; el rojo sigue
    r = review.review(text, source=None, docs=[_doc("a", "b", "c")], whitelist=["111111110"])
    assert r["pages"]["2"] == "green" and r["status"] == "red"


def test_text_format_markers_and_combined_view_labels():
    text = ("# Documento 1 de 2\n\nDiagnóstico: asma.\n\n# Documento 2 de 2\n\n*Página 1*\n\nOk.\n\n---\n\n"
            "*Página 2*\n\nSe adjunta 137755130\n")
    r = review.review(text, source=None, docs=[_doc("a"), _doc("b", "c")])
    assert r["pages"] == {"1:1": "green", "2:1": "green", "2:2": "yellow"} and r["total_pages"] == 3
    plain = "===== Página 1 =====\n\nOk.\n\n===== Página 2 =====\n\nSe adjunta 137755130\n"
    assert review.review(plain, source=None, docs=[_doc("a", "b")])["pages"] == {"1": "green", "2": "yellow"}


@pytest.mark.parametrize("doc", [
    _doc("a", "", warnings=["some_pages_without_text"]),        # escaneo sin OCR
    _doc("a", "b", ocr_failed={2}),                              # OCR sin resultado
    _doc("a", "", warnings=["page_error:2:dañada"]),            # página dañada
])
def test_unverified_pages_are_gray_until_accepted_in_that_document(doc):
    text = "*Página 1*\n\nOk.\n\n---\n\n*Página 2*\n\n> Página sin texto\n"
    r = review.review(text, source=None, docs=[doc])
    assert r["status"] == "gray" and r["pending_incomplete"] == ["2"] and r["pages"]["2"] == "gray"
    r = review.review(text, source=None, docs=[doc], accepted_incomplete=["2"])
    assert r["status"] == "green" and r["incomplete_pages"] == ["2"]


def test_a_blank_page_of_a_text_file_is_not_gray():
    assert review.incomplete_pages([_doc("a", "")]) == []  # control: sin aviso de escaneo


# ---------------------------------------------------------------- API
@pytest.fixture
def api(tmp_path, monkeypatch):
    import appdata
    from api import Api

    monkeypatch.setenv(appdata.ENV_DATA_DIR, str(tmp_path / "datos"))
    instance = Api()
    yield instance
    instance.shutdown()


def _pdf_with_blank_page() -> bytes:
    from reportlab.pdfgen import canvas

    buf = io.BytesIO()
    c = canvas.Canvas(buf)
    c.drawString(72, 720, "Diagnostico: asma bronquial.")
    c.showPage()
    c.showPage()  # página 2 sin texto (como un escaneo sin OCR)
    c.save()
    return buf.getvalue()


def _load(api, name: str, data: bytes) -> dict:
    job = api.start_batch([{"name": name, "data": base64.b64encode(data).decode()}], {"ocr_mode": "off"})
    state = api.get_job(job["job_id"])
    while not state["done"]:
        time.sleep(0.05)
        state = api.get_job(job["job_id"])
    item = state["items"][0]
    result = state["results"][item["id"]]
    return {"id": item["id"], "name": "x", "text": result["text"], "edited": False, "meta": result}


def test_api_gray_document_is_not_exported_or_copied_until_accepted(api, tmp_path, monkeypatch):
    doc = _load(api, "scan.pdf", _pdf_with_blank_page())
    r = api.review_documents([doc], {})["reviews"][doc["id"]]
    assert r["status"] == "gray" and r["pending_incomplete"] == ["2"]

    target = tmp_path / "salida.txt"
    target.write_text("anterior", encoding="utf-8")
    res = api.export_document(target, doc, "txt", {})
    assert res["error"] == "incomplete_pages" and res["pages"] == ["2"]
    assert target.read_text(encoding="utf-8") == "anterior"
    out = tmp_path / "lote"
    out.mkdir()
    res = api.export_to_folder(str(out), [doc], "txt", {})
    assert res["error"] == "incomplete_pages" and res["written"] == [] and not list(out.iterdir())

    copied: list[str] = []
    import sys
    import types
    monkeypatch.setitem(sys.modules, "pyperclip", types.SimpleNamespace(copy=copied.append))
    assert api.copy_to_clipboard(doc["text"], {}, doc)["error"] == "incomplete_pages" and copied == []

    # aceptar esas páginas en ese documento: se entrega
    accepted = {**doc, "accept_incomplete": ["2"]}
    assert api.review_documents([accepted], {})["reviews"][doc["id"]]["status"] == "green"
    assert api.export_document(target, accepted, "txt", {})["ok"]
    assert api.copy_to_clipboard(doc["text"], {}, accepted)["ok"] and copied


def test_api_review_matches_what_export_blocks(api, tmp_path):
    item = api.process_text("Diagnóstico: neumonía.", {})["item"]
    doc = {"id": item["id"], "name": "x", "edited": True, "meta": {}, "text": "Se adjunta 137755130"}
    r = api.review_documents([doc], {})["reviews"][item["id"]]
    assert r["status"] == "yellow"
    assert api.export_document(tmp_path / "a.txt", doc, "txt", {})["error"] == "privacy_review_required"
    doc["text"] = "Se adjunta [RUN_CL_1]"
    assert api.review_documents([doc], {})["reviews"][item["id"]]["status"] == "green"
    assert api.export_document(tmp_path / "a.txt", doc, "txt", {})["ok"]


def test_api_review_error_is_never_green(api, monkeypatch):
    def boom(*_a, **_k):
        raise RuntimeError("x")

    monkeypatch.setattr(review, "review", boom)
    r = api.review_documents([{"id": "z", "text": "Ok"}], {})["reviews"]["z"]
    assert r["status"] == "red" and r["error"]


def _combined(api, ids):
    res = api.combine_items(ids, {})
    result = res.get("result", res)
    return {"id": "combined", "ids": ids, "name": "", "text": result["text"], "edited": False, "meta": {}}


def test_api_combined_acceptance_is_bound_to_the_document_not_the_position(api, tmp_path):
    """Revisión de Codex 33f557c: aceptar 2:2 de A+B, quitar B y añadir C no acepta la página de C."""
    a = api.process_text("Diagnóstico: neumonía.", {})["item"]["id"]
    b = _load(api, "b.pdf", _pdf_with_blank_page())["id"]
    c = _load(api, "c.pdf", _pdf_with_blank_page())["id"]
    ab = _combined(api, [a, b])
    assert api.review_documents([ab], {})["reviews"]["combined"]["pending_incomplete"] == ["2:2"]
    accepted_b = {**ab, "accept_incomplete": [f"{b}#2"]}
    assert api.review_documents([accepted_b], {})["reviews"]["combined"]["status"] == "green"
    assert api.export_document(tmp_path / "ab.txt", accepted_b, "txt", {})["ok"]

    # la misma aceptación (de B) en A+C no vale para C; tampoco la etiqueta por posición
    ac = _combined(api, [a, c])
    for accept in ([f"{b}#2"], ["2:2"]):
        doc = {**ac, "accept_incomplete": accept}
        r = api.review_documents([doc], {})["reviews"]["combined"]
        assert r["status"] == "gray" and r["pending_incomplete"] == ["2:2"], accept
        target = tmp_path / "ac.txt"
        assert api.export_document(target, doc, "txt", {})["error"] == "incomplete_pages" and not target.exists()
    # control: aceptar la página de C, en C, sí
    accepted_c = {**ac, "accept_incomplete": [f"{c}#2"]}
    assert api.review_documents([accepted_c], {})["reviews"]["combined"]["status"] == "green"
    # reordenar (C antes que A) conserva la aceptación de C
    ca = {**_combined(api, [c, a]), "accept_incomplete": [f"{c}#2"]}
    assert api.review_documents([ca], {})["reviews"]["combined"]["status"] == "green"


def test_a_shift_handover_with_residual_names_is_never_green():
    """Revisión de Codex b725596: en las 22 estructuras de entrega de turno, si quedan nombres en la
    salida el semáforo no queda verde. Control: la misma entrega sin nombres sí puede quedar verde."""
    from api import Api
    from test_guard import REC_VARIANTS, _rec_leaked

    api = Api()
    for variant, make in REC_VARIANTS.items():
        res = api.process_text(make(), {"region": "CL"})
        doc = {"id": res["item"]["id"], "name": "x", "text": res["result"]["text"], "edited": False,
               "meta": res["result"]}
        status = api.review_documents([doc], {})["reviews"][doc["id"]]["status"]
        if _rec_leaked(doc["text"]):
            assert status in ("red", "yellow"), variant
    clean = "entrega de turno · Sala 3\nCama 1: [PACIENTE_1], RUT [RUN_CL_1]. Dg: Colecistitis aguda.\n"
    res = api.process_text(clean, {"region": "CL"})
    doc = {"id": res["item"]["id"], "name": "x", "text": res["result"]["text"], "edited": False, "meta": res["result"]}
    assert api.review_documents([doc], {})["reviews"][doc["id"]]["status"] == "green"


def test_a_shift_handover_with_several_codes_is_red_and_keeps_the_codes():
    """Revisión de Codex 4f6731d: con «J18.9 | I10 | E11.9 | N18.3» el semáforo daba verde en 8 de 24
    órdenes. Los nombres deben dar rojo y los códigos clínicos deben quedar en la salida."""
    import itertools

    from api import Api
    from test_guard import _rec_each, _rec_leaked

    api = Api()
    codes = "J18.9 | I10 | E11.9 | N18.3"
    for order in itertools.permutations("CNDE"):
        rows = "".join(" | ".join({"C": f"Cama {i + 1}", "N": n, "D": codes, "E": "54 años"}[k] for k in order) + "\n"
                       for i, (n, _r, _d) in _rec_each())
        res = api.process_text("Entrega de turno\n" + rows, {"region": "CL"})
        doc = {"id": res["item"]["id"], "name": "x", "text": res["result"]["text"], "edited": False,
               "meta": res["result"]}
        status = api.review_documents([doc], {})["reviews"][doc["id"]]["status"]
        o = "".join(order)
        assert all(c in doc["text"] for c in ("J18.9", "I10", "E11.9", "N18.3")), o
        if _rec_leaked(doc["text"]):
            assert status == "red", o
    clean = "Entrega de turno\nCama 1 | J18.9 | I10 | E11.9 | N18.3 | 54 años | [PACIENTE_1]\n"
    res = api.process_text(clean, {"region": "CL"})
    doc = {"id": res["item"]["id"], "name": "x", "text": res["result"]["text"], "edited": False, "meta": res["result"]}
    assert api.review_documents([doc], {})["reviews"][doc["id"]]["status"] == "green"


def test_a_surname_left_next_to_the_patient_marker_is_red():
    """Revisión de Codex 4f6731d: tres PDF con OCR en verde con «[PACIENTE_1] Núñez· RUT …»."""
    from api import Api

    api = Api()
    res = api.process_text("Paciente: Isabel Soto\nDiagnóstico: Neumonía", {"region": "CL"})
    for text, expected in [("[PACIENTE_1] Núñez· RUT [RUN_CL_1]\nDiagnóstico: Neumonía", "red"),
                           ("[PACIENTE_1] · RUT [RUN_CL_1]\nDiagnóstico: Neumonía", "green")]:
        doc = {"id": res["item"]["id"], "name": "x", "text": text, "edited": True, "meta": res["result"]}
        assert api.review_documents([doc], {})["reviews"][doc["id"]]["status"] == expected, text


def test_a_split_address_after_av_is_not_green_and_keeps_the_treatment():
    """Revisión de Codex dddc2d3 (fuzz-01234): verde con la dirección visible bajo un encabezado."""
    from api import Api

    api = Api()
    source = ("RECETA MÉDICA\nPACIENTE:\tGASPAR SILVA OKONKWO\nEdad: 54 años\n"
              "Rp: Atorvastatina 20 mg en la noche\nDOMICILIO : AV.\nPEDRO DE VALDIVIA 2552, BLOCK 1, PUENTE ALTO\n"
              "Control con Dr. Ignacio Morales.\n")
    res = api.process_text(source, {"region": "CL"})
    text = res["result"]["text"]
    assert "Atorvastatina 20 mg" in text and "VALDIVIA" not in text
    for body, expected in [(text, "green"),
                           (text.replace("[DIRECCION_1]", "PEDRO DE VALDIVIA 2552, BLOCK 1, PUENTE ALTO"), "red")]:
        doc = {"id": res["item"]["id"], "name": "x", "text": body, "edited": body != text, "meta": res["result"]}
        assert api.review_documents([doc], {})["reviews"][doc["id"]]["status"] == expected


def test_split_addresses_are_red_and_clinical_lines_stay_green(tmp_path):
    """Revisión de Codex 5353e2e: verde con «BRASIL 1234» o «DE VALDIVIA 2552» visibles y con el
    diagnóstico reemplazado. El resultado no los muestra, el semáforo da rojo si quedaran y la entrega
    se detiene; los datos clínicos siguen y quedan en verde."""
    from api import Api

    api = Api()
    for source, leak, old in [
        ("DOMICILIO : AV.\n\nBRASIL 1234\nDiagnóstico: HTA", "BRASIL 1234",
         "- **DOMICILIO:** AV.\n\n## BRASIL 1234\n\n- **Diagnóstico:** HTA\n"),
        ("DOMICILIO : AV. PEDRO\nDE VALDIVIA 2552, BLOCK 1, PUENTE ALTO\nDiagnóstico: HTA", "VALDIVIA 2552",
         "- **DOMICILIO:** [DIRECCION_1]\n\n## DE VALDIVIA 2552, BLOCK 1, PUENTE ALTO\n\n- **Diagnóstico:** HTA\n"),
    ]:
        res = api.process_text(source, {"region": "CL"})
        text = res["result"]["text"]
        assert leak not in text and "HTA" in text
        doc = {"id": res["item"]["id"], "name": "x", "text": old, "edited": True, "meta": res["result"]}
        assert api.review_documents([doc], {})["reviews"][doc["id"]]["status"] == "red"
        assert not api.export_document(tmp_path / "a.txt", doc, "txt", {}).get("ok")
        assert not (tmp_path / "a.txt").exists()
    for line in ("Diagnóstico: Neumonía", "Glucosa 92 mg/dL", "PA 120/80 mmHg", "Atorvastatina 20 mg en la noche"):
        res = api.process_text(f"DOMICILIO : AV.\n{line}", {"region": "CL"})
        doc = {"id": res["item"]["id"], "name": "x", "text": res["result"]["text"], "edited": False,
               "meta": res["result"]}
        assert line.split(": ")[-1] in doc["text"]
        assert api.review_documents([doc], {})["reviews"][doc["id"]]["status"] == "green", line


@pytest.mark.parametrize("fragment,leak", [
    ("AV.\nBrasil 1234/5", "1234/5"),
    ("AV.\nColón 1234-B", "1234-B"),
    ("AV.\n21 de Mayo 987", "Mayo 987"),
    ("AV.\nLos Aromos 1234\nDepto 503, Providencia", "Depto 503"),
    ("AV.\nLos Aromos\n2345, Depto 601, Providencia", "2345"),
    ("AV.\nLos Aromos\n2345, Providencia", "2345"),
    ("AV.\nLos Aromos\n2345 Providencia", "2345"),
    ("AV.\nLos Aromos\nN° 2345, Providencia", "2345"),
    ("AV.\nLos Aromos\n2345 - Providencia", "2345"),
    ("AV.\nLos Aromos\n2345, Providencia Hb=13.2", "Providencia"),
])
def test_the_four_new_split_addresses_are_hidden_and_red_if_left(fragment, leak, tmp_path):
    """Revisión de Codex 1cbe184 y f0619f3: verde y TXT autorizado con la calle, el departamento o la
    numeración de la tercera línea visibles."""
    from api import Api

    api = Api()
    res = api.process_text("DOMICILIO : " + fragment, {"region": "CL"})
    text = res["result"]["text"]
    assert leak not in text, text
    doc = {"id": res["item"]["id"], "name": "x", "text": text, "edited": False, "meta": res["result"]}
    assert api.review_documents([doc], {})["reviews"][doc["id"]]["status"] == "green"
    # control: el mismo resultado con el fragmento a la vista se detiene
    shown = "- **DOMICILIO:** " + fragment.replace("Los Aromos 1234\n", "[DIRECCION_1]\n", 1) \
        .replace("Los Aromos\n", "[DIRECCION_1]\n", 1)
    doc = {**doc, "text": shown, "edited": True}
    assert api.review_documents([doc], {})["reviews"][doc["id"]]["status"] == "red"
    assert not api.export_document(tmp_path / "a.txt", doc, "txt", {}).get("ok")
    assert not (tmp_path / "a.txt").exists()


def test_a_result_after_the_house_number_is_kept_and_green():
    """Revisión de Codex d36c9be: «2345, Providencia Hb=13.2» ocultaba también la hemoglobina."""
    from api import Api

    api = Api()
    res = api.process_text("DOMICILIO : AV.\nLos Aromos\n2345, Providencia Hb=13.2", {"region": "CL"})
    text = res["result"]["text"]
    assert "Hb=13.2" in text and "Providencia" not in text, text
    doc = {"id": res["item"]["id"], "name": "x", "text": text, "edited": False, "meta": res["result"]}
    assert api.review_documents([doc], {})["reviews"][doc["id"]]["status"] == "green"


SAME_LINE = [("    Interior=403", "403"), ("    Depto 503", "503"), ("\tCP 7500000", "7500000"),
             ("    Piso 4", "Piso 4"),
             ("  |  Depto 12", "Depto 12"), (" ; Block 3", "Block 3"), ("    Código postal=7500000", "7500000"),
             (" - Depto 12", "Depto 12")]


@pytest.mark.parametrize("tail,leak", SAME_LINE)
def test_the_rest_of_the_address_line_is_hidden_and_red_if_left(tail, leak, tmp_path):
    """Revisión de Codex 8bb6657: verde con Interior, Depto, CP o Piso a la vista tras un hueco."""
    from api import Api

    api = Api()
    res = api.process_text("Domicilio: Los Aromos 2345" + tail + "\nPA 120/80 mmHg", {"region": "CL"})
    text = res["result"]["text"]
    assert leak not in text and "PA 120/80 mmHg" in text, text
    doc = {"id": res["item"]["id"], "name": "x", "text": text, "edited": False, "meta": res["result"]}
    assert api.review_documents([doc], {})["reviews"][doc["id"]]["status"] == "green"
    # control: el mismo resultado con el resto de la línea a la vista se detiene
    doc = {**doc, "text": "Domicilio: [DIRECCION_1]" + tail + "\nPA 120/80 mmHg", "edited": True}
    assert api.review_documents([doc], {})["reviews"][doc["id"]]["status"] == "red"
    assert not api.export_document(tmp_path / "a.txt", doc, "txt", {}).get("ok")
    assert not (tmp_path / "a.txt").exists()


@pytest.mark.parametrize("source, kept, left, leak", [
    ("Nombre: Jara\nRojas, Diego\nPA 120/80 mmHg", "PA 120/80 mmHg",
     "Nombre: [PACIENTE_1]\nRojas, Diego\nPA 120/80 mmHg", "Rojas"),
    ("Calle de 9 de Julio 4532\nPA 120/80 mmHg", "PA 120/80 mmHg",
     "[DIRECCION_1] de Julio 4532\nPA 120/80 mmHg", "4532"),
    ("Domicilio: Los Aromos 2345 Na+=139\nPA 120/80 mmHg", "Na+=139", "", "Aromos"),
])
def test_the_aa02ac8_cases_are_hidden_and_never_green_if_left(source, kept, left, leak, tmp_path):
    """Revisión de Codex aa02ac8: verde con «Rojas, Diego» o «de Julio 4532» a la vista; sodio perdido."""
    from api import Api

    api = Api()
    res = api.process_text(source, {"region": "CL"})
    text = res["result"]["text"]
    assert kept in text, text
    doc = {"id": res["item"]["id"], "name": "x", "text": text, "edited": False, "meta": res["result"]}
    status = api.review_documents([doc], {})["reviews"][doc["id"]]["status"]
    # nunca verde con el dato a la vista («Calle de 9 de Julio» lo oculta el detector de #39; aquí lo detiene
    # el verificador)
    assert leak not in text and status == "green" or leak in text and status != "green", (text, status)
    if left:
        # control: el mismo resultado con el dato a la vista no queda en verde ni se escribe sin decidir
        doc = {**doc, "text": left, "edited": True}
        assert api.review_documents([doc], {})["reviews"][doc["id"]]["status"] != "green"
        assert not api.export_document(tmp_path / "a.txt", doc, "txt", {}).get("ok")
        assert not (tmp_path / "a.txt").exists()
