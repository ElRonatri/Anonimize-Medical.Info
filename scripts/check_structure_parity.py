"""Paridad Python/Rust del analizador estructural (docs/arquitectura-deteccion-v2.md, fase 1a).

Compara líneas, secciones, registros y campos (posiciones en caracteres) sobre el corpus fuzz y sobre
mutaciones con piezas difíciles (domicilios partidos, tablas, encabezados, saltos de página).
Devuelve 1 si hay diferencias. Uso: python scripts/check_structure_parity.py [-n 400]
"""

from __future__ import annotations

import argparse
import json
import os
import random
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "backend"))
sys.path.insert(0, str(ROOT / "scripts"))

from anonymizer import structure  # noqa: E402
from eval_fuzz import corpus  # noqa: E402

CLINICAL = ["glucosa", "neumonia", "neumonía", "atorvastatina", "diagnostico", "hta"]
PIECES = ["DOMICILIO : AV.\n", "Los Aromos\n", "2345, Depto 601, Providencia\n", "2345 - Providencia Hb=13.2\n",
          "N° 2345, Providencia\n", "PEDRO DE VALDIVIA 2552, BLOCK 1, PUENTE ALTO\n", "\n", "\n\n\n",
          "## Diagnóstico\n", "Diagnóstico: Neumonía\n", "Glucosa 92 mg/dL\n", "PA 120/80 mmHg\n",
          "Nombre: Ana Pérez   RUT: 13.775.513-0\n", "Paciente:\n", "Ana Pérez Soto\n", "Cama 1: Ana | HTA\n",
          "| Cama 2 | Luis Soto | DM2 |\n", "DATOS DEL PACIENTE\n", "Dirección: Calle Sol 12\n", "Depto 503\n",
          "Colón 1234-B\n", "Domicilio:\tLos Leones 1234\n", "**Domicilio:** Av.\n", "- Teléfono: +56 9 8765 4321\n",
          "Teléfono: 22 456 7890 Correo: ana@x.cl\n", "ñandú Ü ² ₂ º\n", "Vive en Renca\n"]


def cases(n: int) -> list[dict]:
    out = []
    for c in corpus(n):
        text = "\n".join(c["pages"])
        starts, pos = [], 0
        for p in c["pages"]:
            starts.append(pos)
            pos += len(p) + 1
        out.append({"id": c["id"], "text": text, "pages": starts, "clinical": CLINICAL})
    rnd = random.Random(20270102)
    for i in range(n * 4):
        text = "".join(rnd.choice(PIECES) for _ in range(rnd.randint(2, 14)))
        pages = sorted({0} | {rnd.randrange(len(text) + 1) for _ in range(rnd.randint(0, 2))})
        out.append({"id": f"mut-{i}", "text": text, "pages": pages, "clinical": CLINICAL})
    return out


def python_layout(case: dict) -> dict:
    words = set(case["clinical"])
    lay = structure.analyze(case["text"], tuple(case["pages"]), lambda w: w in words)
    return {"lines": [[ln.start, ln.end, ln.page, ln.kind] for ln in lay.lines],
            "sections": [[s.start, s.end, s.title_start, s.title_end, s.kind] for s in lay.sections],
            "records": [[r.start, r.end] for r in lay.records],
            "fields": [[f.label_start, f.label_end, f.kind, f.category, [list(s) for s in f.segments], f.closed_by,
                        f.ambiguous] for f in lay.fields]}


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("-n", type=int, default=400)
    args = ap.parse_args(argv)
    todo = cases(args.n)
    env = {**os.environ, "CARGO_TARGET_DIR": os.environ.get("CARGO_TARGET_DIR", str(ROOT / "rust" / "target"))}
    subprocess.run(["cargo", "build", "-q", "--release", "-p", "anonimizer-core", "--example", "structure_parity"],
                   cwd=ROOT / "rust", check=True, env=env)
    exe = Path(env["CARGO_TARGET_DIR"]) / "release" / "examples" / "structure_parity"
    run = subprocess.run([str(exe)], input="\n".join(json.dumps(c, ensure_ascii=False) for c in todo),
                         capture_output=True, text=True, check=True)
    rust = {r["id"]: r["layout"] for r in map(json.loads, run.stdout.splitlines())}
    bad = [c["id"] for c in todo if python_layout(c) != rust.get(c["id"])]
    print(f"{len(todo)} casos, {len(bad)} distintos")
    for i in bad[:20]:
        print("  distinto:", i)
    return 1 if bad else 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
