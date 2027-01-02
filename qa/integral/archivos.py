"""QA Linux. Desde el checkout bajo prueba, PYTHONPATH=backend:scripts python archivos.py."""
import base64
import io
import json
import os
import subprocess
import tempfile
import time
import zipfile
from pathlib import Path

import appdata
import docx
from api import Api
from PIL import Image, ImageDraw, ImageFont
from reportlab.pdfgen.canvas import Canvas

NAME = "Paciente: Celia Robledo"
CONTROL = "Glucosa 109 mg/dL"
TOKENS = "Robledo Zacarias Centinela CabeceraX OcultoX NotaX PieX ArchivoX".split()


def source(kind):
    out = io.BytesIO()
    if kind == "docx":
        doc = docx.Document()
        doc.core_properties.author = "Centinela"
        doc.sections[0].header.paragraphs[0].text = "CabeceraX"
        doc.sections[0].footer.paragraphs[0].text = "PieX"
        doc.add_paragraph(NAME)
        doc.add_comment(doc.add_paragraph(CONTROL).runs[0], text="NotaX", author="Centinela")
        doc.add_paragraph().add_run("OcultoX").font.hidden = True
        doc.save(out)
    else:
        c = Canvas(out)
        c.setAuthor("Centinela")
        c.textAnnotation("NotaX", Rect=[400, 710, 420, 730])
        for i, line in enumerate([NAME, CONTROL, "Informe de laboratorio de control y seguimiento"]):
            c.drawString(55, 750 - 30*i, line)
        if kind == "mixed":
            im = Image.new("RGB", (940, 95), "white")
            font = ImageFont.truetype("DejaVuSans.ttf", 54)
            ImageDraw.Draw(im).text((10, 5), "Paciente: Nora Zacarias", "black", font)
            c.drawInlineImage(im, 55, 480, 470, 47.5)
        c.save()
    return out.getvalue()


def read(path):
    data = path.read_bytes()
    if path.suffix == ".docx":
        with zipfile.ZipFile(path) as z:
            return b" ".join(z.read(n) for n in z.namelist()).decode(errors="ignore")
    if path.suffix != ".pdf":
        return data.decode()
    args = ["/usr/bin/pdftoppm", "-r", "180", "-singlefile", "-png", path]
    png = subprocess.check_output(args, timeout=30)
    ocr = subprocess.check_output(["tesseract", "stdin", "stdout", "--psm", "6"],
                                  input=png, timeout=30)
    return (data + b" " + subprocess.check_output(["pdftotext", path, "-"]) + ocr).decode(errors="ignore")


def check(api, root, kind):
    opts = {"region": "CL", "ocr_mode": "auto", "pdf_dpi": 150, "max_workers": 1}
    ext = "docx" if kind == "docx" else "pdf"
    item = {"name": "ArchivoX."+ext, "data": base64.b64encode(source(kind)).decode()}
    job = api.start_batch([item], opts)
    start = time.monotonic()
    while not (s := api.get_job(job["job_id"]))["done"]:
        if time.monotonic() - start > 100:
            raise TimeoutError(kind)
        time.sleep(.05)
    uid = s["items"][0]["id"]
    if uid not in s["results"]:
        print(kind, s["items"][0])
        return
    meta = s["results"][uid]
    doc = dict(id=uid, text=meta["text"], meta=meta, edited=False)
    for mode in ["txt", "md", "json", "docx"] + ([] if ext == "docx" else ["original", "rebuilt"]):
        fmt = "pdf" if mode in ("original", "rebuilt") else mode
        target = root / f"{kind}_{mode}.{fmt}"
        r = api.export_document(target, doc, fmt, dict(opts, pdf_mode=mode))
        assert target.exists() == bool(r["ok"])
        text = read(target) if target.exists() else ""
        print(json.dumps([kind, mode, r.get("error", "written"),
                          [t for t in TOKENS if t.lower() in text.lower()],
                          CONTROL.lower() in text.lower()]), flush=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        os.environ[appdata.ENV_DATA_DIR] = tmp
        api = Api()
        try:
            for kind in ("docx", "pdf", "mixed"):
                check(api, Path(tmp), kind)
        finally:
            api.shutdown()
        print("Restos tras cerrar", [p.suffix for p in Path(tmp).rglob("*") if p.is_file()
                                     and not p.name.startswith(("docx_", "pdf_", "mixed_"))])
