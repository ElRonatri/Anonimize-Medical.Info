"""Paridad Python/Rust de los reconocedores clínicos (docs/arquitectura-deteccion-v2.md, fase 2a).

Compara los intervalos (posiciones en caracteres, tipo y regla) sobre el corpus fuzz y sobre
mutaciones con piezas difíciles. Devuelve 1 si hay diferencias.
Uso: python scripts/check_clinical_parity.py [-n 400]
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

from anonymizer import clinical  # noqa: E402
from eval_fuzz import corpus  # noqa: E402

PIECES = ["Diagnóstico: Neumonía Paciente= Jorge Rivera", "Dg: DM2 RUT=12.345.678-5",
          "Na+=139", "K+=4,1", "SpO₂=98%", "T°=37,2", "Tº=37,2", "PA 120/80 mmHg", "Metformina 850 mg",
          "Diabetes mellitus tipo 2", "Síndrome de Sjögren", "Hb 13.2 g/dL", "TSH: 2.3 uUI/mL", "4.500 - 11.000",
          "Rango de referencia", "Rp: Losartán 50 mg cada 12 horas", "Dg: Neumonía", "Diagnóstico: HTA   RUT: 1-9",
          "CIE-10: J18.9", "I10 E11.9", "Colecistectomía", "Signo de Murphy positivo", "Escala de Barthel 85",
          "T 2345", "K 12", "38,5 °C", "c/8 h", "por 7 días", "Domicilio: Los Aromos 1234", "Sr. Parkinson",
          "ALBÚMINA 4,0", "µg", "K", "ſ", "İ", "ß", "SAT 97 %", "Presión arterial 130/85", " ", "\n", "\t",
          ", ", ": ", "=", " - ", "1.250.000", "Salbutamol 2 puff", "Insulina 10 UI", "Ácido fólico 1 mg"]


def cases(n: int) -> list[dict]:
    out = [{"id": c["id"], "text": "\n".join(c["pages"])} for c in corpus(n)]
    rnd = random.Random(20270102)
    for i in range(n * 8):
        out.append({"id": f"mut-{i}", "text": "".join(rnd.choice(PIECES) + rnd.choice(["", " ", "\n", "; "])
                                                      for _ in range(rnd.randint(1, 10)))})
    return out


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("-n", type=int, default=400)
    todo = cases(ap.parse_args(argv).n)
    env = {**os.environ, "CARGO_TARGET_DIR": os.environ.get("CARGO_TARGET_DIR", str(ROOT / "rust" / "target"))}
    subprocess.run(["cargo", "build", "-q", "--release", "-p", "anonimizer-core", "--example", "clinical_parity"],
                   cwd=ROOT / "rust", check=True, env=env)
    exe = Path(env["CARGO_TARGET_DIR"]) / "release" / "examples" / "clinical_parity"
    run = subprocess.run([str(exe)], input="\n".join(json.dumps(c, ensure_ascii=False) for c in todo),
                         capture_output=True, text=True, check=True)
    rust = {r["id"]: r["spans"] for r in map(json.loads, run.stdout.splitlines())}
    bad = []
    for c in todo:
        py = [[s.start, s.end, s.kind, s.rule] for s in clinical.find_clinical(c["text"])]
        if py != rust.get(c["id"]):
            bad.append(c["id"])
    print(f"{len(todo)} casos, {len(bad)} distintos")
    for i in bad[:20]:
        print("  distinto:", i)
    return 1 if bad else 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
