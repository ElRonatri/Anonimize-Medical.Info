"""Prueba de concepto: ¿cuánto aporta la pasada NER local sobre el corpus con variaciones?

Compara el motor de reglas con y sin NER (`xx_ent_wiki_sm`, local, MIT) a varios umbrales, sobre
los mismos documentos sintéticos de `fuzz_corpus.py`: sensibilidad, precisión, fugas, conservación
clínica, tiempo, y la diferencia por categoría y por variación. No descarga nada: si spaCy y el
modelo no están instalados (variante `--ner`, `requirements-ner.txt`), lo informa y termina.

Uso:
    python scripts/eval_ner_fuzz.py -n 10000 --workers 4 --json ner.json
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "backend"))
sys.path.insert(0, str(ROOT / "scripts"))

from eval_fuzz import run  # noqa: E402

THRESHOLDS = (0.6, 0.8, 0.9)


def configs(thresholds: tuple[float, ...] = THRESHOLDS) -> list[tuple[str, dict[str, Any]]]:
    out: list[tuple[str, dict[str, Any]]] = [("reglas", {"region": "CL"})]
    out += [(f"NER {t:.1f}", {"region": "CL", "ner": True, "ner_threshold": t}) for t in thresholds]
    return out


def compare(n: int, workers: int = 1, thresholds: tuple[float, ...] = THRESHOLDS) -> dict[str, Any]:
    from anonymizer import ner

    if not ner.available():
        return {"available": False}
    results = {name: run(n, workers=workers, options=opts) for name, opts in configs(thresholds)}
    base = results["reglas"]
    delta = {}
    for name, m in results.items():
        if name == "reglas":
            continue
        delta[name] = {
            "per_category": {k: round(v["sensitivity"] - base["per_category"][k]["sensitivity"], 4)
                             for k, v in m["per_category"].items()},
            "per_noise": {k: round(v["sensitivity"] - base["per_noise"][k]["sensitivity"], 4)
                          for k, v in m["per_noise"].items()},
        }
    return {"available": True, "cases": n, "results": results, "delta": delta}


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("-n", type=int, default=2000)
    ap.add_argument("--workers", type=int, default=1)
    ap.add_argument("--json")
    args = ap.parse_args(argv)
    out = compare(args.n, args.workers)
    if not out["available"]:
        print("NER no disponible (variante --ner no instalada): nada que comparar.")
        return 0
    print(f"{'Configuración':<14} {'Sensib.':>8} {'Precisión':>9} {'Por car.':>8} {'F2':>6} "
          f"{'Docs con fuga':>13} {'Clínico':>8} {'Daño':>5} {'Tiempo':>7}")
    for name, m in out["results"].items():
        d = m["detection"]
        print(f"{name:<14} {d['sensitivity']:>8.2%} {d['precision']:>9.2%} {d['char_precision']:>8.2%} "
              f"{d['f2']:>6.3f} {m['documents']['leak_rate']:>13.2%} {m['clinical']['rate']:>8.2%} "
              f"{d['clinical_damage']:>5} {m['seconds']:>6.1f}s")
    for name, dl in out["delta"].items():
        print(f"\n{name} frente a reglas (puntos de sensibilidad)")
        print("  categoría: " + ", ".join(f"{k} {v * 100:+.1f}" for k, v in dl["per_category"].items()))
        print("  variación: " + ", ".join(f"{k} {v * 100:+.1f}" for k, v in dl["per_noise"].items()))
    if args.json:
        Path(args.json).write_text(json.dumps(out, ensure_ascii=False, indent=2), encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
