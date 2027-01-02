"""Comparación reproducible de casos sintéticos, en un checkout aislado por proceso."""
import argparse
import json
import logging
import os
import re
import subprocess
import sys
import tempfile
import unicodedata
import xml.etree.ElementTree as ET
import zipfile
from collections import Counter, defaultdict
from pathlib import Path

FORMATS = ("txt", "md", "json", "docx", "pdf")


def addresses():
    for sep in (": ", "= ", ":\t"):
        for number in ("2345, Providencia", "N° 2345, Providencia", "2345 Providencia",
                       "2345 - Providencia", "Nº 2345, Providencia", "2345-B, Providencia"):
            for depth, pieces in enumerate((
                [f"Av. Los Aromos {number}, Depto 601, Región Metropolitana"],
                ["Av.", f"Los Aromos {number}, Depto 601, Región Metropolitana"],
                ["Av.", "Los Aromos", f"{number}, Depto 601, Región Metropolitana"],
                ["Av.", "Los Aromos", number, "Depto 601, Región Metropolitana"],
                ["Av.", "Los Aromos", number, "Depto 601", "Región Metropolitana"],
            ), 1):
                line = "Domicilio" + sep + "\n".join(pieces)
                yield f"lineas-{depth}", line + "\nGlucosa 92 mg/dL", ("Aromos", "2345", "601"), "Glucosa 92 mg/dL"
    for sep in (" ", "    ", "\t", "\n", "\n\n", "\r\n"):
        for label, token in (("Interior", "403"), ("Depto", "601"), ("CP", "7500000"), ("Piso", "11")):
            for symbol in (" ", "="):
                text = "Domicilio: Los Aromos 2345" + sep + label + symbol + token
                yield label, text + "\nPA 120/80", ("Aromos", "2345", token), "PA 120/80"
    for street in ("L0s Ar0mos", "Los Aro\u200bmos", "Los  Aromos", "Los Aromos"):
        for number in ("23O5", "２３４５", "2\u00ad345", "23 45"):
            line = f"Domicilio: Av.\n{street}\n{number}, Providencia"
            yield "ruido", line + "\nT° 37,2", (street, number), "T° 37,2"


def clinical_cases():
    groups = {
        "iones": ["Na+=139", "K+=4,1", "Ca++=1,18", "Cl-=103", "HCO3-=24", "HCO₃⁻=22",
                  "Na⁺=142", "K⁺=4,2", "Ca²⁺=1,21", "Cl−=101"],
        "gases": ["SpO₂=98%", "FiO₂=0,21", "PaO₂=85", "PaCO₂=39", "pH=7,37", "SatO2=97%"],
        "vitales": ["T°=37,2", "Tº=37,2", "Temp=38,5 °C", "PA=120/80 mmHg", "FC=78 lpm", "FR=16 rpm"],
        "tratamiento": ["Metformina 850 mg cada 12 h", "Insulina 12 UI SC", "Salbutamol 100 µg",
                        "Ceftriaxona 1 g IV", "2 comprimidos cada 8 h", "Suero 0,9% 500 ml"],
        "diagnostico": ["Diagnóstico: Neumonía", "CIE-10: J18.9", "Diabetes mellitus tipo 2",
                        "E11.9", "Síndrome de Sjögren", "HTA grado II"],
        "lab": ["Hb=13.2", "Glucosa 92 mg/dL", "Creatinina=0,9 mg/dL", "PCR=5 mg/L",
                "Lactato 1,4 mmol/L", "Plaquetas 250.000/mm³", "HbA1c=6,5%"],
    }
    for group, controls in groups.items():
        for control in controls:
            yield group + "-solo", control, (), control
            for key, prefix, tokens in (
                ("calle", "Domicilio: Los Aromos 2345 ", ("Aromos", "2345")),
                ("partido", "Domicilio: Av.\nLos Aromos\n2345, Providencia ", ("Aromos", "2345")),
                ("vacio", "Domicilio: Av.\n", ()),
                ("nombre", "Paciente: Paula Quiroga ", ("Paula", "Quiroga")),
                ("tabla", "Cama 4 | Paula Quiroga | ", ("Paula", "Quiroga")),
            ):
                yield group + "-" + key, prefix + control, tokens, control


def norm(text):
    value = unicodedata.normalize("NFKC", text).casefold()
    return re.sub(r"[\s*\u00ad\u200b]", "", value)


def check(text, tokens, clinical):
    output = norm(text)
    return {"visible": [token for token in tokens if norm(token) in output],
            "loss": norm(clinical) not in output}


def read_file(path):
    if path.suffix == ".pdf":
        import pypdfium2 as pdfium
        pdf = pdfium.PdfDocument(path.read_bytes())
        try:
            return "\n".join(page.get_textpage().get_text_range() for page in pdf)
        finally:
            pdf.close()
    if path.suffix == ".docx":
        with zipfile.ZipFile(path) as z:
            root = ET.fromstring(z.read("word/document.xml"))
        return "\n".join("".join(p.itertext()) for p in root.iter("{http://schemas.openxmlformats.org/wordprocessingml/2006/main}p"))
    if path.suffix == ".json":
        return json.loads(path.read_bytes())["text"]
    return path.read_text(encoding="utf-8")


def run_case(api, case, formats, folder):
    from anonymizer import load_text

    family, text, tokens, clinical = case
    opts = {"region": "CL"}
    res = api.process_text(text, opts)
    meta = res["result"]
    uid = res["item"]["id"]
    doc = dict(id=uid, text=meta["text"], meta=meta, edited=False)
    status = "absent"
    if hasattr(api, "review_documents"):
        status = api.review_documents([doc], opts)["reviews"][uid]["status"]
    row = dict(family=family, input=text, status=status, output=meta["text"],
               pre=check(meta["text"], tokens, clinical), exports={})
    for fmt in formats:
        path = folder / f"salida.{fmt}"
        if fmt == "pdf":
            from anonymizer.rebuild_pdf import PrivacyCheckError
            src = load_text(text, "texto")
            try:
                pdf, report = api._rebuilt([src], opts)
                block = api._guard_pdf(path, pdf, report, True, src.full_text(), opts)
                result = block or api._commit(path, pdf, {"ok": True})
            except PrivacyCheckError:
                result = {"ok": False, "error": "rebuild_blocked"}
        else:
            result = api.export_document(path, doc, fmt, opts)
        if result["ok"] != path.is_file():
            raise RuntimeError(f"Entrega incoherente en {fmt}")
        if result["ok"]:
            content = read_file(path)
            row["exports"][fmt] = dict(status="written", **check(content, tokens, clinical))
            path.unlink()
        else:
            row["exports"][fmt] = dict(status=result["error"])
    return row


def summarize(rows):
    totals = defaultdict(Counter)
    for row in rows:
        for key in ("total", row["family"]):
            c = totals[key]
            c["cases"] += 1
            c["visible_pre"] += bool(row["pre"]["visible"])
            c["loss_pre"] += row["pre"]["loss"]
            if "rust" in row:
                c["diff_checks"] += row["pre"] != row["rust"]
                c["rust_visible_pre"] += bool(row["rust"]["visible"])
                c["rust_loss_pre"] += row["rust"]["loss"]
            for data in row["exports"].values():
                c[data["status"]] += 1
                if data["status"] == "written":
                    c["visible"] += bool(data["visible"])
                    c["green_visible"] += row["status"] == "green" and bool(data["visible"])
                    c["loss"] += data["loss"]
    return totals


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("repo", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--clinical", action="store_true")
    parser.add_argument("--rust", type=Path)
    parser.add_argument("--formats", nargs="*", choices=FORMATS, default=["txt"])
    args = parser.parse_args()
    repo = args.repo.resolve()
    sys.path.insert(0, str(repo / "backend"))
    sha = subprocess.check_output(["git", "-C", repo, "rev-parse", "HEAD"], text=True).strip()
    cases = list(clinical_cases() if args.clinical else addresses())
    logging.disable(logging.WARNING)
    with tempfile.TemporaryDirectory() as tmp:
        os.environ["ANONIMIZE_DATA_DIR"] = tmp
        from api import Api
        api = Api()
        try:
            rows = [run_case(api, case, args.formats, Path(tmp)) for case in cases]
        finally:
            api.shutdown()
    if args.rust:
        if (args.rust / "commit").read_text().strip() != sha:
            raise RuntimeError("La sonda y el motor Python corresponden a versiones distintas")
        inputs = "".join(json.dumps(c[1], ensure_ascii=False) + "\n" for c in cases)
        proc = subprocess.run([args.rust / "probe"], input=inputs, capture_output=True, encoding="utf-8", check=True)
        for row, case, line in zip(rows, cases, proc.stdout.splitlines(), strict=True):
            output, verdict = json.loads(line)
            row.update(rust=check(output, *case[2:]), rust_verdict=verdict, rust_output=output)
    totals = summarize(rows)
    args.output.write_text(json.dumps(dict(sha=sha, results=totals, cases=rows), ensure_ascii=False, indent=2))
    print(json.dumps(totals["total"]))


if __name__ == "__main__":
    main()
