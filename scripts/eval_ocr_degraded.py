"""Escaneos degradados del corpus sintético: ¿algún dato anotado sobrevive tras OCR + anonimización?

Para cada caso, dibuja cada página como imagen (sin capa de texto), la degrada (baja resolución,
inclinación, ruido, bajo contraste o todo junto), la guarda como PDF escaneado y la procesa como
la aplicación: OCR -> anonimización -> PDF reconstruido. Mide, por degradación:
- fugas exactas: un dato anotado aparece tal cual en el texto final (o en el PDF reconstruido),
- fugas aproximadas: una palabra del texto final está a distancia de edición 1 de un nombre o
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
    """Nombres/apellidos anotados (>= 5 letras) presentes con un error de OCR."""
    words = set(_strip(text).replace(",", " ").replace(".", " ").split())
    found = []
    for item in case["pii"]:
        if item["category"] not in ("PATIENT", "PERSON"):
            continue
        for token in _strip(item["value"]).split():
            if len(token) >= 5 and any(_edit1(token, w) for w in words if w != token):
                found.append(item["category"])
    return found


def evaluate(engine: str, n: int) -> dict[str, Any]:
    from anonymizer import load_bytes
    from anonymizer.pipeline import anonymize_with_redactor
    from anonymizer.rebuild_pdf import PrivacyCheckError, rebuild_pdf

    cases = corpus(n)
    out: dict[str, Any] = {"engine": engine, "cases": len(cases), "by_degradation": {}}
    for degradation in DEGRADATIONS:
        stats = {"pages": 0, "pages_without_text": 0, "values": 0, "exact_leaks": 0, "near_leaks": 0,
                 "blocked": 0, "seconds": 0.0, "leaks": []}
        for k, case in enumerate(cases):
            data = scanned_pdf(case["pages"], degradation, 1000 + k)
            start = time.perf_counter()
            doc = load_bytes(f"{case['id']}.pdf", data, ocr_mode="auto", ocr_engine=engine)
            result, redactor = anonymize_with_redactor(doc, {"region": "CL"})
            try:
                _, report = rebuild_pdf([doc], result, redactor)
            except PrivacyCheckError:
                stats["blocked"] += 1  # el control final bloqueó la exportación: no hay fuga
                report = {}
            stats["seconds"] += time.perf_counter() - start
            stats["pages"] += len(case["pages"])
            stats["pages_without_text"] += len(report.get("pages_without_text") or [])
            stats["ocr_pages"] = stats.get("ocr_pages", 0) + sum(p.ocr for p in doc.pages)
            final = result["text"]
            for item in case["pii"]:
                stats["values"] += 1
                if present(item["value"], item["category"], final):
                    stats["exact_leaks"] += 1
                    stats["leaks"].append({"case": case["id"], "category": item["category"]})
            stats["near_leaks"] += len(near_leaks(case, final))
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
    print(f"{'Degradación':<16} {'Págs':>5} {'SinTexto':>9} {'Datos':>6} {'Fugas':>6} {'Aprox':>6} "
          f"{'Bloq':>5} {'s':>6}")
    for name, s in m["by_degradation"].items():
        print(f"{name:<16} {s['pages']:>5} {s['pages_without_text']:>9} {s['values']:>6} {s['exact_leaks']:>6} "
              f"{s['near_leaks']:>6} {s['blocked']:>5} {s['seconds']:>6}")
    if args.json:
        Path(args.json).write_text(json.dumps(m, ensure_ascii=False, indent=2), encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
