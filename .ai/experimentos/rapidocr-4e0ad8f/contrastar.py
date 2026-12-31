"""Repite únicamente los casos con alertas y muestra los pares de palabras sintéticas."""

import json, sys

sys.path.insert(0, "scripts")
import eval_ocr_degraded as ev
from anonymizer import ocr
import cv2

cv2.setNumThreads(1)
ocr.set_thread_limit(2)
orig, read = ocr._ocr_rapid, ev.pdf_text


def capture(page):
    return orig(page, resolution=dpi)


def readback(pdf):
    final.append(read(pdf))
    return final[-1]


ocr._ocr_rapid = capture
ev.pdf_text = readback
cases = ev.corpus(8)
for row in map(json.loads, open("resultados.jsonl")):
    if not (row["near_export"] or row["export_leaks"]):
        continue
    dpi = row["ppp"]
    i, c = next((i, c) for i, c in enumerate(cases) if c["id"] == row["case"])
    final = []
    r = ev.evaluate_case(c, ev.scanned_pdf(c["pages"], row["degradation"], 1000 + i), "rapidocr")
    assert r["export_leaks"] == row["export_leaks"] and r["near_export"] == row["near_export"]
    words = set(ev._strip(final[0]).replace(",", " ").replace(".", " ").split())
    pairs = []
    for item in c["pii"]:
        if item["category"] not in ("PATIENT", "PERSON"):
            continue
        for t in ev._strip(item["value"]).split():
            if len(t) >= 5:
                for w in sorted(words):
                    if t != w and ev._edit1(t, w):
                        pairs.append((t, w))
    print(dpi, row["case"], row["degradation"], r["export_leaks"], pairs, flush=True)
