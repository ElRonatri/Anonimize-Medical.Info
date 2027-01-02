"""Medición del analizador estructural (fase 1a de docs/arquitectura-deteccion-v2.md) sobre el corpus fuzz.

Tiempo frente al detector, memoria máxima, cobertura de las direcciones anotadas por los campos de
domicilio (y cuántas de las que hoy quedan a la vista cubriría), datos clínicos que caerían dentro de
un campo (debe ser 0) y cierres de campo. No imprime texto de los casos.

Uso: python scripts/eval_structure.py [-n 2000]
"""

from __future__ import annotations

import argparse
import sys
import time
import tracemalloc
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "backend"))
sys.path.insert(0, str(ROOT / "scripts"))

import eval_fuzz  # noqa: E402
from anonymizer import detector, structure  # noqa: E402
from anonymizer.pipeline import anonymize_document  # noqa: E402


def _clinical(word: str) -> bool:
    return word in detector._context_rejects() or word in detector._NON_NAME_NORM


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("-n", type=int, default=2000)
    n = ap.parse_args(argv).n
    cases = eval_fuzz.corpus(n)
    t_struct = t_det = 0.0
    addr = covered = visible = gain = clinical_inside = fields = ambiguous = 0
    closed: dict[str, int] = {}
    for c in cases:
        t0 = time.perf_counter()
        out = anonymize_document(eval_fuzz._document(c), {"region": "CL"})["text"]
        t_det += time.perf_counter() - t0
        for p, page in enumerate(c["pages"], 1):
            t0 = time.perf_counter()
            lay = structure.analyze(page, (0,), _clinical)
            t_struct += time.perf_counter() - t0
            segs = [s for f in lay.fields if f.kind == "address" for s in f.segments]
            fields += len(lay.fields)
            ambiguous += sum(f.ambiguous for f in lay.fields)
            for f in lay.fields:
                closed[f.closed_by] = closed.get(f.closed_by, 0) + 1
            for s in c["spans"]:
                if s["page"] != p or s["category"] != "ADDRESS":
                    continue
                addr += 1
                cov = all(any(a <= i < b for a, b in segs) for i in range(s["start"], s["end"])
                          if not page[i].isspace())
                leak = eval_fuzz.leaks(page[s["start"]:s["end"]], "ADDRESS", out)
                covered += cov
                visible += leak
                gain += cov and leak
            clinical_inside += sum(1 for cl in c["clinical"] if cl["page"] == p
                                   and any(a < cl["end"] and cl["start"] < b for a, b in segs))
    tracemalloc.start()
    for c in cases[:300]:
        for page in c["pages"]:
            structure.analyze(page)
    peak = tracemalloc.get_traced_memory()[1]
    tracemalloc.stop()
    print(f"casos {n} · detector {t_det * 1000 / n:.2f} ms/doc · estructura {t_struct * 1000 / n:.3f} ms/doc "
          f"({100 * t_struct / max(t_det, 1e-9):.1f} %) · memoria máxima {peak / 1024:.0f} KiB (300 casos)")
    print(f"direcciones anotadas {addr} · cubiertas por campos {covered} · visibles hoy {visible} · "
          f"visibles hoy y cubiertas {gain}")
    print(f"campos {fields} · ambiguos {ambiguous} · cierres {dict(sorted(closed.items()))} · "
          f"datos clínicos dentro de un domicilio {clinical_inside}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
