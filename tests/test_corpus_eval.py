"""Corpus sintético con datos anotados: métricas por categoría y reglas sin etiqueta.

Todos los datos son inventados (scripts/synth_corpus.py). Los umbrales protegen contra
regresiones; no son una validación clínica.
"""

from __future__ import annotations

import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))

from anonymizer import anonymize_document, load_text  # noqa: E402
from eval_corpus import document, evaluate, present  # noqa: E402
from synth_corpus import corpus, rut_dv  # noqa: E402


@pytest.fixture(scope="module")
def metrics():
    return evaluate(corpus(80))


def test_the_corpus_is_deterministic_and_synthetic():
    a, b = corpus(12), corpus(12)
    assert a == b
    assert {c["kind"] for c in a} == {"epicrisis", "laboratorio", "varios_pacientes", "interconsulta"}
    from anonymizer.validators import v_run_cl

    assert rut_dv(12345678) == "5"
    ruts = [i["value"] for c in corpus(40) for i in c["pii"] if i["category"] == "ID"]
    assert ruts and all(v_run_cl(r) for r in ruts)  # dígito verificador válido (aunque inventados)


def test_the_evaluator_detects_a_leak():
    """Control: si la salida fuera el texto original, todos los datos serían falsos negativos."""
    case = corpus(1)[0]
    original = "\n".join(case["pages"])
    for item in case["pii"]:
        assert present(item["value"], item["category"], original), item["category"]
    # y con separadores cambiados el número igual se reconoce
    assert present("12.345.678-5", "ID", "rut 12345678 5")
    assert present("+56 9 8765 4321", "PHONE", "fono 56-9-8765-4321")
    assert not present("12.345.678-5", "ID", "rut [RUN_CL_1]")


def test_recall_per_category(metrics):
    per = metrics["per_category"]
    for category in ("ID", "PHONE", "EMAIL", "ADDRESS", "BIRTHDATE", "RECORD", "PERSON"):
        assert per[category]["recall"] == 1.0, (category, per[category])
    # PATIENT: las únicas fallas conocidas son nombres que coinciden con el del médico tratante
    # (los profesionales no se ocultan por defecto).
    assert per["PATIENT"]["recall"] >= 0.99, per["PATIENT"]
    assert metrics["recall"] >= 0.99


def test_no_clinical_information_is_lost(metrics):
    assert metrics["clinical_lost"] == [], metrics["clinical_lost"][:5]
    assert metrics["precision"] >= 0.99


def _out(text: str, **options) -> str:
    return anonymize_document(load_text(text, "nota.txt"), {"region": "CL", **options})["text"]


@pytest.mark.parametrize("text,leak", [
    ("Cama 2: Juan Pedro Rivera Flores, RUT 14.567.890-2. Dg: Neumonía.", "Rivera"),
    ("Estimado colega: derivo a Pedro Álvarez Díaz por dolor torácico.", "Álvarez"),
    ("Acompaña su hija Bernardita Quiroga, quien recibe indicaciones.", "Quiroga"),
    ("La paciente Rosa Tapia Jara refiere cefalea.", "Tapia"),
    ("Contactar al (2) 2333 1430 en horario hábil.", "2333"),
    ("Celular 9 8765 4321.", "8765"),
    ("Estimado colega: derivo a\nPedro Álvarez Díaz por dolor torácico.", "Álvarez"),
    # OCR: valor rotulado ilegible (grupos separados, correo sin arroba): se oculta igual
    ("Cama 3: Ana Mora, RUT 14. 029. 171-4,  Dg: Fractura.", "029"),
    ("Correo: tomas.munozSsalud cl", "munozSsalud"),
    ("Correo: tomas. munoz@salud. cl", "munoz"),
    ("Cama 2: Ana Ruiz RUT, 23. 613. 167 k.  Dg: Neumonía", "613"),
    ("Cama 2: Juan Rivera, RUT 14.782. 574-3.  Dg: Diabetes", "574"),
    ("Paciente: isabel Soto Nuñez - RUT 13.775.513-0", "isabel"),
    ("Cama 3: Cristóbal Morales Núñez. RUT 14.567.890-2. Dg: Fractura", "Morales"),
    ("Fecha de nacímiento: 28/05/1942", "1942"),
    ("Fecha denacimiento: 28/05/1942", "1942"),
    ("Cama 3: Cristóbal Morales Núñez. RUt 14.567.890-2. Dg: Fractura", "Morales"),
])
def test_unlabelled_identifiers_are_hidden(text, leak):
    assert leak not in _out(text)


@pytest.mark.parametrize("text,kept", [
    ("Médico tratante: Dr. Andrés Valenzuela Ortiz RUT: 9.876.543-2", "Valenzuela"),
    ("Paciente Diabético Tipo 2 insulinorrequiriente.", "Diabético Tipo 2"),
    ("Signo de Murphy positivo. Escala de Glasgow 15.", "Murphy"),
    ("Plaquetas 245.000 /uL, leucocitos 7.200 /uL.", "245.000"),
])
def test_clinical_text_and_professionals_are_kept(text, kept):
    assert kept in _out(text)


def test_a_patient_repeated_across_pages_and_documents():
    case = next(c for c in corpus(8) if c["kind"] == "interconsulta")
    out = anonymize_document(document(case), {"region": "CL"})["text"]
    for item in case["pii"]:
        assert not present(item["value"], item["category"], out), item["category"]


# --------------------------------------------------------------------------- formatos exportados

def _text_pdf(pages: list[str]) -> bytes:
    """PDF con capa de texto (una página por página del caso)."""
    import io

    from reportlab.lib.pagesizes import A4
    from reportlab.pdfgen import canvas

    buf = io.BytesIO()
    c = canvas.Canvas(buf, pagesize=A4)
    for page in pages:
        c.setFont("Helvetica", 10)
        y = 800
        for line in page.split("\n"):
            c.drawString(50, y, line)
            y -= 14
        c.showPage()
    c.save()
    return buf.getvalue()


def _final(fmt: str, data: bytes) -> str:
    """Todo el texto del archivo final, legible: el JSON también con su campo «text» decodificado
    (en crudo los saltos van como \\n) y el .docx con un salto por párrafo y por salto de línea."""
    import html
    import io
    import json
    import re
    import zipfile

    from test_privacy_battery import _text

    if fmt == "pdf":
        return _text(data)
    if fmt == "docx":
        with zipfile.ZipFile(io.BytesIO(data)) as z:
            xml = "\n".join(z.read(n).decode("utf-8", "replace") for n in z.namelist() if n.endswith(".xml"))
        return html.unescape(re.sub(r"<[^>]+>", "", re.sub(r"</w:p>|<w:br/>", "\n", xml)))
    raw = data.decode("utf-8")
    return raw + "\n" + json.loads(raw)["text"] if fmt == "json" else raw


@pytest.mark.parametrize("fmt", ["md", "txt", "json", "docx", "pdf"])
def test_every_export_format_hides_the_annotated_values(tmp_path, monkeypatch, fmt):
    """Cada caso del corpus (incluye varios pacientes y nombres repetidos entre páginas), exportado
    a cada formato por la API: ningún dato anotado en el archivo final y lo clínico se conserva."""
    import base64
    import time

    import appdata
    from api import Api

    cases = corpus(8)
    monkeypatch.setenv(appdata.ENV_DATA_DIR, str(tmp_path / "datos"))
    api = Api()
    try:
        # El PDF censurado se rehace desde un PDF; el resto, desde el .txt.
        files = [{"name": f"{c['id']}.pdf", "data": base64.b64encode(_text_pdf(c["pages"])).decode()} if fmt == "pdf"
                 else {"name": f"{c['id']}.txt", "data": base64.b64encode("\f".join(c["pages"]).encode()).decode()}
                 for c in cases]
        def process(options):
            job = api.start_batch(files, options)
            state = api.get_job(job["job_id"])
            while not state["done"]:
                time.sleep(0.05)
                state = api.get_job(job["job_id"])
            return [{"id": i["id"], "name": i["name"], "text": state["results"][i["id"]]["text"], "edited": False,
                     "meta": state["results"][i["id"]]} for i in state["items"]]

        out = tmp_path / "salida"
        out.mkdir()
        # sint-004: el médico tratante comparte nombre con el paciente y se conserva por defecto. La
        # segunda capa lo marca como alerta pendiente: no se escribe ningún archivo del lote.
        res = api.export_to_folder(str(out), process({"region": "CL"}), fmt, {"region": "CL"})
        assert res["error"] == "privacy_review_required" and res["written"] == [], res
        assert not list(out.iterdir())
        # El usuario la resuelve ocultando también a los profesionales.
        options = {"region": "CL", "anonymize_professionals": True}
        res = api.export_to_folder(str(out), process(options), fmt, options)
        assert res["ok"] and len(res["written"]) == len(cases), res
        for case, path in zip(cases, res["written"], strict=True):
            data = Path(path).read_bytes()
            final = _final(fmt, data)
            # control: el original sí los tiene todos
            assert all(present(i["value"], i["category"], "\n".join(case["pages"])) for i in case["pii"])
            leaks = [i["category"] for i in case["pii"] if present(i["value"], i["category"], final)]
            # Única excepción conocida: un nombre de pila del paciente igual al del médico tratante
            # (los profesionales se conservan por defecto); el valor completo nunca queda.
            assert all(c == "PATIENT" for c in leaks), (case["id"], leaks)
            full = [i for i in case["pii"] if i["category"] == "PATIENT" and " " in i["value"]]
            assert not [i for i in full if present(i["value"], "PATIENT", final)], case["id"]
            lost = [v for v in case["clinical"] if not present(v, "CLINICAL", final)]
            assert not lost or fmt == "pdf" and all(len(v) > 60 for v in lost), (case["id"], fmt, lost)
    finally:
        api.shutdown()


# --------------------------------------------------------------------------- familiar en minúscula

def _pdf_text(data: bytes) -> str:
    import pypdfium2 as pdfium

    document = pdfium.PdfDocument(data)
    try:
        return "\n".join(p.get_textpage().get_text_range() for p in document)
    finally:
        document.close()


def _exported_pdf(text: str) -> tuple[str, str]:
    """(texto del PDF original, texto del PDF reconstruido), releídos con PDFium."""
    from anonymizer import load_bytes
    from anonymizer.pipeline import anonymize_with_redactor
    from anonymizer.rebuild_pdf import rebuild_pdf

    original = _text_pdf([text])
    doc = load_bytes("caso.pdf", original, ocr_mode="off")
    result, redactor = anonymize_with_redactor(doc, {"region": "CL"})
    pdf, _ = rebuild_pdf([doc], result, redactor)
    return _pdf_text(original), _pdf_text(pdf)


# Revisión de Codex (75d131f): nombres fuera de toda lista y en minúscula, y RUT con la etiqueta
# deteriorada. Cada caso: (línea, fragmentos que no deben quedar en el PDF exportado).
FINAL_PDF_LEAKS = [
    ("Acude con su madre isabel Flores para control de salud.", ["isabel", "flores"]),
    ("Acude con su madre renata Flores para control de salud.", ["renata", "flores"]),
    ("Acude con su madre renata flores para control de salud.", ["renata", "flores"]),
    ("Acude con su madre Renata Flores para control de salud.", ["renata", "flores"]),
    ("Acompanado por kwame mensah boateng, vecino.", ["kwame", "mensah", "boateng"]),
    ("Contacto de emergencia: hermano jurgen muller", ["jurgen", "muller"]),
    ("Representante legal: aurelio sandoval", ["aurelio", "sandoval"]),
    ("Paciente identificado como facundo nancupil", ["facundo", "nancupil"]),
    ("AUT: 137755130", ["137755130"]),
    ("AUT: 1377S513O", ["1377s513o"]),
    ("RU7 13 775 513-0", ["13 775 513"]),
    ("Ficha 4521. 13775513 0. Cama 2", ["13775513"]),
]


@pytest.mark.parametrize(("line", "leaks"), FINAL_PDF_LEAKS)
def test_the_final_pdf_hides_unknown_names_and_damaged_ruts(line, leaks):
    before, after = _exported_pdf(line + "\nDiagnostico: Neumonia adquirida en la comunidad.")
    before, after = before.lower(), after.lower()
    for leak in leaks:
        assert leak in before  # control: el original sí lo tiene
        assert leak not in after, after
    assert "neumonia adquirida en la comunidad" in after


@pytest.mark.parametrize("sentence", [
    "Su madre refiere dolor abdominal.", "Hija acompaña y trae exámenes.",
    "su madre isabel refiere dolor", "Madre con diabetes tipo 2 e hipertensión.",
    "Padre fallecido por infarto agudo al miocardio.", "Hermano rosa tiene asma.",
    "Antecedentes familiares: madre diabetes mellitus tipo 2, padre hipertensión arterial.",
    "Derivado por dolor torácico atípico.", "Derivado por cardiología para ecocardiograma.",
    "Acompañado por personal de enfermería.", "Se informa a familiar sobre evolución favorable.",
    "Madre con cáncer de mama a los 50 años.", "Contacto de emergencia: no informado.",
    "Madre usuaria de insulina NPH 20 UI.", "Abuela materna con enfermedad de Parkinson.",
    "Hijo menor de 5 años.", "Representante legal ausente.",
    "Paciente identificado como portador de marcapasos.",
    "Tía con artritis reumatoide en tratamiento con metotrexato 15 mg semanal.",
    "Responsable del paciente informado de la indicación de alta.",
    # números clínicos con 8-9 dígitos y dígito verificador «válido»
    "Hb 137755130 mg", "Leucocitos 13.775.513 0 /uL", "Carga viral 137755130 copias/mL.",
    "PA 120/80, FC 72, presión 120 80 72 36", "Valor 1377551,30",
])
def test_kinship_followed_by_clinical_text_is_kept(sentence):
    out = anonymize_document(load_text(sentence, "x.txt"), {"region": "CL"})["text"]
    assert out.replace("- **", "").replace(":**", ":").strip() == sentence  # sólo cambia el formato Markdown


def test_a_value_split_by_a_markdown_heading_is_still_counted():
    """Revisión de Codex: «- **DOMICILIO:** AV.» + «## PEDRO DE VALDIVIA 2552» no se contaba como fuga."""
    from eval_corpus import present

    value = "Av. Pedro de Valdivia 2552, Block 1, Puente Alto"
    assert present(value, "ADDRESS", "- **DOMICILIO:** AV.\n\n## PEDRO DE VALDIVIA 2552, BLOCK 1, PUENTE ALTO\n")
    assert not present(value, "ADDRESS", "- **DOMICILIO:** AV.\n\n## [DIRECCION_1]\n")


def test_mobile_cl_single_block():
    for phone in ("56 9 48142336", "56  9  48142336"):
        out = _out(f"Contactar al {phone}, PA 120/80.")
        assert "Contactar al [TELEFONO_1], PA 120/80." in out
    for value in ("156 9 48142336", "56 9 481423369", "56 9 48142336.5", "56 9\n48142336"):
        assert value in _out(value)
    assert "48142336" in _out("56 9 48142336", region="ES")
