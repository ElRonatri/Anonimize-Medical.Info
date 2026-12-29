"""Corpus dorado de exportación para la versión Rust (rama claude/tauri-rust).

Para cada caso de `rust/golden/corpus.jsonl` exporta con Python el texto anonimizado y las dos
vistas sin anonimizar (Markdown y texto) a Word y JSON, y guarda el hash FNV-1a de
`word/document.xml` y del JSON (con `generated_at` fijo). Rust debe dar lo mismo.

Uso:  python scripts/golden_export.py   ->  rust/golden/export.jsonl
"""

from __future__ import annotations

import io
import json
import sys
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "backend"))
CORPUS = ROOT / "rust" / "golden" / "corpus.jsonl"
OUT = ROOT / "rust" / "golden" / "export.jsonl"
FIXED_TIME = "2026-01-01T00:00:00+00:00"


def fnv1a64(data: bytes) -> str:
    """Hash FNV-1a de 64 bits (fácil de repetir en Rust sin dependencias)."""
    h = 0xCBF29CE484222325
    for b in data:
        h = ((h ^ b) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return f"{h:016x}"


def main() -> int:
    from anonymizer import exporters

    rows = []
    for line in CORPUS.read_text(encoding="utf-8").splitlines():
        case = json.loads(line)
        exp = case["expected"]
        fmt = case["options"]["output_format"]
        meta = {"name": "documento.pdf", "language": exp["language"], "format": fmt,
                "pages": len(case["doc"]["pages"]), "ocr_pages": 0,
                "replacements": exp["replacements"], "entities": exp["entities"]}
        variants = [("result", exp["text"], fmt == "markdown"),
                    ("identity_md", exp["identity"]["markdown"], True),
                    ("identity_txt", exp["identity"]["text"], False)]
        for name, text, markdown in variants:
            data = exporters.to_docx(text, markdown=markdown)
            xml = zipfile.ZipFile(io.BytesIO(data)).read("word/document.xml")
            out = json.loads(exporters.to_json(text, {**meta, "format": "markdown" if markdown else "text"}))
            out["generated_at"] = FIXED_TIME
            rows.append({"id": case["id"], "variant": name, "markdown": markdown,
                         "document": fnv1a64(xml), "document_len": len(xml),
                         "json": fnv1a64(json.dumps(out, ensure_ascii=False, indent=2).encode())})
    OUT.write_text("".join(json.dumps(r, ensure_ascii=False) + "\n" for r in rows), encoding="utf-8")
    print(f"{len(rows)} exportaciones -> {OUT}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
