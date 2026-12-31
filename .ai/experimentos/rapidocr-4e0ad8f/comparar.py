import json, sys, time, os
from pathlib import Path

sys.path.insert(0, "scripts")
import eval_ocr_degraded as ev
from anonymizer import ocr
from rapidfuzz.distance import Levenshtein
import cv2

cv2.setNumThreads(1)
ocr.set_thread_limit(2)
orig, read = ocr._ocr_rapid, ev.pdf_text


def capture(page):
    lines = orig(page, resolution=dpi)
    raw.append(" ".join(lines))
    return lines


def readback(pdf):
    final.append(read(pdf))
    return final[-1]


def norm(s):
    return " ".join(s.lower().split())


ocr._ocr_rapid = capture
ev.pdf_text = readback
cases = ev.corpus(8)
for dpi in (200, 150):
    raw, final = [], []
    r = ev.evaluate_case(cases[0], ev.scanned_pdf(cases[0]["pages"], "limpio", 1000), "rapidocr")
    print("warmup", dpi, r, flush=True)
    assert raw and any(raw)
with open("resultados.jsonl", "x") as f:
    for j, deg in enumerate(ev.DEGRADATIONS):
        for i, c in enumerate(cases):
            data = ev.scanned_pdf(c["pages"], deg, 1000 + i)
            for dpi in [(200, 150), (150, 200)][(i + j) % 2]:
                raw, final = [], []
                start = time.perf_counter()
                r = ev.evaluate_case(c, data, "rapidocr")
                seconds = time.perf_counter() - start
                assert len(raw) == len(c["pages"])
                errors = sum(Levenshtein.distance(norm(a), norm(b)) for a, b in zip(c["pages"], raw, strict=True))
                row = dict(
                    ppp=dpi,
                    case=c["id"],
                    degradation=deg,
                    seconds=seconds,
                    values=len(c["pii"]),
                    pages=len(raw),
                    characters=sum(len(norm(a)) for a in c["pages"]),
                    errors=errors,
                    clinical=len(c["clinical"]),
                    kept=sum(ev.present(v, "CLINICAL", final[0]) for v in c["clinical"]) if final else None,
                    **r,
                )
                print(json.dumps(row), file=f, flush=True)
            print(deg, i, flush=True)
