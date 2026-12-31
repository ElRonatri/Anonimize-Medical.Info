"""Equivalencia Python/Rust fuera del corpus dorado: mismo texto anonimizado en ambos motores.

Casos: el corpus sintético (scripts/synth_corpus.py), frases de contexto de persona y de RUT
deteriorado, y combinaciones aleatorias (semilla fija) de contextos, nombres en cualquier
mayúscula y RUT con confusiones de OCR. Todo inventado. Uso (compila el ejemplo de Rust si hace
falta):
    python scripts/check_engine_parity.py [-n 400] [--seed 7]
Sale con código 1 y muestra los ids distintos (nunca el texto) si algún caso difiere.
"""

from __future__ import annotations

import argparse
import json
import random
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "backend"))
sys.path.insert(0, str(ROOT / "scripts"))

from eval_corpus import document  # noqa: E402
from synth_corpus import corpus, rut_dv  # noqa: E402

SENTENCES = [
    "Acude con su madre renata Flores para control de salud.",
    "Acude con su madre renata flores para control de salud.",
    "Acompañado por kwame mensah boateng, vecino.",
    "Se informa a su hija, maría de los ángeles soto.",
    "Se conversa con familiar responsable: ignacio errázuriz",
    "Responsable del paciente: Wei Zhang Li",
    "Cuidador principal: esposa yolanda pérez-cotapos",
    "Contacto de emergencia: hermano jürgen müller (+56 9 1234 5678)",
    "Representante legal: aurelio sandoval",
    "Paciente identificado como facundo ñancupil",
    "Derivado por su tía edelmira cárcamo",
    "Su madre refiere dolor abdominal.",
    "Antecedentes familiares: madre diabetes mellitus tipo 2, padre hipertensión arterial.",
    "Padre fallecido por infarto agudo al miocardio.",
    "Derivado por dolor torácico atípico.",
    "Acompañado por personal de enfermería.",
    "Madre usuaria de insulina NPH 20 UI.",
    "Abuela materna con enfermedad de Parkinson.",
    "AUT: 137755130", "AUT: 1377S513O", "RUN １３７７５５１３０", "RUT 13.775.\n513-0",
    "R U T  13.775.5I3-O", "Cédula: 13775513O", "Paciente Ana. 13775513 0 cama 2",
    "Hb 137755130 mg", "Leucocitos 13.775.513 0 /uL", "presión 120 80 72 36", "Folio 137755131",
]
CONTEXTS = ["Acude con su madre", "Acompañado por", "Se informa a su hija", "Contacto de emergencia:",
            "Representante legal:", "Paciente identificado como", "Derivado por", "Cuidador principal:",
            "Se conversa con familiar", "su hermano", "Responsable del paciente:"]
NAMES = ["renata", "flores", "kwame", "mensah", "jürgen", "müller", "ñancupil", "o'higgins", "pérez-cotapos",
         "de la", "wei", "zhang", "edelmira", "Sandoval", "Ruiz", "María José"]
TAILS = ["para control.", ", quien firma.", "refiere dolor.", "(+56 9 8765 4321)", "", "con diabetes tipo 2."]
LABELS = ["RUT:", "AUT:", "RU7", "R.U.T.", "Cédula", "Folio", "Hb", ""]


def rut_variant(rng: random.Random) -> str:
    body = str(rng.randint(5_000_000, 25_999_999))
    dv = rut_dv(int(body)) if rng.random() < 0.8 else str(rng.randint(0, 9))
    s = f"{body}{dv}" if rng.random() < 0.4 else f"{int(body):,}".replace(",", ".") + rng.choice(["-", " ", "-\n"]) + dv
    if rng.random() < 0.3:
        s = "".join({"0": "O", "1": "l", "5": "S", "8": "B"}.get(c, c) if rng.random() < 0.15 else c for c in s)
    return s


def random_text(rng: random.Random) -> str:
    lines = []
    for _ in range(rng.randint(1, 4)):
        if rng.random() < 0.6:
            name = " ".join(rng.sample(NAMES, rng.randint(1, 3)))
            lines.append(f"{rng.choice(CONTEXTS)} {name} {rng.choice(TAILS)}".strip())
        else:
            tail = rng.choice(["", "mg", "%", "Dg: Neumonía"])
            lines.append(f"{rng.choice(LABELS)} {rut_variant(rng)} {tail}".strip())
    return "\n".join(lines)


def doc_json(doc) -> dict:
    return {"pages": [{"number": p.number, "ocr": p.ocr,
                       "blocks": [{"kind": b.kind, "text": b.text, "rows": b.rows} for b in p.blocks]}
                      for p in doc.pages]}


def main(argv: list[str]) -> int:
    import dataclasses

    from anonymizer import anonymize_document, load_text
    from anonymizer.detector import Options

    ap = argparse.ArgumentParser()
    ap.add_argument("-n", type=int, default=400)
    ap.add_argument("--seed", type=int, default=7)
    args = ap.parse_args(argv)
    rng = random.Random(args.seed)
    docs = [(c["id"], document(c)) for c in corpus(80)]
    docs += [(f"frase-{i}", load_text(t, "x.txt")) for i, t in enumerate(SENTENCES)]
    docs += [(f"azar-{i}", load_text(random_text(rng), "x.txt")) for i in range(args.n)]
    cases, expected = [], {}
    for region in ("CL", "general"):
        options = Options.from_dict({"region": region})
        for name, doc in docs:
            cid = f"{name}/{region}"
            expected[cid] = anonymize_document(doc, options)["text"]
            cases.append({"id": cid, "doc": doc_json(doc), "options": dataclasses.asdict(options)})
    subprocess.run(["cargo", "build", "-q", "--release", "-p", "anonimizer-core", "--example", "parity"],
                   cwd=ROOT / "rust", check=True)
    target = Path(subprocess.run(["cargo", "metadata", "--format-version", "1", "--no-deps"], cwd=ROOT / "rust",
                                 capture_output=True, text=True, check=True).stdout)
    exe = Path(json.loads(str(target))["target_directory"]) / "release" / "examples" / "parity"
    out = subprocess.run([str(exe)], input="".join(json.dumps(c, ensure_ascii=False) + "\n" for c in cases),
                         capture_output=True, text=True, check=True).stdout
    got = {r["id"]: r["text"] for r in map(json.loads, out.splitlines())}
    diff = [cid for cid in expected if got.get(cid) != expected[cid]]
    print(f"{len(expected)} casos, {len(diff)} distintos")
    for cid in diff[:20]:
        print("  distinto:", cid)
    return 1 if diff else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
