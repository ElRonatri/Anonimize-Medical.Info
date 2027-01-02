"""Mide la entrega efectiva del corpus sintético en cinco formatos, sin aceptar alertas."""
import argparse
import json
import logging
import sys
import tempfile
import xml.etree.ElementTree as ET
import zipfile
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "backend"))
from anonymizer.pipeline import anonymize_with_redactor  # noqa: E402
from anonymizer.rebuild_pdf import PrivacyCheckError, rebuild_pdf  # noqa: E402
from api import Api  # noqa: E402
from eval_fuzz import SEED, _document, corpus, leaks  # noqa: E402
from eval_ocr_degraded import pdf_text  # noqa: E402

FORMATS = ("txt", "md", "json", "docx", "pdf")


def leaked(case, text):
    return any(leaks(case["pages"][s["page"] - 1][s["start"]:s["end"]], s["category"], text)
               for s in case["spans"])


def read_export(target, fmt):
    """Leer independientemente del verificador y mantener los límites de párrafo."""
    if fmt == "pdf":
        return pdf_text(target.read_bytes())
    if fmt == "json":
        return json.loads(target.read_bytes())["text"]
    if fmt == "docx":
        with zipfile.ZipFile(target) as archive:
            root = ET.fromstring(archive.read("word/document.xml"))
        paragraph = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}p"
        return "\n".join("".join(p.itertext()) for p in root.iter(paragraph))
    return target.read_text(encoding="utf-8")


def measure(case, api, folder):
    opts = {"region": "CL"}
    doc = _document(case)
    result, redactor = anonymize_with_redactor(doc, opts)
    source = doc.full_text()
    output = result["text"]
    group = "leaked" if leaked(case, output) else "clean"
    counts = Counter()
    for fmt in FORMATS:
        target = folder / f"salida.{fmt}"
        if fmt == "pdf":
            try:
                data, report = rebuild_pdf([doc], result, redactor)
            except PrivacyCheckError:
                response = {"ok": False, "error": "rebuild_blocked"}
            else:
                blocked = api._guard_pdf(target, data, report, True, source, opts)
                response = blocked or api._commit(target, data, {"ok": True})
        else:
            response = api._write(target, fmt, output, None, opts, source)
        if response["ok"]:
            text = read_export(target, fmt)
            if output.strip() and not text.strip():
                raise ValueError(f"Salida vacía en {case['id']} ({fmt})")
            status = "written_leak" if leaked(case, text) else "written_clean"
            target.unlink()
        elif target.exists():
            raise RuntimeError(f"Archivo tras bloqueo en {case['id']} ({fmt})")
        else:
            status = response["error"]
        counts[fmt, group, status] += 1
    return counts


def chunk(cases):
    total = Counter()
    with tempfile.TemporaryDirectory() as tmp, patch.dict("os.environ", ANONIMIZE_DATA_DIR=tmp):
        api = Api()
        try:
            for case in cases:
                total.update(measure(case, api, Path(tmp)))
        finally:
            api.shutdown()
    return total


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("-n", type=int, default=1000)
    parser.add_argument("--workers", type=int, default=4)
    args = parser.parse_args()
    if min(args.n, args.workers) < 1:
        parser.error("n y workers deben ser positivos")
    cases = corpus(args.n)
    with ProcessPoolExecutor(args.workers, initializer=logging.disable, initargs=(logging.WARNING,)) as pool:
        totals = sum(pool.map(chunk, [cases[i::args.workers] for i in range(args.workers)]), Counter())
    print(json.dumps({"n": args.n, "seed": SEED, "results": {".".join(k): v for k, v in totals.items()}},
                     indent=2, sort_keys=True))
