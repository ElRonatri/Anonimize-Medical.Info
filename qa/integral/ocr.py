"""PDF sintético, reconocimiento local y entrega. Ejecutar en Linux con PYTHONPATH=backend:scripts."""
import json
import os
import resource
import tempfile
import time
from pathlib import Path
from unittest.mock import patch

import appdata
import cv2
import eval_ocr_degraded as ev
from anonymizer import load_bytes, ocr
from anonymizer.pipeline import anonymize_with_redactor
from anonymizer.rebuild_pdf import PrivacyCheckError, rebuild_pdf
from api import Api


def measure(api, case, data, path, dpi):
    original = ocr._ocr_rapid
    started = time.perf_counter()
    with patch.object(ocr, "_ocr_rapid", side_effect=lambda p: original(p, resolution=dpi)) as calls:
        doc = load_bytes("simulado.pdf", data, ocr_mode="auto", ocr_engine="rapidocr")
    seconds = time.perf_counter() - started
    assert calls.call_count == len(case["pages"]), (calls.call_count, case["id"])
    opts = {"region": "CL"}
    result, redactor = anonymize_with_redactor(doc, opts)
    try:
        pdf, report = rebuild_pdf([doc], result, redactor)
        response = api._guard_pdf(path, pdf, report, True, doc.full_text(), opts)
        if response is None:
            response = api._commit(path, pdf, {"ok": True})
    except PrivacyCheckError:
        response = {"ok": False, "error": "rebuild_blocked"}
    assert path.exists() == response["ok"]
    out = ev.pdf_text(path.read_bytes()) if response["ok"] else ""
    def visible(text):
        return [x["category"] for x in case["pii"] if ev.present(x["value"], x["category"], text)]
    def kept(text):
        return sum(s.casefold() in text.casefold() for s in case["clinical"])
    return dict(id=case["id"], dpi=dpi, pages=calls.call_count, seconds=round(seconds, 3),
                rss_kib=resource.getrusage(resource.RUSAGE_SELF).ru_maxrss,
                status=response.get("error", "written"), clinical=len(case["clinical"]),
                ocr_kept=kept(doc.full_text()), pre_kept=kept(result["text"]), kept=kept(out),
                pre=visible(result["text"]), final=visible(out), near=ev.near_leaks(case, out),
                empty=sum(not p.blocks for p in doc.pages))


if __name__ == "__main__":
    cv2.setNumThreads(1)
    ocr.set_thread_limit(2)
    with tempfile.TemporaryDirectory() as tmp:
        os.environ[appdata.ENV_DATA_DIR] = tmp
        api = Api()
        try:
            for j, scenario in enumerate(ev.DEGRADATIONS):
                for i, case in enumerate(ev.corpus(8)):
                    data = ev.scanned_pdf(case["pages"], scenario, 1000+i)
                    for dpi in ([150, 200] if (i+j)%2 else [200, 150]):
                        path = Path(tmp)/f"salida_{j}_{i}_{dpi}.pdf"
                        row = measure(api, case, data, path, dpi)
                        print(json.dumps(dict(row, scenario=scenario)), flush=True)
        finally:
            api.shutdown()
