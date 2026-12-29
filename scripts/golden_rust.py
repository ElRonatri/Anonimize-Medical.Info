"""Corpus dorado para la versión Rust (rama claude/tauri-rust).

Corre la suite de pytest y graba cada llamada al motor (`anonymize_with_redactor`): el
documento de entrada (páginas y bloques), las opciones y la salida del motor Python. Rust
reproduce cada caso y debe dar el mismo resultado (ver rust/core/tests/golden.rs).

Uso:  python scripts/golden_rust.py        ->  rust/golden/corpus.jsonl (un caso por línea)

Sólo datos ficticios (los de las pruebas). Se omiten los casos con NER (spaCy no existe en Rust).
"""

from __future__ import annotations

import dataclasses
import hashlib
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "backend"))
OUT = ROOT / "rust" / "golden" / "corpus.jsonl"


def doc_json(doc):
    return {"pages": [{"number": p.number, "ocr": p.ocr,
                       "blocks": [{"kind": b.kind, "text": b.text, "rows": b.rows} for b in p.blocks]}
                      for p in doc.pages]}


def main() -> int:
    import pytest

    from anonymizer import pipeline, render
    from anonymizer.detector import Options

    cases: dict[str, dict] = {}
    original = pipeline.anonymize_with_redactor

    def recording(doc, options=None):
        result, redactor = original(doc, options)
        opts = options if isinstance(options, Options) else Options.from_dict(options)
        if opts.ner:
            return result, redactor
        raw = dataclasses.asdict(opts)
        case = {"doc": doc_json(doc), "options": raw}
        key = hashlib.sha256(json.dumps(case, sort_keys=True, ensure_ascii=False).encode()).hexdigest()[:16]
        if key not in cases:
            identity = {fmt: render.render(doc, lambda s: s, fmt, result["language"], opts.page_markers)
                        for fmt in ("markdown", "text")}
            cases[key] = {**case, "expected": {
                "text": result["text"], "language": result["language"],
                "detected_language": result["detected_language"],
                "entities": result["entities"], "replacements": result["replacements"],
                "identity": identity,
            }}
        return result, redactor

    pipeline.anonymize_with_redactor = recording
    code = pytest.main(["-q", "-p", "no:cacheprovider", str(ROOT / "tests")])
    pipeline.anonymize_with_redactor = original

    OUT.parent.mkdir(parents=True, exist_ok=True)
    ordered = [{"id": k, **cases[k]} for k in sorted(cases)]
    OUT.write_text("".join(json.dumps(c, ensure_ascii=False, sort_keys=True) + "\n" for c in ordered),
                   encoding="utf-8")
    print(f"{len(ordered)} casos -> {OUT.relative_to(ROOT)}")
    return int(code)


if __name__ == "__main__":
    sys.exit(main())
