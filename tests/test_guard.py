"""Segunda capa de privacidad: detector independiente (`guard`) y verificación del archivo final
(`file_guard`), integrados en la exportación (`api`).

Cada prueba positiva tiene su control: el documento sin censurar (o con el dato inyectado en una
parte oculta del archivo) debe bloquearse; el anonimizado correcto, no. Los datos son sintéticos.
"""

from __future__ import annotations

import importlib.util
import io
import itertools
import logging
import re
import sys
import types
import zipfile

import pytest

from anonymizer import file_guard, guard, load_text
from anonymizer.exporters import export_bytes
from anonymizer.pipeline import anonymize_document

PERSON = "Ignatius Okonkwo-Prieto"
TEXTS_WITH_DATA = {
    "EMAIL": "Contacto: i.okonkwo44@correo.cl para coordinar.",
    "RUT": "Se identifica con 13.775.513-0 en admisión.",
    "RUT_LABEL": "R.U.T 137755130 vigente.",
    "PHONE": "Llamar al +56 9 8765 4321 si empeora.",
    "PHONE_AREA": "Se puede contactar al (2) 2452 9511 o al hospital.",
    "LABEL_NAME": f"Paciente: {PERSON}",
    "LABEL_ADDRESS": "Domicilio: Pasaje Los Aromos 1234, Renca",
    "LABEL_BIRTH": "Fecha de nacimiento: 03/04/1961",
    "LABEL_RECORD": "Ficha clínica: 4471023",
    "CONTEXT": "Acude acompañada por su hija renata flores, quien firma.",
    "CONTEXT_EMERGENCY": "Contacto de emergencia: Wanjiru Kamau",
    "HONORIFIC": "El Sr. Okonkwo evoluciona favorablemente.",
    "NAME_RUT": "Cama 3: Cristóbal Morales Núñez, RUT 13.775.513-0",
}
CLINICAL = """Diagnóstico: Diabetes Mellitus tipo 2. Insuficiencia Cardíaca crónica.
Antecedentes familiares: madre con hipertensión arterial, padre con cáncer de colon.
Hemograma: Leucocitos 11.200 /mm3 (4.500 - 11.000). Plaquetas 250.000 /mm3. PCR 48 mg/L.
Signos vitales: PA 120/80 mmHg, FC 78 lpm, FR 16 rpm, SatO2 97%, T 36,8 °C.
Indicaciones: Metformina 850 mg cada 12 horas. Enalapril 10 mg al día. Control en 2 semanas.
Signo de Murphy positivo. Maniobra de Valsalva negativa. Escala de Glasgow 15.
Código CIE-10 E11.9. Hemoglobina glicosilada 7,8%. Creatinina 1,02 mg/dL. Dosis 0,5 mg/kg.
Paciente: [PACIENTE_1] · RUT: [RUN_CL_1] · Fono: [TELEFONO_1]
Fecha de ingreso: 12/03/2026. Médico tratante: Dra. Carolina Muñoz."""


@pytest.mark.parametrize("key", sorted(TEXTS_WITH_DATA))
def test_each_personal_datum_is_critical(key):
    findings = guard.scan(TEXTS_WITH_DATA[key])
    assert guard.verdict(findings) == "block", key


def test_clinical_text_and_placeholders_are_not_blocked():
    findings = guard.scan(CLINICAL)
    assert guard.verdict(findings) != "block", [(f.rule, CLINICAL[f.start:f.end]) for f in findings]


def test_a_name_from_the_original_is_caught_even_alone_and_elsewhere():
    source = f"Paciente: {PERSON}\nEvolución estable."
    output = "Paciente: [PACIENTE_1]\nEvolución estable. Se avisa a Okonkwo-Prieto del alta."
    assert guard.verdict(guard.scan(output, source)) == "block"
    assert guard.verdict(guard.scan("Paciente: [PACIENTE_1]\nEvolución estable.", source)) == "pass"


def test_a_professional_who_shares_the_surname_is_only_flagged_for_review():
    source = "Paciente: Luis Flores Soto\nTratante: Dr. Luis Flores"
    output = "Paciente: [PACIENTE_1]\nTratante: Dr. Luis Flores"
    assert guard.verdict(guard.scan(output, source)) == "review"


def test_findings_never_carry_the_value():
    findings = guard.scan(TEXTS_WITH_DATA["LABEL_NAME"])
    public = repr([f.public() for f in findings]) + repr(guard.summary(findings))
    assert "Okonkwo" not in public and "Ignatius" not in public


def test_an_internal_error_blocks(monkeypatch):
    monkeypatch.setattr(guard, "_emails", lambda c, t: 1 / 0)
    findings = guard.scan("texto cualquiera")
    assert guard.verdict(findings) == "block" and findings[0].rule == "guard_error"


def test_the_whitelist_is_per_value():
    text = TEXTS_WITH_DATA["CONTEXT_EMERGENCY"]
    assert guard.verdict(guard.scan(text, whitelist=["Wanjiru Kamau"])) == "pass"
    assert guard.verdict(guard.scan(text, whitelist=["otra persona"])) == "block"


@pytest.mark.parametrize("name,blocked", [
    ("documento_anonimizado.pdf", False), ("documento_03_anonimizado_2.docx", False),
    ("todo_junto_anonimizado.md", False), ("juan_perez_epicrisis.pdf", True),
    ("epicrisis 15234567K.pdf", True), ("13.775.513-0.txt", True),
    # revisión de Claude sobre f4e6f21: fechas y palabras clínicas no son datos personales
    ("resumen_2027-01-15.txt", False), ("epicrisis_15-01-2027.docx", False), ("notas_turno_noche.md", False),
    ("lab_results.pdf", False), ("rosa_tapia_2027-01-15.txt", True), ("informe_12345678.txt", True),
])
def test_filenames(name, blocked):
    assert (guard.verdict(guard.scan_filename(name)) == "block") is blocked


# --------------------------------------------------------------------------- archivos finales

def _docx_with(part: str, xml: str) -> bytes:
    """El DOCX que genera la app, con una parte añadida o reemplazada."""
    base = export_bytes("docx", "Texto anonimizado sin datos.", {"name": "documento"})
    out = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(base)) as src, zipfile.ZipFile(out, "w") as dst:
        for item in src.infolist():
            if item.filename != part:
                dst.writestr(item, src.read(item.filename))
        dst.writestr(part, xml)
    return out.getvalue()


@pytest.mark.parametrize("fmt", ["txt", "md", "json", "docx"])
def test_every_text_format_blocks_the_uncensored_and_passes_the_clean(fmt):
    leaked = export_bytes(fmt, "\n".join(TEXTS_WITH_DATA.values()), {"name": "documento"})
    clean = export_bytes(fmt, CLINICAL, {"name": "documento"})
    assert file_guard.inspect(fmt, leaked).verdict == "block"
    assert file_guard.inspect(fmt, clean).verdict != "block"


W = '<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:r><w:t>{}</w:t></w:r></w:p>'


@pytest.mark.parametrize("part,xml", [
    ("word/header1.xml", W.format(f"Paciente: {PERSON}")),
    ("word/footer1.xml", W.format("RUT 13.775.513-0")),
    ("word/comments.xml", W.format("Contacto de emergencia: Wanjiru Kamau")),
    ("docProps/core.xml", f"<cp:coreProperties><dc:title>Nombre: {PERSON}</dc:title></cp:coreProperties>"),
    ("docProps/custom.xml", "<Properties><property><vt:lpwstr>i.okonkwo44@correo.cl</vt:lpwstr></property>"
                            "</Properties>"),
])
def test_docx_hidden_parts_are_checked(part, xml):
    assert file_guard.inspect("docx", _docx_with(part, xml)).verdict == "block"


@pytest.mark.parametrize("part", ["word/media/image1.png", "word/embeddings/oleObject1.bin",
                                  "word/vbaProject.bin"])
def test_docx_parts_that_cannot_be_read_block(part):
    inspection = file_guard.inspect("docx", _docx_with(part, "x"))
    assert inspection.verdict == "block" and inspection.blocking_unverified


def test_an_unreadable_file_blocks():
    for fmt in ("txt", "json", "docx", "pdf"):
        assert file_guard.inspect(fmt, b"\xff\xfe\x00garbage").verdict == "block", fmt


def _pdf(text_lines: list[str], *, title: str | None = None, annotation: str | None = None,
         invisible: str | None = None, attachment: bytes | None = None, image: bool = False) -> bytes:
    from reportlab.lib.pagesizes import A4
    from reportlab.pdfgen import canvas

    buf = io.BytesIO()
    c = canvas.Canvas(buf, pagesize=A4)
    if title:
        c.setTitle(title)
    c.setFont("Helvetica", 12)
    for i, line in enumerate(text_lines):
        c.drawString(72, 760 - 18 * i, line)
    if invisible:  # capa de texto invisible (modo 3), como la de un PDF escaneado con OCR
        t = c.beginText(72, 400)
        t.setTextRenderMode(3)
        t.textLine(invisible)
        c.drawText(t)
    if annotation:
        c.textAnnotation(annotation, Rect=(400, 400, 500, 450))
    if image:
        from PIL import Image
        from reportlab.lib.utils import ImageReader

        im = io.BytesIO()
        Image.new("L", (20, 20), 128).save(im, "PNG")
        c.drawImage(ImageReader(io.BytesIO(im.getvalue())), 72, 200, 40, 40)
    c.showPage()
    c.save()
    data = buf.getvalue()
    if attachment is not None:  # con pypdfium2 (dependencia del proyecto)
        import ctypes

        import pypdfium2 as pdfium
        import pypdfium2.raw as raw

        pdf = pdfium.PdfDocument(data)
        name = ctypes.create_string_buffer("adjunto.txt\0".encode("utf-16-le"))  # FPDF_WIDESTRING
        handle = raw.FPDFDoc_AddAttachment(pdf, ctypes.cast(name, ctypes.POINTER(raw.FPDF_WCHAR)))
        assert raw.FPDFAttachment_SetFile(handle, pdf, attachment, len(attachment))
        out = io.BytesIO()
        pdf.save(out)
        pdf.close()
        data = out.getvalue()
    return data


CLEAN_LINES = ["Epicrisis", "Paciente: [PACIENTE_1]", "Diagnóstico: Neumonía adquirida en la comunidad."]


def test_pdf_clean_passes_and_visible_data_blocks():
    assert file_guard.inspect("pdf", _pdf(CLEAN_LINES)).verdict != "block"
    assert file_guard.inspect("pdf", _pdf(CLEAN_LINES + [f"Paciente: {PERSON}"])).verdict == "block"


@pytest.mark.parametrize("kwargs", [
    {"title": f"Nombre: {PERSON}"},
    {"invisible": "Contacto: i.okonkwo44@correo.cl"},
    {"annotation": "RUT 13.775.513-0"},
    {"attachment": b"cualquier cosa"},
    {"image": True},  # el PDF reconstruido no lleva imágenes: una imagen no se puede revisar
])
def test_pdf_hidden_content_blocks(kwargs):
    inspection = file_guard.inspect("pdf", _pdf(CLEAN_LINES, **kwargs))
    assert inspection.verdict == "block", inspection.public()


def test_original_look_pdf_page_images_are_a_notice_not_an_identity_alert():
    inspection = file_guard.inspect("pdf", _pdf(CLEAN_LINES, image=True), pdf_mode="original")
    assert inspection.verdict == "pass" and inspection.notices == ["pdf_page_images"]
    # control: un dato ambiguo en el texto sí es una alerta pendiente
    ambiguous = _pdf(CLEAN_LINES + ["Se adjunta 137755130"], image=True)
    assert file_guard.inspect("pdf", ambiguous, pdf_mode="original").verdict == "review"


@pytest.mark.parametrize("text", ["Bloqueo de Rama Derecha.", "Hospital Padre Hurtado.",
                                  "Síndrome de Guillain Barré descartado."])
def test_clinical_terms_and_institutions_are_not_alerts(text):
    assert guard.verdict(guard.scan(text)) == "pass"
    assert guard.verdict(guard.scan("Se conversa con Francisco Silva.")) != "pass"  # control


def test_hidden_values_from_the_main_engine_are_counted():
    rx = re.compile("Zorvanek", re.IGNORECASE)
    inspection = file_guard.inspect("txt", b"texto con zorvanek dentro", hidden_values_re=rx)
    assert inspection.leaked == 1 and inspection.verdict == "block"


# --------------------------------------------------------------------------- integración (api)

@pytest.fixture
def api(tmp_path, monkeypatch):
    import appdata
    from api import Api

    monkeypatch.setenv(appdata.ENV_DATA_DIR, str(tmp_path / "datos"))
    instance = Api()
    yield instance
    instance.shutdown()


def _residue(folder) -> list[str]:
    return [p.name for p in folder.iterdir() if p.name.endswith(".partial")]


def test_export_blocks_what_the_main_engine_missed(api, tmp_path, caplog):
    """El motor principal no ve el dato (se simula una edición manual que lo agrega): la segunda capa
    lo encuentra por su cuenta, no escribe nada y no lo registra en el log."""
    item = api.process_text("Diagnóstico: neumonía. Control en 2 semanas.", {})["item"]
    edited = {"id": item["id"], "name": "x", "edited": True, "meta": {},
              "text": "Diagnóstico: neumonía.\nContacto de emergencia: Wanjiru Kamau, +56 9 8765 4321"}
    target = tmp_path / "documento_anonimizado.md"
    with caplog.at_level(logging.DEBUG):
        res = api.export_document(target, edited, "md", {})
    assert res["error"] == "privacy_check_failed" and res["guard"]["verdict"] == "block"
    assert not target.exists() and not _residue(tmp_path)
    assert "Wanjiru" not in caplog.text + repr(res) and "8765" not in caplog.text + repr(res)
    # Control: el mismo documento sin el dato se guarda.
    edited["text"] = "Diagnóstico: neumonía.\nContacto de emergencia: [CONTACTO_1]"
    assert api.export_document(target, edited, "md", {})["ok"] and target.exists()


def test_a_batch_with_one_bad_document_writes_nothing(api, tmp_path):
    good = api.process_text("Diagnóstico: neumonía.", {})["item"]
    bad = api.process_text("Diagnóstico: asma.", {})["item"]
    docs = [{"id": good["id"], "name": "a", "edited": False, "text": "Diagnóstico: neumonía.", "meta": {}},
            {"id": bad["id"], "name": "b", "edited": True, "meta": {},
             "text": "Diagnóstico: asma. Correo: i.okonkwo44@correo.cl"}]
    out = tmp_path / "salida"
    out.mkdir()
    res = api.export_to_folder(str(out), docs, "txt", {})
    assert not res["ok"] and res["failed_index"] == 2 and res["written"] == []
    assert list(out.iterdir()) == []
    docs[1]["text"] = "Diagnóstico: asma. Correo: [EMAIL_1]"
    assert api.export_to_folder(str(out), docs, "txt", {})["count"] == 2


def test_a_failed_write_leaves_no_partial_file(api, tmp_path, monkeypatch):
    import api as api_mod

    item = api.process_text("Diagnóstico: neumonía.", {})["item"]
    doc = {"id": item["id"], "name": "x", "edited": False, "text": "Diagnóstico: neumonía.", "meta": {}}

    def boom(fd):
        raise OSError("disco lleno")

    monkeypatch.setattr(api_mod.os, "fsync", boom)
    target = tmp_path / "documento_anonimizado.txt"
    res = api.export_document(target, doc, "txt", {})
    assert res["error"] == "write_error" and not target.exists() and not _residue(tmp_path)


def test_a_pending_alert_writes_nothing_and_keeps_existing_files(tmp_path):
    """Revisión de Codex e99d13c: un RUT válido sin formato (alerta «review») no se escribía."""
    import api as api_mod

    target = tmp_path / "documento_anonimizado.txt"
    target.write_text("contenido anterior", encoding="utf-8")
    res = api_mod.Api._write(target, "txt", "137755130", None)
    assert res["error"] == "privacy_review_required" and res["guard"]["verdict"] == "review"
    assert res["guard"]["by_category"] == {"ID": 1} and "137755130" not in repr(res)
    assert target.read_text(encoding="utf-8") == "contenido anterior" and not _residue(tmp_path)
    # Resolver la alerta (conservar ese valor concreto) permite guardar; ocultarla también.
    assert api_mod.Api._write(target, "txt", "137755130", None, {"whitelist": ["137755130"]})["ok"]
    assert api_mod.Api._write(target, "txt", "[RUN_CL_1]", None)["ok"]


def test_the_clipboard_is_checked_too(api, monkeypatch):
    import sys
    import types

    copied: list[str] = []
    monkeypatch.setitem(sys.modules, "pyperclip", types.SimpleNamespace(copy=copied.append))
    assert api.copy_to_clipboard("Paciente: Ignatius Okonkwo-Prieto")["error"] == "privacy_check_failed"
    assert copied == []
    assert api.copy_to_clipboard("Paciente: [PACIENTE_1]")["ok"] and copied
    # una alerta pendiente tampoco se copia
    copied.clear()
    assert api.copy_to_clipboard("Se adjunta 137755130")["error"] == "privacy_review_required"
    assert copied == []


def test_without_native_clipboard_the_backend_only_approves(api, monkeypatch):
    import sys

    monkeypatch.setitem(sys.modules, "pyperclip", None)  # import falla
    assert api.copy_to_clipboard("Paciente: [PACIENTE_1]") == {"ok": True, "approved": True, "copied": False}
    assert not api.copy_to_clipboard("RUT: 13.775.513-0")["ok"]


@pytest.mark.parametrize("text", ["Estimado colega: detivo a Pedro Álvarez Díaz por colecistitis.",
                                  "Acude acompanada por Wanjiru Kamau."])
def test_context_words_damaged_by_ocr(text):
    assert guard.verdict(guard.scan(text)) == "block"
    # control: sin el nombre, la misma frase no bloquea
    assert guard.verdict(guard.scan(text.replace("Pedro Álvarez Díaz", "[PACIENTE_1]")
                                    .replace("Wanjiru Kamau", "[CONTACTO_1]"))) != "block"


def test_a_label_whose_value_is_hidden_is_not_flagged_by_ocr_noise():
    text = "Laboratorio Clínico * Paciente: [PACIENTE_1] * RUT [RUN_CL_1]\nPaciente: ingresa por disnea."
    assert guard.verdict(guard.scan(text)) == "pass"


@pytest.mark.parametrize(("text", "partial"), [
    ("RUT: 13.775.513-0", "775"),
    ("Correo: paciente@example.org", "org"),
    ("Se adjunta 137755130", "1377551300"),
    ("Se adjunta 137755130", "37755130"),
])
def test_an_exception_must_match_the_whole_value(text, partial):
    """Revisión de Codex 9d94502: una parte de un valor, o un valor que contiene a otro, no autoriza."""
    assert guard.verdict(guard.scan(text, whitelist=[partial])) != "pass"
    # control: el valor completo sí (con o sin formato, sin distinguir mayúsculas)
    whole = {"RUT": "13775513-0", "Correo": "Paciente@Example.org", "Se adjunta": "137755130"}
    kept = next(v for k, v in whole.items() if text.startswith(k))
    assert guard.verdict(guard.scan(text, whitelist=[kept])) == "pass"


def test_a_partial_exception_writes_and_copies_nothing(api, tmp_path, monkeypatch):
    import sys
    import types

    import api as api_mod

    target = tmp_path / "salida.txt"
    target.write_text("anterior", encoding="utf-8")
    options = {"whitelist": ["775"]}
    res = api_mod.Api._write(target, "txt", "RUT: 13.775.513-0", None, options)
    assert res["error"] == "privacy_check_failed" and target.read_text(encoding="utf-8") == "anterior"
    assert not _residue(tmp_path)
    monkeypatch.setitem(sys.modules, "pyperclip", None)  # sin portapapeles nativo: sólo aprobaría
    assert not api.copy_to_clipboard("RUT: 13.775.513-0", options)["ok"]
    copied: list[str] = []
    monkeypatch.setitem(sys.modules, "pyperclip", types.SimpleNamespace(copy=copied.append))
    assert not api.copy_to_clipboard("Correo: paciente@example.org", {"whitelist": ["org"]})["ok"] and not copied


def test_keeping_a_whole_name_covers_only_that_name():
    src = "Paciente: Ignacio Vadremkuz Lefebre"
    kept = guard.scan("Consulta con Ignacio Vadremkuz Lefebre.", src, whitelist=["Ignacio Vadremkuz Lefebre"])
    assert guard.verdict(kept) == "pass"
    # control: la misma palabra en otro lugar sigue alertando
    alone = guard.scan("Consulta con Ignacio Vadremkuz Lefebre. Vadremkuz refiere dolor.", src,
                       whitelist=["Ignacio Vadremkuz Lefebre"])
    assert guard.verdict(alone) != "pass"


@pytest.mark.parametrize("kept", ["REF137755130", "137755130@example.org", "Ficha 137755130"])
def test_an_alphanumeric_exception_does_not_authorize_the_bare_number(api, tmp_path, monkeypatch, kept):
    """Revisión de Codex f627fa0: una referencia o un correo con esos dígitos no autoriza el RUT."""
    import sys

    import api as api_mod

    target = tmp_path / "salida.txt"
    target.write_text("anterior", encoding="utf-8")
    options = {"whitelist": [kept]}
    res = api_mod.Api._write(target, "txt", "RUT: 13.775.513-0", None, options)
    assert res["error"] == "privacy_check_failed" and target.read_text(encoding="utf-8") == "anterior"
    monkeypatch.setitem(sys.modules, "pyperclip", None)
    assert not api.copy_to_clipboard("RUT: 13.775.513-0", options)["ok"]
    # control: el valor alfanumérico completo sí se conserva donde aparece tal cual
    assert guard.verdict(guard.scan(f"Se adjunta {kept}.", whitelist=[kept])) == "pass"
    # control: el RUT como identificador sí se conserva con otro formato
    assert guard.verdict(guard.scan("RUT: 13.775.513-0", whitelist=["13775513-0"])) == "pass"


SHIFT = """entrega de turno · Sala 3
Cama 1: cristóbal tapia kamau, RUT [RUN_CL_1]. Dg: Colecistitis aguda litiásica.
Cama 2: renata contreras rodríguez, RUT [RUN_CL_2]. Dg: Insuficiencia cardíaca.
Cama 3: agustina carmen castro pérez, RUT [RUN_CL_3]. Dg: Fractura de radio distal.
Cama 4: francisco ñancupil rodríguez, RUT [RUN_CL_4]. Dg: Infección urinaria baja.
Cama 5: rosa camila gutiérrez figueroa, RUT [RUN_CL_5]. Dg: Insuficiencia cardíaca.
"""


def test_names_in_a_shift_handover_are_critical_even_in_lowercase(api, tmp_path):
    """Revisión de Codex (fuzz-00053): cinco nombres en minúsculas junto a sus RUT ocultos."""
    import api as api_mod

    found = [f for f in guard.scan(SHIFT) if f.rule == "bed_line"]
    names = [SHIFT[f.start:f.end] for f in found]
    assert names == ["cristóbal tapia kamau", "renata contreras rodríguez", "agustina carmen castro pérez",
                     "francisco ñancupil rodríguez", "rosa camila gutiérrez figueroa"]
    assert all(f.severity == guard.CRITICAL for f in found)
    # los diagnósticos no quedan dentro de ningún hallazgo
    for dx in ("Colecistitis aguda litiásica", "Insuficiencia cardíaca", "Fractura de radio distal"):
        at = SHIFT.index(dx)
        assert not any(f.start < at + len(dx) and at < f.end for f in guard.scan(SHIFT))
    target = tmp_path / "turno.txt"
    res = api_mod.Api._write(target, "txt", SHIFT, None, {})
    assert res["error"] == "privacy_check_failed" and not target.exists()
    # controles: con los nombres ya ocultos no hay alerta de cama; con mayúsculas también se detecta
    hidden = "Cama 1: [PACIENTE_1], RUT [RUN_CL_1]. Dg: Colecistitis aguda.\n"
    assert not [f for f in guard.scan(hidden) if f.rule == "bed_line"]
    assert [f for f in guard.scan("Cama 2: Renata Contreras, RUT [RUN_CL_2].") if f.rule == "bed_line"]


SHIFT_RAW = """entrega de turno · Sala 3
Cama 1: cristóbal tapia kamau{sep}RUT 12.188.838-6. Dg: Colecistitis aguda litiásica.
Cama 2: renata contreras rodríguez{sep}RUT 17.947.574-K. Dg: Insuficiencia cardíaca.
Cama 3: agustina carmen castro pérez{sep}RUT 19.683.493-1. Dg: Fractura de radio distal.
Cama 4: francisco ñancupil rodríguez{sep}RUT 21.038.164-3. Dg: Infección urinaria baja.
Cama 5: rosa camila gutiérrez figueroa{sep}RUT 18.358.455-3. Dg: Insuficiencia cardíaca.
"""
SHIFT_NAMES = ["cristóbal tapia kamau", "renata contreras rodríguez", "agustina carmen castro pérez",
               "francisco ñancupil rodríguez", "rosa camila gutiérrez figueroa"]


@pytest.mark.parametrize("sep", [", ", "; ", " ", " - ", " | ", " / ", ": ", ",\t"])
def test_a_shift_handover_is_not_delivered_with_any_separator(api, tmp_path, sep):
    """Revisión de Codex 99c072f: «; RUT» o « RUT» en vez de la coma dejaban pasar los cinco nombres."""
    source = SHIFT_RAW.format(sep=sep)
    res = api.process_text(source, {"region": "CL"})
    item, result = res["item"], res["result"]
    doc = {"id": item["id"], "name": "x", "text": result["text"], "edited": False, "meta": result}
    target = tmp_path / "turno.txt"
    out = api.export_document(target, doc, "txt", {})
    if out.get("ok"):  # sólo se admite si el archivo final no contiene ningún nombre
        written = target.read_text(encoding="utf-8").lower()
        assert not any(n in written for n in SHIFT_NAMES), written
    else:
        assert out["error"] == "privacy_check_failed" and not target.exists()
    found = [result["text"][f.start:f.end] for f in guard.scan(result["text"], source) if f.rule == "bed_line"]
    assert found == [n for n in SHIFT_NAMES if n in result["text"]]


SHIFT_LAYOUTS = {
    "salto antes del RUT": lambda s: s.replace("{sep}RUT", ",\nRUT"),
    "viñeta": lambda s: s.replace("Cama", "- Cama").replace("{sep}", ", "),
    "numerada": lambda s: s.replace("Cama", "1. Cama").replace("{sep}", ", "),
    "negrita": lambda s: s.replace("Cama 1:", "**Cama 1:**").replace("{sep}", ", "),
    "nombre partido": lambda s: s.replace(" kamau{sep}", "\nkamau, ").replace("{sep}", ", "),
    "viñeta y salto": lambda s: s.replace("Cama", "* Cama").replace("{sep}RUT", ";\n\nRUT"),
    # revisión de Codex b725596
    "punto medio": lambda s: s.replace("{sep}", " · "),
    "tabla": lambda s: re.sub(r"Cama (\d): ([^{]+)\{sep\}(RUT [^ ]+)\. Dg: ([^\n]+)", r"| Cama \1 | \2 | \3 | \4 |", s),
    "sin RUT": lambda s: re.sub(r"\{sep\}RUT [^ ]+(?=\. Dg:)", "", s),
    "salto tras dos puntos": lambda s: s.replace("{sep}", ", ").replace(": ", ":\n"),
}


@pytest.mark.parametrize("fmt", ["txt", "md", "json", "docx"])
@pytest.mark.parametrize("layout", list(SHIFT_LAYOUTS))
def test_a_shift_handover_is_not_delivered_in_any_layout(api, tmp_path, layout, fmt):
    """Revisión de Codex b4ade02: salto de línea antes del RUT o viñetas dejaban pasar los nombres."""
    from anonymizer import file_guard

    source = SHIFT_LAYOUTS[layout](SHIFT_RAW)
    res = api.process_text(source, {"region": "CL"})
    item, result = res["item"], res["result"]
    doc = {"id": item["id"], "name": "x", "text": result["text"], "edited": False, "meta": result}
    # Control: el original sin censurar se bloquea (el verificador detectaría la fuga).
    assert guard.verdict(guard.scan(source, source)) == "block"
    # Si el detector dejó un nombre a la vista, el verificador bloquea. Si los ocultó todos, no hay fuga que
    # bloquear (con un detector que ya reconoce listados de camas).
    flat = result["text"].lower().replace(" ", "").replace("\n", "")
    if any(n.replace(" ", "") in flat for n in SHIFT_NAMES):
        assert guard.verdict(guard.scan(result["text"], source)) == "block"
    target = tmp_path / f"turno.{fmt}"
    out = api.export_document(target, doc, fmt, {})
    if out.get("ok"):  # sólo se admite si el archivo final no contiene ningún nombre
        texts, _, _ = file_guard.parts(fmt, target.read_bytes())
        written = "\n".join(t for _, t in texts).lower()
        assert not any(n.replace(" ", "") in written.replace(" ", "").replace("\n", "") for n in SHIFT_NAMES)
    else:
        assert out["error"] == "privacy_check_failed" and not target.exists()


def test_shift_rows_without_a_name_do_not_alert():
    """Control de la regla por registro: filas sin nombre no bloquean ni marcan el diagnóstico."""
    rows = """entrega de turno · Sala 3
Cama 1: [PACIENTE_1], RUT [RUN_CL_1]. Dg: Colecistitis aguda.
Cama 2: libre.
Cama 3: Neumonía adquirida en la comunidad, en tratamiento.
Cama 4:
Dg: Insuficiencia cardíaca.
**Cama 5:**

**Dg:** Fractura de radio distal derecha.
| Cama 6 | [PACIENTE_2] | [RUN_CL_2] | Fractura de cadera |
- Cama 7: paciente estable, sin cambios.
"""
    assert not [f for f in guard.scan(rows) if f.rule == "bed_line"]
    assert guard.verdict(guard.scan(rows)) == "pass"


# --- Entregas de turno por estructura (revisión de Codex b725596). Datos inventados. ---------------
REC_NAMES = ["cristóbal tapia kamau", "renata contreras rodríguez", "agustina carmen castro pérez",
             "francisco ñancupil rodríguez", "rosa camila gutiérrez figueroa"]
REC_RUTS = ["12.188.838-6", "17.947.574-K", "19.683.493-1", "21.038.164-3", "18.358.455-3"]
REC_DX = ["Colecistitis aguda litiásica", "Insuficiencia cardíaca", "Fractura de radio distal",
          "Infección urinaria baja", "Neumonía adquirida en la comunidad"]


def _rec_each():
    return enumerate(zip(REC_NAMES, REC_RUTS, REC_DX, strict=True))


def _rec_rows(fmt) -> str:
    return "entrega de turno · Sala 3\n" + "".join(fmt(i + 1, n, r, d) for i, (n, r, d) in _rec_each())


def _split(n: str) -> str:
    p = n.split()
    return " ".join(p[:2]) + "\n" + " ".join(p[2:])


REC_VARIANTS = {
    "coma": lambda: _rec_rows(lambda i, n, r, d: f"Cama {i}: {n}, RUT {r}. Dg: {d}.\n"),
    "sin RUT": lambda: _rec_rows(lambda i, n, r, d: f"Cama {i}: {n}. Dg: {d}.\n"),
    "sin separador": lambda: _rec_rows(lambda i, n, r, d: f"Cama {i} {n} RUT {r} Dg {d}\n"),
    "punto y coma": lambda: _rec_rows(lambda i, n, r, d: f"Cama {i}; {n}; RUT {r}; Dg: {d}\n"),
    "viñeta": lambda: _rec_rows(lambda i, n, r, d: f"- Cama {i}: {n}, RUT {r}. Dg: {d}.\n"),
    "numerada": lambda: _rec_rows(lambda i, n, r, d: f"{i}. Cama {i}: {n}, RUT {r}. Dg: {d}.\n"),
    "salto antes": lambda: _rec_rows(lambda i, n, r, d: f"Cama {i}:\n{n}, RUT {r}. Dg: {d}.\n"),
    "salto después": lambda: _rec_rows(lambda i, n, r, d: f"Cama {i}: {n}\nRUT {r}\nDg: {d}\n"),
    "nombre partido": lambda: _rec_rows(lambda i, n, r, d: f"Cama {i}: {_split(n)}, RUT {r}. Dg: {d}.\n"),
    "tabla": lambda: _rec_rows(lambda i, n, r, d: f"| Cama {i} | {n} | RUT {r} | {d} |\n"),
    "tabla con encabezado": lambda: "| Cama | Paciente | RUT | Diagnóstico |\n|---|---|---|---|\n" + "".join(
        f"| {i + 1} | {n} | {r} | {d} |\n" for i, (n, r, d) in _rec_each()),
    "tabulador": lambda: _rec_rows(lambda i, n, r, d: f"Cama {i}\t{n}\t{r}\t{d}\n"),
    "punto medio": lambda: _rec_rows(lambda i, n, r, d: f"Cama {i} · {n} · RUT {r} · Dg: {d}\n"),
    "unicode": lambda: _rec_rows(lambda i, n, r, d: f"Cama {i}：{n} — RUT {r} • Dg： {d}\n"),
    "espacio duro": lambda: _rec_rows(
        lambda i, n, r, d: f"Cama\u00a0{i}:\u00a0{n.replace(' ', chr(0xa0))},\u00a0RUT {r}. Dg: {d}.\n"),
    "una línea": lambda: "entrega de turno: " + " ".join(
        f"Cama {i + 1}: {n}, RUT {r}, Dg: {d}." for i, (n, r, d) in _rec_each()),
    "OCR": lambda: _rec_rows(
        lambda i, n, r, d: f"Carna {'l' if i == 1 else i}: {n.replace('m', 'rn')}, RUT {r}. Dg: {d}.\n"),
    "habitación": lambda: _rec_rows(lambda i, n, r, d: f"Hab. {200 + i}: {n}, RUT {r}. Dg: {d}.\n"),
    "paciente N": lambda: _rec_rows(lambda i, n, r, d: f"Paciente {i}: {n}, RUT {r}. Dg: {d}.\n"),
    "cubículo": lambda: _rec_rows(lambda i, n, r, d: f"Cubículo {i} — {n} — {d}\n"),
    "sin cama": lambda: _rec_rows(lambda i, n, r, d: f"{n}, RUT {r}. Dg: {d}.\n"),
    "sin cama ni RUT": lambda: _rec_rows(lambda i, n, r, d: f"{n} — {d}\n"),
    # revisión de Codex 22b61a4
    "edad antes del nombre": lambda: _rec_rows(lambda i, n, r, d: f"Cama {i}: 54 años, {n}. Dg: {d}\n"),
    "sexo y edad en tabla": lambda: _rec_rows(lambda i, n, r, d: f"Cama {i}: F 54 años | {n} | {d}\n"),
    "lista corta": lambda: "Entrega de turno\n" + "".join(f"{n} — {d}\n" for i, (n, r, d) in _rec_each() if i < 2),
    # revisión de Codex 94eaf79
    "edad y nombre con espacio": lambda: _rec_rows(lambda i, n, r, d: f"Cama {i}: 54 años {n}. Dg: {d}\n"),
    "sexo, edad y nombre": lambda: _rec_rows(lambda i, n, r, d: f"Cama {i}: M 54a {n} | {d}\n"),
    "nombre antes de la cama": lambda: _rec_rows(lambda i, n, r, d: f"{n} | Cama {i} | {d}\n"),
}


def _rec_leaked(text: str) -> bool:
    low = " ".join(text.lower().split())
    return any(n in low or n.replace("m", "rn") in low for n in REC_NAMES)


@pytest.mark.parametrize("variant", REC_VARIANTS)
def test_a_shift_handover_is_never_delivered_in_any_structure(variant, tmp_path, monkeypatch):
    """Procesar, exportar a TXT, Markdown, JSON, DOCX y PDF, releer, y copiar al portapapeles: ningún
    nombre sale. Región CL, sin NER, sin edición ni excepciones."""
    from api import Api

    source = REC_VARIANTS[variant]()
    api = Api()
    res = api.process_text(source, {"region": "CL"})
    text = res["result"]["text"]
    doc = {"id": res["item"]["id"], "name": "x", "text": text, "edited": False, "meta": res["result"]}
    for fmt in ["txt", "md", "json", "docx"]:
        target = tmp_path / f"turno-{len(fmt)}.{fmt}"
        out = api.export_document(target, doc, fmt, {})
        if out.get("ok"):
            parts, _, _ = file_guard.parts(fmt, target.read_bytes())
            assert not _rec_leaked("\n".join(t for _, t in parts)), (variant, fmt)
        else:
            assert out["error"] in ("privacy_check_failed", "privacy_review_required"), (variant, fmt, out)
            assert not target.exists()
    if importlib.util.find_spec("pypdfium2") and importlib.util.find_spec("reportlab") and _rec_leaked(text):
        # PDF: el mismo texto con fuga en un PDF (una línea por renglón) no se entrega
        lines = [ln.replace("：", ":") for ln in text.splitlines() if ln.strip()]
        assert file_guard.inspect("pdf", _pdf(lines), source=source).verdict != "pass", variant
    copied: list[str] = []
    monkeypatch.setitem(sys.modules, "pyperclip", types.SimpleNamespace(copy=copied.append))
    out = api.copy_to_clipboard(text, {"document": {"id": doc["id"]}})  # como la interfaz
    assert not (out.get("ok") and _rec_leaked("\n".join(copied))), variant


def test_shift_records_without_names_and_clinical_prose_do_not_alert():
    """Control de falsas alarmas de la regla por estructura."""
    clean = """Indicación: Amoxicilina 500 mg cada 8 horas. Nota: Escala de Barthel 85. Cama 39.
Acompaña su esposo [X].
Cama 2: libre.
Hab. 204: [PACIENTE_1], RUT [RUN_CL_1]. Dg: Neumonía adquirida en la comunidad.
| 1 | [PACIENTE_2] | [RUN_CL_2] | Fractura de cadera |
Paciente 3: Insuficiencia cardíaca descompensada, en tratamiento.
Cubículo 4 — libre
Cama 5: 54 años, [PACIENTE_3]. Dg: Asma bronquial.
Cama 6: F 61 años | [PACIENTE_4] | Fractura de cadera
Cama 7: 54 años [PACIENTE_5]. Dg: Asma.
Cama 8: M 54a [PACIENTE_6] | Fractura de cadera
[PACIENTE_7] | Cama 9 | Neumonía grave
Dolor abdominal. Cama 10: [PACIENTE_8].
Cama 11: 54 años libre
Control - Cama 12 - Asma
Validado por | Camila Soto
Control de signos vitales — cada 4 horas
Dolor abdominal — Colecistitis aguda
Fiebre persistente — Neumonía grave
"""
    found = [f for f in guard.scan(clean) if f.rule.startswith("record")]
    assert not found, [(f.rule, clean[f.start:f.end]) for f in found]


@pytest.mark.parametrize("code", [None, "J18.9", "I50.0", "E11", "(K81.0)", "CIE-10 S52.5", "Barthel 85",
                                  "J18.9 | I10 | E11.9 | N18.3", "J18.9 | I10 | E11.9 | N18.3 | Z99.2 | Barthel 40"])
@pytest.mark.parametrize("order", ["".join(p) for p in itertools.permutations("CNDE")])
def test_a_shift_handover_is_blocked_in_any_column_order(order, code, tmp_path):
    """Revisión de Codex 4b70ee3: las 24 permutaciones de cama (C), nombre (N), diagnóstico (D) y
    edad (E) separadas por « | ». Ningún nombre llega a TXT, Markdown, JSON, DOCX ni a la copia."""
    from api import Api

    # revisión de Codex 2b7dac9: también con el diagnóstico codificado (CIE-10) u otros campos
    cell = {"C": "Cama {i}", "N": "{n}", "D": code or "{d}", "E": "54 años"}
    source = _rec_rows(lambda i, n, r, d: " | ".join(cell[k] for k in order).format(i=i, n=n, d=d) + "\n")
    api = Api()
    res = api.process_text(source, {"region": "CL"})
    text = res["result"]["text"]
    doc = {"id": res["item"]["id"], "name": "x", "text": text, "edited": False, "meta": res["result"]}
    for fmt in ["txt", "md", "json", "docx"]:
        target = tmp_path / f"turno.{fmt}"
        out = api.export_document(target, doc, fmt, {})
        if out.get("ok"):
            parts, _, _ = file_guard.parts(fmt, target.read_bytes())
            assert not _rec_leaked("\n".join(t for _, t in parts)), (order, fmt)
    out = api.copy_to_clipboard(text, {"document": {"id": doc["id"]}})
    assert not (out.get("ok") and _rec_leaked(text)), order


def test_diagnoses_before_a_field_that_is_not_a_name_do_not_alert():
    clean = """Cama 3: Neumonía adquirida, en tratamiento.
Cama 4 | Fractura de cadera | control radiográfico
Cama 5 | Asma | paciente estable
Cama 6 | Colecistitis aguda | [PACIENTE_1] | 54 años
Cama 7: Infección urinaria, sin cambios
Cama 8 | Neumonía grave | Insuficiencia cardíaca | hemodinamia estable
Cama 9 | Asma | control en policlínico
Médico tratante: Dr. Andrés Valenzuela Ortiz RUT: 9.876.543-2
Enfermera: Sra. Rosa Pérez | Turno noche
Cama 10 | J18.9 | control radiográfico
Cama 11 | I50.0 | 54 años | [PACIENTE_9]
Cama 12 | K81.0 | Barthel 85 | sin cambios
Cama 13: [PACIENTE_10], RUT [RUN_CL_10]. Dg: J18.9. Plan: control mañana.
Cama 14 | J18.9 | Dr. Andrés Valenzuela
Cama 15 | J18.9 | I10 | E11.9 | N18.3 | 54 años | [PACIENTE_11]
Cama 16 | J18.9 | I10 | E11.9 | N18.3 | Barthel 40 | sin cambios
"""
    found = [f for f in guard.scan(clean) if f.rule.startswith("record")]
    assert not found, [(f.rule, clean[f.start:f.end]) for f in found]


@pytest.mark.parametrize("line", [
    "epicrisis pcte - renata martínez carrasco r.u.t.= 12.188.838-6",
    "epicrisis paciente - sebastián vásquez martínez cédula= 17.947.574-K",
    "epicrisis pcte - ignacio paula rodriguez figueroa c.i. - 19.683.493-1",
])
def test_a_label_field_before_the_name_does_not_hide_it(line):
    """fuzz-04185, -09940, -08795: «epicrisis pcte» es la etiqueta; el nombre va en el campo siguiente."""
    found = [f for f in guard.scan(line) if f.rule == "record_name"]
    assert found and guard.verdict(guard.scan(line)) == "block"


@pytest.mark.parametrize("line", [
    "Laboratorio Clínico · Paciente: Isabel Soto Núñez· RUT 11242838-0",
    "Laboratorio Clínico · Paciente: Carmen Isabel Soto Espinoza·RUT 19.551.539-5",
    "Paciente: Isabel Soto Núñez•RUT 11242838-0",
    "Paciente: Isabel Soto Núñez|Ficha 123456",
])
def test_a_sign_glued_to_the_surname_by_ocr_does_not_leave_it_visible(api, line):
    """Revisión de Codex 4f6731d (RapidOCR 200 ppp): «Núñez·» quedaba tras [PACIENTE_1]."""
    out = api.process_text(line, {"region": "CL"})["result"]["text"]
    assert "Núñez" not in out and "Espinoza" not in out and "Soto" not in out
    assert "[PACIENTE_1]" in out


@pytest.mark.parametrize("text", [
    "[PACIENTE_1] Núñez· RUT [RUN_CL_1]",
    "[PACIENTE_1] Espinoza · RUT 19.551.539-5",
    "[PACIENTE_1] Soto Espinoza, C.I. [RUN_CL_1]",
    "[PATIENT_1] Smith | DNI [ID_1]",
])
def test_the_rest_of_a_name_between_a_marker_and_an_identifier_blocks(text):
    found = [f for f in guard.scan(text) if f.rule == "marker_residue"]
    assert found and guard.verdict(guard.scan(text)) == "block"


@pytest.mark.parametrize("text", [
    "[PACIENTE_1] · RUT [RUN_CL_1]", "[PACIENTE_1], RUT [RUN_CL_1]", "[PACIENTE_1] Paciente RUT [RUN_CL_1]",
    "[PROFESIONAL_1] Cirugía RUT [RUN_CL_2]", "[PACIENTE_1] Rutina de control", "[PACIENTE_1] Ingresa. RUT [RUN_CL_1]",
])
def test_a_marker_followed_by_a_sign_or_a_common_word_does_not_alert(text):
    assert not [f for f in guard.scan(text) if f.rule == "marker_residue"]



# --------------------------------------------------------------------------- revisión de Claude sobre f4e6f21

@pytest.mark.parametrize("text,value", [
    ("- **Domicilio:** Los Olmos 1623, La Florida\n", "Los Olmos 1623, La Florida"),
    ("**Domicilio**: Los Olmos 1623\n", "Los Olmos 1623"),
    ("- **Nombre:** Juan Pérez Soto\n", "Juan Pérez Soto"),
    ("Domicilio: Los Aromos 1234 Comuna: Ñuñoa\n", "Los Aromos 1234"),
    ("Nombre: Juan Pérez Fecha de nacimiento: 12/03/1970\n", "Juan Pérez"),
    ("- **DOMICILIO:** AV.\n\n## PEDRO DE VALDIVIA 2552, BLOCK 1, PUENTE ALTO\n",
     "PEDRO DE VALDIVIA 2552, BLOCK 1, PUENTE ALTO"),
])
def test_labeled_values_in_markdown_next_fields_and_split_addresses_are_found(text, value):
    found = [text[f.start:f.end] for f in guard.scan(text) if f.rule.startswith("label:")]
    assert value in found and guard.verdict(guard.scan(text)) == "block"


@pytest.mark.parametrize("text", [
    "- **Diagnóstico:** Neumonía\n", "- **Domicilio:** [DIRECCION_1]\n", "- **Domicilio:** AV.\n\n## [DIRECCION_1]\n",
    "- **Paciente:** [PACIENTE_1]\n- **Edad:** 54 años\n", "## Signos Vitales\n", "Plan Terapéutico: reposo\n",
    "Domicilio: Av.\n\n## INDICACIONES\n",
])
def test_markdown_fields_without_data_and_clinical_headings_do_not_alert(text):
    assert guard.scan(text) == []


def test_a_split_address_after_av_is_never_delivered(api, tmp_path):
    """fuzz-01234: «DOMICILIO : AV.» y el resto de la dirección en la línea siguiente."""
    source = ("RECETA MÉDICA\nPACIENTE:\tGASPAR SILVA OKONKWO\nEdad: 54 años\n"
              "Rp: Atorvastatina 20 mg en la noche\nDOMICILIO : AV.\nPEDRO DE VALDIVIA 2552, BLOCK 1, PUENTE ALTO\n"
              "Control con Dr. Ignacio Morales.\n")
    res = api.process_text(source, {"region": "CL"})
    text = res["result"]["text"]
    assert "VALDIVIA" not in text and "Atorvastatina 20 mg" in text
    doc = {"id": res["item"]["id"], "name": "x", "text": text, "edited": False, "meta": res["result"]}
    for fmt in ("txt", "md", "json", "docx"):
        target = tmp_path / f"receta.{fmt}"
        if api.export_document(target, doc, fmt, {}).get("ok"):
            body = "\n".join(t for _, t in file_guard.parts(fmt, target.read_bytes())[0])
            assert "VALDIVIA" not in body, fmt
    # la salida anterior (dirección visible bajo un encabezado) se detiene en la segunda capa
    leaked = text.replace("[DIRECCION_1]", "PEDRO DE VALDIVIA 2552, BLOCK 1, PUENTE ALTO")
    assert guard.verdict(guard.scan(leaked, source)) == "block"


def test_short_surnames_of_the_original_are_searched_in_the_output():
    source = "Paciente: Ana Paz Gil\nDiagnóstico: Neumonía\n"
    assert any(f.rule == "source_name" for f in guard.scan("Control con Gil mañana.", source))
    assert not any(f.rule == "source_name" for f in guard.scan("Control con [PACIENTE_1] mañana.", source))


def test_without_a_system_clipboard_pyperclip_lets_the_interface_copy(api, monkeypatch):
    import sys
    import types

    def broken(_text):
        raise RuntimeError("sin xclip")

    monkeypatch.setitem(sys.modules, "pyperclip", types.SimpleNamespace(copy=broken))
    assert api.copy_to_clipboard("Paciente: [PACIENTE_1]") == {"ok": True, "approved": True, "copied": False}
    assert not api.copy_to_clipboard("RUT: 13.775.513-0")["ok"]  # control: el bloqueo se mantiene


# --------------------------------------------------------------------------- revisión de Codex 9291a09

ADDRESS_SPLIT = {
    "blank_line": ("DOMICILIO : AV.\n\nBRASIL 1234\nDiagnóstico: HTA", "BRASIL 1234"),
    "street_cut": ("DOMICILIO : AV. PEDRO\nDE VALDIVIA 2552, BLOCK 1, PUENTE ALTO\nDiagnóstico: HTA", "VALDIVIA 2552"),
}
CLINICAL_AFTER_ADDRESS = ["Diagnóstico: Neumonía", "Glucosa 92 mg/dL", "PA 120/80 mmHg",
                          "Atorvastatina 20 mg en la noche"]


@pytest.mark.parametrize("case", sorted(ADDRESS_SPLIT))
def test_a_split_address_is_never_delivered_in_any_format(api, tmp_path, case):
    source, leak = ADDRESS_SPLIT[case]
    res = api.process_text(source, {"region": "CL"})
    text = res["result"]["text"]
    assert leak not in text and "HTA" in text
    doc = {"id": res["item"]["id"], "name": "x", "text": text, "edited": False, "meta": res["result"]}
    for fmt in ("txt", "md", "json", "docx"):
        target = tmp_path / f"a.{fmt}"
        if api.export_document(target, doc, fmt, {}).get("ok"):
            assert leak not in "\n".join(t for _, t in file_guard.parts(fmt, target.read_bytes())[0]), fmt
    # la segunda capa detiene la salida anterior (el resto de la dirección visible)
    old = {"blank_line": "- **DOMICILIO:** AV.\n\n## BRASIL 1234\n\n- **Diagnóstico:** HTA\n",
           "street_cut": "- **DOMICILIO:** [DIRECCION_1]\n\n## DE VALDIVIA 2552, BLOCK 1, PUENTE ALTO\n"}[case]
    assert guard.verdict(guard.scan(old)) == "block"


@pytest.mark.parametrize("line", CLINICAL_AFTER_ADDRESS)
def test_clinical_data_after_an_incomplete_address_is_kept(api, line):
    text = api.process_text(f"DOMICILIO : AV.\n{line}", {"region": "CL"})["result"]["text"]
    kept = line.split(": ")[-1]
    assert kept in text and "[DIRECCION" not in text
    assert guard.verdict(guard.scan(text)) == "pass"


def test_an_address_continuation_without_a_number_is_reviewed():
    assert guard.verdict(guard.scan("- **DOMICILIO:** AV.\n\n## PEDRO DE VALDIVIA\n")) == "review"
    assert guard.verdict(guard.scan("- **Domicilio:** [DIRECCION_1]\n\n## INDICACIONES\n")) == "pass"


# --------------------------------------------------------------------------- DOCX releído igual que TXT

# Salidas con una fuga que la segunda capa detiene en TXT (casos de fuzz-03840, -04720 y -06260).
SPLIT_LEAKS = [
    "- **Dirección:** [DIRECCION_1]\n- **Fono:** (2)\n\n2108 9629\n\n- **Correo:** [EMAIL_1]\n",
    "- **Direccion:** Av.\n\n## [DIRECCION_1]\n\n- **Telefono:** 9\n\n9749 2684\n\n- **Correo:** [EMAIL_1]\n",
    "- **DOMICILIO:** AV.\n\n## BRASIL 1234\n\n- **Diagnóstico:** HTA\n",
]


@pytest.mark.parametrize("text", SPLIT_LEAKS)
def test_a_leak_split_across_lines_is_stopped_in_every_format(text):
    expected = file_guard.inspect("txt", text.encode()).verdict
    assert expected == "block"
    for fmt in ("md", "json", "docx"):
        assert file_guard.inspect(fmt, export_bytes(fmt, text)).verdict == expected, fmt


def test_docx_text_keeps_the_words_of_each_paragraph_without_tag_gaps():
    parts = file_guard.parts("docx", export_bytes("docx", "- **Fono:** (2)\n\n2108 9629\n"))[0]
    assert "Fono: (2)\n2108 9629" in "".join(t for w, t in parts if w == "text")


# --------------------------------------------------------------------------- texto tal como se ve

ZW = "\u200b"
INVISIBLE_LEAKS = [
    f"Se adjuntan antecedentes de Ju{ZW}an Pé{ZW}rez Soto, RUT [RUN_CL_1].",
    f"- **RUT:** [ID_1]{ZW}45.678-5",
    "- **Correo:** juan\u2060[EMAIL_1]",
    "- **Paciente:** Mar\u00adía Gonzá\u00adlez",
    "- **Paciente:** Jose\u0301 Nu\u0301n\u0303ez",
    "Paciente: Rosa Muñoz, RUT: １２.３４５.６７８-５",
]


@pytest.mark.parametrize("text", INVISIBLE_LEAKS)
def test_invisible_characters_do_not_hide_a_leak_from_the_second_layer(text):
    found = guard.scan(text)
    assert guard.verdict(found) == "block"
    for f in found:  # las posiciones se refieren al texto recibido
        assert 0 <= f.start <= f.end <= len(text)


def test_invisible_positions_point_to_the_received_text():
    text = f"Paciente: Ju{ZW}an Pé{ZW}rez Soto"
    f = next(f for f in guard.scan(text) if f.category == "NAME")
    assert text[f.start:f.end].replace(ZW, "") == "Juan Pérez Soto"


def test_invisible_characters_alone_do_not_raise_alerts():
    clean = "- **Paciente:** [PACIENTE_1]\n- **Diagnóstico:** Neumonía\nPA 120/80 mmHg"
    for noisy in (clean.replace(" ", f" {ZW}"), "\ufeff" + clean, clean.replace("Neumonía", "Neumo\u00adnía")):
        assert guard.verdict(guard.scan(noisy)) == guard.verdict(guard.scan(clean)) == "pass"


@pytest.mark.parametrize("text,expected", [
    ("12.3[RUN_CL_1]", "review"), ("12.345[RUN_CL_1]", "block"), ("[PACIENTE_1]ez", "block"),
    ("[TELEFONO_1]-877l", "review"),
    ("RUT[RUN_CL_1]", "pass"), ("N°[N_FICHA_1]", "pass"), ("**[PACIENTE_1]**, [FECHA_1].", "pass"),
    ("[DIRECCION_1]-[DIRECCION_2]", "pass"),
])
def test_residue_glued_to_a_marker(text, expected):
    assert guard.verdict(guard.scan(text)) == expected


# --------------------------------------------------------------------------- letras latinas fuera del español

LATIN_LEAKS = [
    "Se adjuntan antecedentes de João Conceição, RUT [RUN_CL_1].",
    "Derivo a Marián Žáková por dolor torácico.",
    "Cama 3: Łukasz Wiśniewski, RUT [RUN_CL_1]. Dg: Neumonía.",
    "- **Paciente:** Nguyễn Văn An",
    "El Sr. Wiśniewski evoluciona bien.",
]


@pytest.mark.parametrize("text", LATIN_LEAKS)
def test_names_with_other_latin_letters_are_stopped(text):
    assert guard.verdict(guard.scan(text)) == "block"


def test_eponyms_with_other_latin_letters_pass():
    for text in ("Reflejo de Babiński positivo a derecha.", "Síndrome de Sjögren en control."):
        assert guard.verdict(guard.scan(text)) == "pass", text


# --------------------------------------------------------------------------- domicilios partidos (Codex 1cbe184)

SPLIT_ADDRESSES = [
    ("AV.\nBrasil 1234/5", "1234/5"),
    ("AV.\nColón 1234-B", "1234-B"),
    ("AV.\n21 de Mayo 987", "Mayo 987"),
    ("AV.\nLos Aromos 1234\nDepto 503, Providencia", "Depto 503"),
    ("Los Aromos 1234\nDepto 503, Providencia", "Depto 503"),
    ("AV.\nLos Aromos\n2345, Depto 601, Providencia", "2345"),
    ("AV.\nLos Aromos\n2345, Providencia", "2345"),
    ("AV.\nLos Aromos\n2345 Providencia", "2345"),
    ("AV.\nLos Aromos\nN° 2345, Providencia", "2345"),
    ("AV.\nLos Aromos\n2345 - Providencia", "2345"),
    ("AV.\nLos Aromos\n2345, Providencia Hb=13.2", "Providencia"),
]
SPLIT_CLINICAL = [
    ("AV.\nLos Aromos\n2 comprimidos cada 8 horas", "2 comprimidos"),
    ("AV.\nLos Aromos\n38,5 °C axilar", "38,5 °C"),
    ("AV.\nLos Aromos\n120/80 mmHg", "120/80"),
    ("AV.\nLos Aromos\n2345, Providencia Hb=13.2", "Hb=13.2"),
    ("AV.\nDiagnóstico: Neumonía", "Neumonía"),
    ("AV.\nAtorvastatina 20 mg en la noche", "Atorvastatina 20 mg"),
    ("AV.\nPA 120/80 mmHg", "120/80"),
    ("AV.\nGlucosa 92 mg/dL", "Glucosa 92"),
]


@pytest.mark.parametrize("fragment,token", SPLIT_ADDRESSES)
def test_a_split_address_is_hidden_by_the_first_layer(fragment, token):
    out = anonymize_document(load_text("DOMICILIO : " + fragment, "x.txt"), {"region": "CL"})["text"]
    assert token.casefold() not in out.casefold(), out


@pytest.mark.parametrize("fragment,token", SPLIT_ADDRESSES)
def test_a_split_address_left_visible_is_stopped_by_the_second_layer(fragment, token):
    # control: la segunda capa sola, sobre el texto sin censurar de la línea siguiente
    text = "- **DOMICILIO:** " + fragment.replace("Los Aromos 1234\n", "[DIRECCION_1]\n", 1) \
        .replace("Los Aromos\n", "[DIRECCION_1]\n", 1)
    assert token in text
    assert guard.verdict(guard.scan(text)) == "block", text


@pytest.mark.parametrize("fragment,token", SPLIT_CLINICAL)
def test_clinical_values_after_a_street_prefix_are_kept(fragment, token):
    out = anonymize_document(load_text("DOMICILIO : " + fragment, "x.txt"), {"region": "CL"})["text"]
    assert token in out, out
    assert guard.verdict(guard.scan(out)) == "pass", out


def test_a_street_with_a_common_name_and_a_bare_number_is_sent_to_review():
    assert guard.verdict(guard.scan("- **DOMICILIO:** AV.\n\nColón 1234")) == "review"
    assert guard.verdict(guard.scan("- **DOMICILIO:** AV.\n\n21 de Mayo 2024")) != "block"


@pytest.mark.parametrize("text", ["El Sr.\nWanjiru Kamau evoluciona bien.", "El Sr. \nWanjiru Kamau evoluciona bien.",
                                  "Sr. Wanjiru Kamau evoluciona bien."])
def test_an_honorific_before_a_line_break_still_marks_a_person(text):
    assert guard.verdict(guard.scan(text)) == "block"


def test_a_bare_house_number_below_the_street_is_never_delivered():
    # la primera capa no busca números sueltos (se perderían valores clínicos iguales): la segunda bloquea
    out = anonymize_document(load_text("DOMICILIO : AV.\nLos Aromos\n2345", "x.txt"), {"region": "CL"})["text"]
    assert "Aromos" not in out
    assert guard.verdict(guard.scan(out)) == "block", out


# El resto de la misma línea tras un hueco, una tabulación, «|», «;» o « - » (revisión de Codex 8bb6657).
SAME_LINE_PARTS = [
    ("    Interior=403", "403"), ("    Depto 503", "503"), ("\tCP 7500000", "7500000"), ("    Piso 4", "Piso 4"),
    ("  |  Depto 12", "Depto 12"), (" ; Block 3", "Block 3"), ("    Código postal=7500000", "7500000"),
    ("    Unidad=905", "905"), ("    Interior 403", "403"), ("    Of. 1203", "1203"), (" - Depto 12", "Depto 12"),
    ("    Torre B", "Torre B"), ("    Casa 14", "Casa 14"), ("    C.P. 7500000", "7500000"),
    ("    Código postal 7500000", "7500000"), ("    Depto 12    Providencia", "Providencia"),
]
SAME_LINE_CLINICAL = ["    Hb=13.2", "    PA 120/80 mmHg", "    Glucosa 92 mg/dL", "    Control en 3 días",
                      "    HTA", "    Sin Alergias", "    Na+=139", "    T° 37,2", "    Metformina 850 mg",
                      "    Cama 4", "    Piso pélvico", "    Int. Quirúrgica"]


def _same_line(tail: str) -> str:
    return "Nombre: Ana Pérez\nDomicilio: Los Aromos 2345" + tail + "\nPA 120/80 mmHg\nDiagnóstico: HTA"


@pytest.mark.parametrize("tail,token", SAME_LINE_PARTS)
def test_the_rest_of_the_address_line_is_hidden_by_the_first_layer(tail, token):
    out = anonymize_document(load_text(_same_line(tail), "x.txt"), {"region": "CL"})["text"]
    assert token not in out, out
    assert "PA 120/80 mmHg" in out and "HTA" in out


@pytest.mark.parametrize("tail,token", [p for p in SAME_LINE_PARTS if "Providencia" not in p[1]])
def test_the_rest_of_the_address_line_left_visible_is_stopped_by_the_second_layer(tail, token):
    # control: la salida con sólo la calle oculta
    text = "Domicilio: [DIRECCION_1]" + tail + "\nPA 120/80 mmHg"
    assert token in text
    assert guard.verdict(guard.scan(text)) == "block", text


def test_a_commune_left_on_the_address_line_is_sent_to_review():
    assert guard.verdict(guard.scan("Domicilio: [DIRECCION_1]    Providencia\nPA 120/80 mmHg")) == "review"
    assert guard.verdict(guard.scan("Domicilio: [DIRECCION_1] | Depto 12 | Providencia")) == "block"


@pytest.mark.parametrize("tail", SAME_LINE_CLINICAL)
def test_clinical_values_on_the_address_line_are_kept(tail):
    out = anonymize_document(load_text(_same_line(tail), "x.txt"), {"region": "CL"})["text"]
    assert tail.strip() in out, out
    assert guard.verdict(guard.scan("Domicilio: [DIRECCION_1]" + tail)) == "pass"
