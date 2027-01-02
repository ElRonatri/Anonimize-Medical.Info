"""Mide la detección de datos personales con el corpus sintético (scripts/synth_corpus.py).

Por categoría:
- sensibilidad (recall) = valores ocultados / valores anotados,
- falsos negativos = valores anotados que siguen en la salida (se informa sólo el id del caso y la
  categoría, nunca hace falta mirar el valor: es sintético, pero se mantiene la costumbre),
- precisión = valores ocultados que eran datos anotados / todos los valores ocultados,
- información clínica perdida = valores clínicos anotados que ya no aparecen en la salida.

Uso:
    python scripts/eval_corpus.py                  # tabla resumen
    python scripts/eval_corpus.py --json m.json    # además las métricas en JSON
    python scripts/eval_corpus.py --show-fn        # lista los falsos negativos (id y categoría)
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "backend"))
sys.path.insert(0, str(ROOT / "scripts"))

from synth_corpus import corpus  # noqa: E402

DIGIT_CATEGORIES = {"ID", "PHONE", "RECORD"}


def _strip(text: str) -> str:
    import unicodedata

    return "".join(c for c in unicodedata.normalize("NFKD", text) if not unicodedata.combining(c)).lower()


_MD_LINE_RE = re.compile(r"(?m)^[ \t]*(?:#{1,6}[ \t]+|[-*+>][ \t]+)")


def present(value: str, category: str, text: str) -> bool:
    """¿El valor sigue en el texto? Sin tildes ni mayúsculas; los números con cualquier separador."""
    # el Markdown separa "**Sodio:** 139" y pone encabezados o viñetas entre las partes de un valor
    # («- **DOMICILIO:** AV.» + «## PEDRO DE VALDIVIA 2552»): se quitan antes de comparar
    hay = _strip(_MD_LINE_RE.sub("", text.replace("**", "")))
    if category in DIGIT_CATEGORIES:
        chars = [c for c in _strip(value) if c.isalnum()]
        pattern = r"[\s.\-()/+]*".join(re.escape(c) for c in chars)
        return re.search(rf"(?<![0-9a-z]){pattern}(?![0-9])", hay) is not None
    words = _strip(value).split()
    pattern = r"[\s,.\-]+".join(re.escape(w) for w in words)
    return re.search(rf"(?<![\w]){pattern}(?![\w])", hay) is not None


def document(case: dict[str, Any]):
    from anonymizer import load_text
    from anonymizer.document import Document

    pages = []
    for i, text in enumerate(case["pages"], start=1):
        page = load_text(text, f"{case['id']}.txt").pages[0]
        page.number = i
        pages.append(page)
    return Document(name=f"{case['id']}.txt", pages=pages)


def evaluate(cases: list[dict[str, Any]], options: dict[str, Any] | None = None) -> dict[str, Any]:
    from anonymizer import anonymize_document

    options = options or {"region": "CL"}
    per: dict[str, dict[str, int]] = {}
    fns: list[dict[str, str]] = []
    lost: list[dict[str, str]] = []
    predicted_total = predicted_true = 0
    for case in cases:
        result = anonymize_document(document(case), options)
        out = result["text"]
        source = "\n".join(case["pages"])
        for item in case["pii"]:
            if not present(item["value"], item["category"], source):
                continue  # anotado pero no está en el texto (no debería ocurrir)
            stats = per.setdefault(item["category"], {"total": 0, "hidden": 0})
            stats["total"] += 1
            if present(item["value"], item["category"], out):
                fns.append({"case": case["id"], "kind": case["kind"], "category": item["category"]})
            else:
                stats["hidden"] += 1
        gold = [_strip(i["value"]) for i in case["pii"]]
        for entity in result["entities"]:
            for value in entity["values"]:
                predicted_total += 1
                v = _strip(value)
                if any(v in g or g in v for g in gold):
                    predicted_true += 1
        for value in case["clinical"]:
            if not present(value, "CLINICAL", out):
                lost.append({"case": case["id"], "kind": case["kind"]})
    total = sum(s["total"] for s in per.values())
    hidden = sum(s["hidden"] for s in per.values())
    return {
        "cases": len(cases),
        "per_category": {c: {**s, "recall": round(s["hidden"] / s["total"], 4) if s["total"] else 1.0,
                             "false_negatives": s["total"] - s["hidden"]} for c, s in sorted(per.items())},
        "recall": round(hidden / total, 4) if total else 1.0,
        "precision": round(predicted_true / predicted_total, 4) if predicted_total else 1.0,
        "false_negatives": fns,
        "clinical_lost": lost,
        "clinical_total": sum(len(c["clinical"]) for c in cases),
    }


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("-n", type=int, default=80)
    ap.add_argument("--json")
    ap.add_argument("--show-fn", action="store_true")
    args = ap.parse_args(argv)
    m = evaluate(corpus(args.n))
    print(f"Casos: {m['cases']} · sensibilidad global {m['recall']:.1%} · precisión {m['precision']:.1%}")
    print(f"{'Categoría':<11} {'Total':>6} {'Ocultos':>8} {'FN':>4} {'Sensib.':>8}")
    for cat, s in m["per_category"].items():
        print(f"{cat:<11} {s['total']:>6} {s['hidden']:>8} {s['false_negatives']:>4} {s['recall']:>8.1%}")
    print(f"Información clínica perdida: {len(m['clinical_lost'])} de {m['clinical_total']}")
    if args.show_fn:
        for fn in m["false_negatives"]:
            print(f"  FN {fn['case']} ({fn['kind']}): {fn['category']}")
        for c in m["clinical_lost"]:
            print(f"  clínico perdido: {c['case']} ({c['kind']})")
    if args.json:
        Path(args.json).write_text(json.dumps(m, ensure_ascii=False, indent=2), encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
