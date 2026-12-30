"""Corpus dorado de PDF para la versión Rust (rama claude/tauri-rust).

Corre la suite de pytest y guarda cada PDF que pasa por `extract.load_bytes` (sólo los creados
por las pruebas, con datos ficticios) y, por página, lo que obtiene Python con pdfplumber:
los bloques de la capa de texto, si la página pide OCR y el texto con la caja de cada carácter
que usa el PDF censurado. También graba cada PDF censurado: entradas, recuadros e informe.

Uso:  python scripts/golden_pdf.py   ->  rust/golden/pdf/*.pdf  y  rust/golden/pdf.jsonl
"""

from __future__ import annotations

import dataclasses
import hashlib
import io
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "backend"))
sys.path.insert(0, str(ROOT / "scripts"))
OUT_DIR = ROOT / "rust" / "golden" / "pdf"
OUT = ROOT / "rust" / "golden" / "pdf.jsonl"
MAX_BYTES = 400_000


def r2(v: float) -> float:
    return round(float(v), 2)


def page_entry(plumber_page, text_page) -> dict:
    from anonymizer import extract, redact_pdf
    from anonymizer.document import Page

    blocks = extract._extract_page_blocks(text_page)
    page = Page(number=1, blocks=blocks)
    pm = redact_pdf.map_text_page(text_page)
    return {
        "blocks": [{"kind": b.kind, "text": b.text, "rows": b.rows} for b in blocks],
        "needs_ocr": extract._needs_ocr(plumber_page, page, extract.OCR_AUTO),
        "map_text": pm.text,
        "map_boxes": [None if b is None else [r2(b.x0), r2(b.top), r2(b.x1), r2(b.bottom)] for b in pm.boxes],
    }


def describe_pdf(data: bytes) -> dict:
    import pdfplumber

    from anonymizer import extract

    flat = extract.unrotated_copy(data)
    with pdfplumber.open(io.BytesIO(data)) as pdf, pdfplumber.open(io.BytesIO(flat or data)) as text_pdf:
        return {"pages": [page_entry(p, text_pdf.pages[i]) for i, p in enumerate(pdf.pages)]}


def main() -> int:
    import pytest

    from anonymizer import extract, redact_pdf
    from golden_rust import doc_json

    pdfs: dict[str, dict] = {}
    redactions: list[dict] = []

    def keep(data: bytes) -> str | None:
        if len(data) > MAX_BYTES:
            return None
        key = hashlib.sha256(data).hexdigest()[:16]
        if key not in pdfs:
            try:
                pdfs[key] = {"id": key, "kind": "pdf", **describe_pdf(data)}
            except Exception as exc:  # PDF dañado a propósito en alguna prueba
                pdfs[key] = {"id": key, "kind": "pdf", "error": type(exc).__name__}
            (OUT_DIR / f"{key}.pdf").write_bytes(data)
        return key

    original_load = extract.load_bytes

    def load_recording(name, data, *args, **kwargs):
        if data[:5] == b"%PDF-":
            keep(data)
        return original_load(name, data, *args, **kwargs)

    extract.load_bytes = load_recording

    original_find = redact_pdf.find_redactions
    found: list[list[dict]] = []

    def find_recording(page_map, redactor, originals):
        reds, covered = original_find(page_map, redactor, originals)
        found.append([{"label": r.label, "rects": [[r2(b.x0), r2(b.top), r2(b.x1), r2(b.bottom)] for b in r.rects]}
                      for r in reds])
        return reds, covered

    redact_pdf.find_redactions = find_recording

    def wrap(name: str, combined: bool):
        original = getattr(redact_pdf, name)

        def recording(*args, **kwargs):
            found.clear()
            out, report = original(*args, **kwargs)
            if combined:
                sources, docs, options = args[0], args[1], args[2] if len(args) > 2 else kwargs.get("options")
            else:
                options = args[2] if len(args) > 2 else kwargs.get("options")
                sources, docs = [(args[0], args[1])], [args[1]]
            keys = [keep(data) for data, _ in sources]
            if None not in keys and not any(d.ocr_engine for _, d in sources):
                opts = options if not dataclasses.is_dataclass(options) else dataclasses.asdict(options)
                redactions.append({
                    "kind": "redact", "combined": combined, "sources": keys,
                    "docs": [doc_json(d) for d in docs], "source_docs": [doc_json(d) for _, d in sources],
                    "options": opts or {}, "labels": kwargs.get("labels", True),
                    "pages": [list(p) for p in found], "report": report,
                })
            return out, report

        setattr(redact_pdf, name, recording)

    wrap("redact_pdf", False)
    wrap("redact_pdfs_combined", True)

    OUT_DIR.mkdir(parents=True, exist_ok=True)
    for old in OUT_DIR.glob("*.pdf"):
        old.unlink()
    code = pytest.main(["-q", "-p", "no:cacheprovider", str(ROOT / "tests")])
    with OUT.open("w", encoding="utf-8") as fh:
        for key in sorted(pdfs):
            fh.write(json.dumps(pdfs[key], ensure_ascii=False) + "\n")
        for case in redactions:
            fh.write(json.dumps(case, ensure_ascii=False) + "\n")
    print(f"{len(pdfs)} PDF y {len(redactions)} PDF censurados -> {OUT}")
    return int(code)


if __name__ == "__main__":
    raise SystemExit(main())
