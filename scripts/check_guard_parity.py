"""Paridad del verificador independiente (`guard.py`) con su port Rust (`rust/core/src/guard.rs`).

Casos: originales y salidas del corpus sintético, frases de prueba, nombres de archivo y
mutaciones aleatorias deterministas (semilla fija). Imprime sólo ids de casos distintos.
Uso: python scripts/check_guard_parity.py [-n 200]
"""

from __future__ import annotations

import argparse
import json
import os
import random
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(ROOT / "backend"), str(ROOT / "scripts"), str(ROOT / "tests")]

from anonymizer import anonymize_document, guard  # noqa: E402
from eval_corpus import document  # noqa: E402
from synth_corpus import corpus  # noqa: E402

PIECES = ["Nombre: [PACIENTE_1]\nRojas, Diego\n", "Nombre: [PACIENTE_1]\nDiabetes Mellitus\n",
          "[DIRECCION_1] de Julio 4532", "paciente - valentina vasquez\n", "epicrisis paciente - sebastián\n",
          "[PERSONA_1], Yerko, ", "[PACIENTE_1], Diabetes Mellitus.", "al 56 9 14l45470.", "+S6-9-5B32-1366 ",
          "[DIRECCION_1] 5U de insulina", "[DIRECCION_1] de Mayo 12 mg", "Pérez de la Fuente\n",
          "Domicilio: [DIRECCION_1]    Interior=403", "Domicilio: [DIRECCION_1] | Depto 12 | Providencia",
          "Domicilio: [DIRECCION_1]\tCP 7500000", "    Torre B", "    HTA", "    Sin Alergias", " ; Block 3",
          "João Conceição", "AV.\nColón 1234-B", "Depto 503, Providencia", "21 de Mayo 987",
          "AV.\nLos Aromos\n2345, Providencia\n", "[DIRECCION_1]\nN° 2345 - Providencia Hb=13.2\n", "38,5 °C axilar\n",
          "Łukasz Wiśniewski", "Derivo a ", "Babiński",
          "\u200b", "\u00ad", "\u2060", "\ufeff", "e\u0301", "１２.３４５", "[ID_1]45.678-5", "juan[EMAIL_1]",
          "[PACIENTE_1]ez", "[TELEFONO_1]-877l", "12.3[RUN_CL_1]",
          "Paciente: ", "RUT ", "13.775.513-0", "137755130", "+56 9 8765 4321", "(2) 2452 9511", "Sr. ",
          "acompañada por su hija ", "renata flores", "Wanjiru Kamau", "Dr. Luis Flores", "4.500 - 11.000",
          "12/03/1961", "Ficha: 4471023", "i.okonkwo44@correo.cl", "[PACIENTE_1]", "Diabetes Mellitus",
          "Página 2\n", "\n", " · ", "**", "   ", "Ñandú Pérez", "Contacto de emergencia: ", "120/80 mmHg",
          "Ünal Çelik", "x10^3", "Leucocitos 11.200 /mm3", "Domicilio: Los Aromos 1234", ": ", "|",
          "detivo a ", "acompanada por ", "Paciente: ingresa por ", " * ", "Pedro Álvarez Díaz",
          "Cama 3: ", "agustina castro pérez, RUT [RUN_CL_3]", ", RUT ", "Box 2 - ", "REF137755130",
          "agustina castro pérez; RUT [RUN_CL_3]", "agustina castro pérez RUT [RUN_CL_3]", " - RUT ",
          "Cama 4 ", "maría pérez-cotapos | RUN [RUN_CL_4]", "- Cama 5: ", "**Cama 6:** ",
          "rosa gutiérrez,\n\n- **RUT [RUN_CL_5]", "cristóbal tapia\nkamau, RUT [RUN_CL_1]", "1. ",
          "| Cama 7 | ", " | ", "renata contreras · RUT ", "Cama 8:\n", ". Dg: ", "Cama 9: libre.",
          "Neumonía adquirida, ", "paciente estable, ",
          # registros por estructura
          "Hab. 204: ", "Cubículo 3 — ", "Paciente 2: ", "Carna l: ", "rosa gutiérrez figueroa — ",
          "Colecistitis aguda ", "| 1 | ", "12.188.838-6", "Cama\u00a03:\u00a0", "：", " • ", "\t",
          "renata contreras rodríguez", " — Insuficiencia cardíaca ", "Cama 39.\n", "Acompaña su esposo ",
          "Nombre: ", "CAMA 2: AGUSTINA PÉREZ, ",
          "rosa gutiérrez figueroa — Neumonía grave\n", "renata contreras — Fractura de cadera\n",
          "luis tapia kamau — Infección urinaria ", "Cama 1: 54 años, ", "F 54 años | ", "54a, ",
          "Mujer 61 años: ", "Cama 2: 54 años ", "M 54a ", "renata contreras | Cama 3 | ", "| Cama 4 | ",
          "Validado por | Camila Soto\n", "Cama 5 | Asma | ", "Colecistitis aguda | ", "54 años | ",
          "hemodinamia estable | ", "Médico tratante: Dr. Andrés Valenzuela Ortiz RUT: 9.876.543-2\n",
          "J18.9 | ", "(K81.0) | ", "E11 | ", "Barthel 85 | ",
          "epicrisis pcte - renata martínez carrasco r.u.t.= ", "datos del paciente: ",
          "J18.9 | I10 | E11.9 | N18.3 | ", "[PACIENTE_1] Núñez· RUT ",
          "[PACIENTE_2] Paciente RUT ", "[PATIENT_1] Smith | DNI ",
          "- **Domicilio:** Los Olmos 1623\n", "Domicilio: Los Aromos 1234 Comuna: ", "DOMICILIO: AV.\n\n## ",
          "## Signos Vitales\n", "Control con Gil ", "Paciente: Ana Paz Gil\n",
          "DOMICILIO: AV.\n\n## BRASIL 1234\n", "Domicilio: [DIRECCION_1]\n\n## DE VALDIVIA 2552\n",
          "DOMICILIO: AV.\n\nGlucosa 92 mg/dL\n", "DOMICILIO: AV.\n\n## PEDRO DE VALDIVIA\n"]


def cases(n: int) -> list[dict]:
    out: list[dict] = []
    for c in corpus(n):
        orig = "\n".join(c["pages"])
        res = anonymize_document(document(c), {"region": "CL"})["text"]
        out += [{"id": f"{c['id']}-orig", "text": orig}, {"id": f"{c['id']}-out", "text": res, "source": orig}]
    rnd = random.Random(20261231)
    for i in range(n * 4):
        text = "".join(rnd.choice(PIECES) for _ in range(rnd.randint(2, 14)))
        out.append({"id": f"mut-{i}", "text": text,
                    "source": rnd.choice(["", text, "Paciente: Renata Flores",
                                          "Entrega de turno\nrenata contreras — Fractura de cadera\n"
                                          "luis tapia kamau — Neumonía grave\n"]),
                    "whitelist": rnd.choice([[], ["Wanjiru Kamau"], ["Flores"], ["775"], ["13.775.513-0"],
                                             ["org"], ["1377551300"], ["REF137755130"],
                                             ["137755130@example.org"]])})
    for i, name in enumerate(["documento_anonimizado.pdf", "juan_perez.pdf", "epicrisis 15234567K.pdf",
                              "documento_03_anonimizado_2.docx", "todo_junto_anonimizado.md", "Ñandú Pérez.txt"]):
        out.append({"id": f"file-{i}", "text": name, "filename": True})
    return out


def python_findings(case: dict) -> list:
    if case.get("filename"):
        fs = guard.scan_filename(case["text"])
    else:
        fs = guard.scan(case["text"], case.get("source") or None, whitelist=case.get("whitelist"))
    return [[f.category, f.rule, f.severity, f.start, f.end, f.page] for f in fs]


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("-n", type=int, default=200)
    args = ap.parse_args(argv)
    todo = cases(args.n)
    env = {**os.environ, "CARGO_TARGET_DIR": os.environ.get("CARGO_TARGET_DIR", str(ROOT / "rust" / "target"))}
    subprocess.run(["cargo", "build", "-q", "--release", "-p", "anonimizer-core", "--example", "guard_parity"],
                   cwd=ROOT / "rust", check=True, env=env)
    exe = Path(env["CARGO_TARGET_DIR"]) / "release" / "examples" / "guard_parity"
    run = subprocess.run([str(exe)], input="\n".join(json.dumps(c, ensure_ascii=False) for c in todo),
                         capture_output=True, text=True, check=True)
    rust = {r["id"]: r["findings"] for r in map(json.loads, run.stdout.splitlines())}
    bad = [c["id"] for c in todo if python_findings(c) != rust.get(c["id"])]
    print(f"{len(todo)} casos, {len(bad)} distintos")
    for i in bad[:20]:
        print("  distinto:", i)
    return 1 if bad else 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
