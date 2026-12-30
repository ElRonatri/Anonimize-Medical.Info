"""Corpus dorado de OCR para la versión Rust (rama claude/tauri-rust).

Crea PDF escaneados sintéticos (sólo imagen) a partir de PDF dorados de texto y guarda lo que
devuelve `anonymizer.ocr` con cada motor disponible: líneas (`ocr_page`) y palabras con caja
(`ocr_word_lines`). Rust debe dar lo mismo (Tesseract) o casi lo mismo (RapidOCR).

Uso:  python scripts/golden_ocr.py   ->  rust/golden/ocr/*.pdf y rust/golden/ocr.jsonl
"""

from __future__ import annotations

import io
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "backend"))
SOURCES = ROOT / "rust" / "golden" / "pdf"
OUT_DIR = ROOT / "rust" / "golden" / "ocr"
OUT = ROOT / "rust" / "golden" / "ocr.jsonl"

# (nombre, PDF de texto de origen, página, giro de la imagen, /Rotate de la página)
CASES = [
    ("scan_a", "02b7062df3867aba.pdf", 0, 0, 0),
    ("scan_b", "47a4b68a63f5244c.pdf", 0, 0, 0),
    ("scan_upside_down", "8bed9ff4b837d60a.pdf", 0, 180, 0),
    ("scan_rotate90", "c3af6edbe8729607.pdf", 0, 90, 90),
]


def scanned_pdf(source: Path, page_index: int, turn: int, rotate: int) -> bytes:
    import pypdfium2

    doc = pypdfium2.PdfDocument(str(source))
    image = doc[page_index].render(scale=150 / 72).to_pil().convert("L")
    doc.close()
    if turn:
        image = image.rotate(turn, expand=True)
    buffer = io.BytesIO()
    image.save(buffer, format="PDF", resolution=150)
    data = buffer.getvalue()
    if rotate:  # la página se muestra girada: la imagen queda derecha al verla
        data = data.replace(b"/Type /Page\n", f"/Type /Page\n/Rotate {rotate}\n".encode(), 1)
    return data


def main() -> int:
    import dataclasses

    import pdfplumber

    from anonymizer import extract, ocr, redact_pdf

    found: list[list[dict]] = []
    original_find = redact_pdf.find_redactions

    def find_recording(page_map, redactor, originals):
        reds, covered = original_find(page_map, redactor, originals)
        found.append([{"label": r.label, "rects": [[round(float(v), 2) for v in (b.x0, b.top, b.x1, b.bottom)]
                                                   for b in r.rects]} for r in reds])
        return reds, covered

    redact_pdf.find_redactions = find_recording

    engines = ocr.available_engines()
    print("motores:", engines)
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    rows = []
    for name, src, page_index, turn, rotate in CASES:
        data = scanned_pdf(SOURCES / src, page_index, turn, rotate)
        (OUT_DIR / f"{name}.pdf").write_bytes(data)
        with pdfplumber.open(io.BytesIO(data)) as pdf:
            page = pdf.pages[0]
            for engine in engines:
                doc = extract.load_bytes(f"{name}.pdf", data, ocr_engine=engine)
                rows.append({"name": name, "engine": engine,
                             "lines": ocr.ocr_page(page, engine),
                             "words": ocr.ocr_word_lines(page, engine),
                             "document": dataclasses.asdict(doc)})
                found.clear()
                _, report = redact_pdf.redact_pdf(data, doc, {})
                rows[-1]["redact"] = {"report": report, "pages": list(found)}
        print(name, "listo")
    OUT.write_text("".join(json.dumps(r, ensure_ascii=False) + "\n" for r in rows), encoding="utf-8")
    print(f"{len(rows)} resultados -> {OUT}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
