"""Escaneos degradados del corpus sintético: ¿algún dato anotado sobrevive tras OCR + anonimización?

Para cada caso, dibuja cada página como imagen (sin capa de texto), la degrada (baja resolución,
inclinación, ruido, bajo contraste o todo junto), la guarda como PDF escaneado y la procesa como
la aplicación: OCR -> anonimización -> PDF reconstruido. Mide, por degradación:
- fugas de detección: un dato anotado sigue en el texto intermedio (lo que decidió el detector),
- fugas exportadas: el dato aparece en el PDF entregado, releído con PDFium; si el control final
  bloquea la exportación no hay archivo y el caso cuenta como bloqueado, no como fuga,
- fugas aproximadas: una palabra del texto está a distancia de edición 1 de un nombre o
  apellido anotado (el OCR lo leyó mal en un lugar y bien en otro),
- páginas sin texto leído (el PDF reconstruido muestra el aviso; nunca la imagen).

Todos los datos son inventados. Uso:
    python scripts/eval_ocr_degraded.py [--engine tesseract|rapidocr] [-n 8] [--json salida.json]
"""

from __future__ import annotations

import argparse
import io
import json
import random
import re
import sys
import time
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "backend"))
sys.path.insert(0, str(ROOT / "scripts"))

from eval_corpus import _strip, present  # noqa: E402
from synth_corpus import corpus  # noqa: E402

FONT = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"
DEGRADATIONS = ["limpio", "baja_resolucion", "inclinado", "ruido", "bajo_contraste", "todo"]


def render_page(text: str, degradation: str, seed: int):
    from PIL import Image, ImageDraw, ImageFilter, ImageFont

    rng = random.Random(seed)
    scale = 2  # 144 ppp de trabajo (A4 = 1190 x 1684)
    img = Image.new("L", (595 * scale, 842 * scale), 255)
    draw = ImageDraw.Draw(img)
    font = ImageFont.truetype(FONT, 11 * scale)
    y = 50 * scale
    for line in text.split("\n"):
        draw.text((50 * scale, y), line, fill=0, font=font)
        y += 16 * scale
    if degradation in ("baja_resolucion", "todo"):
        small = img.resize((img.width * 100 // 288, img.height * 100 // 288), Image.BILINEAR)  # ~50 ppp
        img = small.resize(img.size, Image.BILINEAR)
    if degradation in ("inclinado", "todo"):
        img = img.rotate(rng.choice([-3, -2, 2, 3]), resample=Image.BICUBIC, expand=False, fillcolor=255)
    if degradation in ("ruido", "todo"):
        px = img.load()
        for _ in range(img.width * img.height // 25):
            x, yy = rng.randrange(img.width), rng.randrange(img.height)
            px[x, yy] = rng.choice((0, 90, 180, 255))
        img = img.filter(ImageFilter.GaussianBlur(0.6))
    if degradation in ("bajo_contraste", "todo"):
        img = img.point(lambda v: 150 + v * 90 // 255)  # tinta gris claro sobre fondo gris
    return img.convert("RGB")


def scanned_pdf(pages: list[str], degradation: str, seed: int) -> bytes:
    images = [render_page(t, degradation, seed + i) for i, t in enumerate(pages)]
    buf = io.BytesIO()
    images[0].save(buf, "PDF", resolution=144, save_all=True, append_images=images[1:])
    return buf.getvalue()


def _edit1(a: str, b: str) -> bool:
    if a == b or abs(len(a) - len(b)) > 1:
        return False
    if len(a) == len(b):
        return sum(x != y for x, y in zip(a, b, strict=True)) == 1
    if len(a) > len(b):
        a, b = b, a
    return any(a == b[:i] + b[i + 1:] for i in range(len(b)))


def near_leaks(case: dict[str, Any], text: str) -> list[str]:
    """Nombres/apellidos anotados (>= 5 letras) que quedan visibles sueltos: exactos o con un error de OCR.

    Las palabras se separan en cualquier signo («Núñez·», «Núñez|RUT»): un signo pegado no debe
    contar como el error de OCR que separa el apellido de la palabra anotada (revisión de Codex).
    """
    words = set(re.findall(r"[a-z0-9]+", _strip(text)))
    found = []
    for item in case["pii"]:
        if item["category"] not in ("PATIENT", "PERSON"):
            continue
        for token in _strip(item["value"]).split():
            if len(token) >= 5 and (token in words or any(_edit1(token, w) for w in words)):
                found.append(item["category"])
    return found


def pdf_text(data: bytes) -> str:
    """Texto del PDF entregado, releído con PDFium (lo que vería quien lo reciba)."""
    import pypdfium2 as pdfium

    pdf = pdfium.PdfDocument(data)
    try:
        return "\n".join(page.get_textpage().get_text_range() for page in pdf)
    finally:
        pdf.close()


def evaluate_case(case: dict[str, Any], data: bytes, engine: str) -> dict[str, Any]:
    """Un caso: fugas en la detección (texto intermedio) y en el PDF exportado, por separado.

    Si el control final bloquea la exportación no se entrega archivo: el caso cuenta como
    bloqueado y no suma fugas exportadas (sí cuenta lo que la detección dejó pasar).
    """
    from anonymizer import file_guard, load_bytes
    from anonymizer.pipeline import anonymize_with_redactor
    from anonymizer.rebuild_pdf import PrivacyCheckError, rebuild_pdf

    doc = load_bytes(f"{case['id']}.pdf", data, ocr_mode="auto", ocr_engine=engine)
    result, redactor = anonymize_with_redactor(doc, {"region": "CL"})
    out: dict[str, Any] = {"pages_without_text": 0, "blocked": False, "ocr_pages": sum(p.ocr for p in doc.pages),
                           "detection_leaks": [], "export_leaks": [], "near_detection": 0, "near_export": 0,
                           "guard_blocked": False, "delivered_leaks": []}
    exported = None
    try:
        pdf, report = rebuild_pdf([doc], result, redactor)
        exported = pdf_text(pdf)
        out["pages_without_text"] = len(report.get("pages_without_text") or [])
        # Segunda capa (independiente): si bloquea, el archivo no se entrega.
        out["guard_blocked"] = file_guard.inspect("pdf", pdf, source=doc.full_text()).verdict == "block"
    except PrivacyCheckError:
        out["blocked"] = True
    for item in case["pii"]:
        if present(item["value"], item["category"], result["text"]):
            out["detection_leaks"].append(item["category"])
        if exported is not None and present(item["value"], item["category"], exported):
            out["export_leaks"].append(item["category"])
    if not out["guard_blocked"]:
        out["delivered_leaks"] = list(out["export_leaks"])
    out["near_detection"] = len(near_leaks(case, result["text"]))
    out["near_export"] = len(near_leaks(case, exported)) if exported is not None else 0
    return out


def evaluate(engine: str, n: int) -> dict[str, Any]:
    cases = corpus(n)
    out: dict[str, Any] = {"engine": engine, "cases": len(cases), "by_degradation": {}}
    for degradation in DEGRADATIONS:
        stats: dict[str, Any] = {"pages": 0, "pages_without_text": 0, "ocr_pages": 0, "values": 0,
                                 "detection_leaks": 0, "export_leaks": 0, "near_detection": 0,
                                 "near_export": 0, "blocked": 0, "guard_blocked": 0, "guard_blocked_clean": 0,
                                 "delivered_leaks": 0, "seconds": 0.0, "leaks": []}
        for k, case in enumerate(cases):
            data = scanned_pdf(case["pages"], degradation, 1000 + k)
            start = time.perf_counter()
            r = evaluate_case(case, data, engine)
            stats["seconds"] += time.perf_counter() - start
            stats["pages"] += len(case["pages"])
            stats["values"] += len(case["pii"])
            stats["blocked"] += r["blocked"]
            for key in ("pages_without_text", "ocr_pages", "near_detection", "near_export"):
                stats[key] += r[key]
            stats["detection_leaks"] += len(r["detection_leaks"])
            stats["export_leaks"] += len(r["export_leaks"])
            stats["guard_blocked"] += r["guard_blocked"]
            # bloqueo de un documento sin fugas exportadas: rechazo innecesario (falso positivo)
            stats["guard_blocked_clean"] += r["guard_blocked"] and not r["export_leaks"] and not r["near_export"]
            stats["delivered_leaks"] += len(r["delivered_leaks"])
            stats["leaks"] += [{"case": case["id"], "category": c, "where": "export"} for c in r["export_leaks"]]
            stats["leaks"] += [{"case": case["id"], "category": c, "where": "detection"}
                               for c in r["detection_leaks"]]
        stats["seconds"] = round(stats["seconds"], 1)
        out["by_degradation"][degradation] = stats
    return out


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--engine", default="tesseract")
    ap.add_argument("-n", type=int, default=8)
    ap.add_argument("--json")
    args = ap.parse_args(argv)
    m = evaluate(args.engine, args.n)
    print(f"Motor {m['engine']} · {m['cases']} casos")
    print("Detección = texto intermedio; Exportado = PDF entregado releído con PDFium (sin los bloqueados).")
    print(f"{'Degradación':<16} {'Págs':>5} {'SinTexto':>9} {'Datos':>6} {'Detección':>10} {'Exportado':>10} "
          f"{'Aprox.exp':>10} {'Bloq':>5} {'Guardia':>8} {'Innec.':>7} {'Entregado':>10} {'s':>6}")
    for name, s in m["by_degradation"].items():
        print(f"{name:<16} {s['pages']:>5} {s['pages_without_text']:>9} {s['values']:>6} "
              f"{s['detection_leaks']:>10} {s['export_leaks']:>10} {s['near_export']:>10} {s['blocked']:>5} "
              f"{s['guard_blocked']:>8} {s['guard_blocked_clean']:>7} {s['delivered_leaks']:>10} {s['seconds']:>6}")
    print("Guardia = documentos que la segunda capa bloqueó; Innec. = bloqueados sin fuga exacta ni aproximada;")
    print("Entregado = fugas en archivos que sí se habrían entregado (exportado menos lo bloqueado).")
    if args.json:
        Path(args.json).write_text(json.dumps(m, ensure_ascii=False, indent=2), encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
