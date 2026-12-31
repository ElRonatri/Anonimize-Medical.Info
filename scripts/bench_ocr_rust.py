"""Benchmark local de RapidOCR en Rust: tiempo y pico de memoria según resolución e hilos.

Dibuja una página con datos inventados a varias resoluciones y corre
`rust/ocr/examples/ocr_memory.rs` en procesos separados, alternando el orden en cada ronda (para
separar el efecto «caché en frío» del efecto de los hilos). Todo local; nada se escribe fuera de la
carpeta temporal indicada.

Uso:
    cargo build --release -p anonimizer-ocr --features rapidocr --example ocr_memory  (en rust/)
    python scripts/bench_ocr_rust.py --models DIR --runtime LIB [--dpi 100 150 200] [--threads 1 2 4]
"""

from __future__ import annotations

import argparse
import json
import statistics
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
EXE = ROOT / "rust" / "target" / "release" / "examples" / "ocr_memory"


PAGE = "\n".join([
    "EPICRISIS", "Nombre: Paula Catalina Gonzalez Sanchez", "RUT: 13.775.513-0",
    "Fecha de nacimiento: 21/08/1985", "Direccion: Pasaje El Roble 3621, Nunoa",
    "Telefono: +56 9 7123 4567", "", "DIAGNOSTICO DE EGRESO", "1. Neumonia adquirida en la comunidad.",
    "2. Hipertension arterial cronica.", "", "EVOLUCION",
    *["Paciente evoluciona favorablemente, tolera regimen y se indica alta con controles."] * 20,
])  # datos inventados


def page_image(dpi: int, folder: Path) -> tuple[Path, int, int]:
    from PIL import Image, ImageDraw, ImageFont

    w, h = round(595 * dpi / 72), round(842 * dpi / 72)
    img = Image.new("RGB", (w, h), "white")
    draw = ImageDraw.Draw(img)
    font = ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", round(11 * dpi / 72))
    for i, line in enumerate(PAGE.split("\n")):
        draw.text((round(50 * dpi / 72), round((50 + 16 * i) * dpi / 72)), line, fill="black", font=font)
    path = folder / f"pagina_{dpi}.rgb"
    path.write_bytes(img.tobytes())
    return path, w, h


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--models", required=True)
    ap.add_argument("--runtime", required=True)
    ap.add_argument("--dpi", type=int, nargs="+", default=[100, 150, 200])
    ap.add_argument("--threads", type=int, nargs="+", default=[1, 2, 4])
    ap.add_argument("--rounds", type=int, default=3)
    ap.add_argument("--reps", type=int, default=3)
    ap.add_argument("--json")
    args = ap.parse_args(argv)
    rows = []
    with tempfile.TemporaryDirectory() as tmp:
        images = {d: page_image(d, Path(tmp)) for d in args.dpi}
        for r in range(args.rounds):
            order = args.threads if r % 2 == 0 else list(reversed(args.threads))
            for dpi in args.dpi:
                path, w, h = images[dpi]
                for t in order:
                    out = subprocess.run([str(EXE), args.models, args.runtime, str(path), str(w), str(h), str(t),
                                          str(args.reps)], capture_output=True, text=True, check=True)
                    row = json.loads(out.stdout.strip().splitlines()[-1])
                    rows.append({"dpi": dpi, "round": r, **row})
    print(f"{'ppp':>4} {'hilos':>5} {'carga s':>8} {'1ª s':>6} {'sig. s':>7} {'pico MB':>8} {'tras liberar':>13}")
    for dpi in args.dpi:
        for t in args.threads:
            sel = [x for x in rows if x["dpi"] == dpi and x["threads"] == t]
            first = statistics.median(x["run_s"][0] for x in sel)
            rest = statistics.median(v for x in sel for v in x["run_s"][1:]) if args.reps > 1 else first
            print(f"{dpi:>4} {t:>5} {statistics.median(x['load_s'] for x in sel):>8.2f} {first:>6.2f} {rest:>7.2f} "
                  f"{statistics.median(x['peak_mb'] for x in sel):>8.0f} "
                  f"{statistics.median(x['rss_after_release_mb'] for x in sel):>13.0f}")
    if args.json:
        Path(args.json).write_text(json.dumps(rows, indent=1), encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
