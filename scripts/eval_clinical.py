"""Medición de los reconocedores clínicos (fase 2a de docs/arquitectura-deteccion-v2.md), corpus fuzz.

Cuenta los datos clínicos anotados que quedan dentro de un intervalo clínico (cobertura) y los datos
personales anotados que se superponen con uno (protección indebida: la fase 3 nunca dejará que eso
oculte evidencia fuerte, pero debe ser mínima). No imprime texto de los casos.

Uso: python scripts/eval_clinical.py [-n 2000]
"""

from __future__ import annotations

import argparse
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "backend"))
sys.path.insert(0, str(ROOT / "scripts"))

import eval_fuzz  # noqa: E402
from anonymizer import clinical  # noqa: E402


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("-n", type=int, default=2000)
    n = ap.parse_args(argv).n
    cases = eval_fuzz.corpus(n)
    seconds = 0.0
    total = covered = phi = phi_overlap = 0
    by_category: dict[str, int] = {}
    for c in cases:
        for p, page in enumerate(c["pages"], 1):
            t0 = time.perf_counter()
            spans = clinical.protected_intervals(page)
            seconds += time.perf_counter() - t0
            for cl in c["clinical"]:
                if cl["page"] != p:
                    continue
                total += 1
                covered += any(a <= cl["start"] and cl["end"] <= b for a, b in spans)
            for s in c["spans"]:
                if s["page"] != p:
                    continue
                phi += 1
                if any(a < s["end"] and s["start"] < b for a, b in spans):
                    phi_overlap += 1
                    by_category[s["category"]] = by_category.get(s["category"], 0) + 1
    print(f"casos {n} · {seconds * 1000 / n:.3f} ms/doc")
    share = 100 * covered / max(total, 1)
    print(f"datos clínicos anotados {total} · dentro de un intervalo clínico {covered} ({share:.1f} %)")
    print(f"datos personales anotados {phi} · superpuestos con un intervalo clínico {phi_overlap} {by_category}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
