"""Métricas de privacidad con el corpus sintético con variaciones (`fuzz_corpus.py`).

Mide dos cosas:

1. **Detección, por posición** (el motor sobre el texto original de cada página):
   - VP: dato anotado cubierto entero por lo que el motor oculta;
   - parcial: el motor oculta sólo una parte (cuenta como omisión: queda algo visible);
   - FN: dato anotado que el motor no toca;
   - FP: tramo ocultado que no toca ningún dato anotado ni un profesional (neutral);
   - daño clínico: tramo ocultado que toca un valor clínico que debía conservarse.
   Sensibilidad = VP / anotados; precisión = tramos correctos / tramos ocultados; F1 y F2 (F2 pesa
   más la sensibilidad, que es lo que importa para la privacidad). Intervalo de Wilson al 95 %.
2. **De punta a punta** (la salida que se exportaría): el valor anotado sigue en el texto final
   (fuga; en nombres, también si queda visible una de sus palabras), documentos con al menos una
   fuga, información clínica conservada y, si está disponible la segunda capa
   (`anonymizer.guard`), cuántos documentos con fuga habría detenido.

Por categoría, por plantilla y por tipo de variación. No imprime valores: sólo ids y categorías.

Controles (`--engine`): `identity` no oculta nada (sensibilidad 0, todo fuga: prueba que la
métrica detecta fugas), `oracle` oculta exactamente lo anotado (sensibilidad y precisión 1) y
`everything` oculta todo (sensibilidad 1, pero precisión por carácter baja y todo lo clínico
perdido: prueba que la métrica detecta el exceso).

Precisión: por tramo (un tramo ocultado que toca un dato anotado es correcto) y por carácter
(caracteres ocultados que son de un dato anotado / caracteres ocultados, sin contar profesionales
ni espacios). La segunda castiga ocultar de más.

Uso:
    python scripts/eval_fuzz.py -n 10000 --workers 4 --json metricas.json
"""

from __future__ import annotations

import argparse
import json
import math
import sys
import time
from collections import Counter, defaultdict
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "backend"))
sys.path.insert(0, str(ROOT / "scripts"))

from eval_corpus import present  # noqa: E402
from fuzz_corpus import NOISES, SEED, corpus  # noqa: E402

NAME_CATEGORIES = {"PATIENT", "PERSON"}
CONNECTORS = {"de", "del", "la", "las", "los", "y", "van", "von", "da", "do"}


def leaks(value: str, category: str, output: str) -> bool:
    """El valor completo sigue en la salida o, en un nombre, alguna de sus palabras (una fuga parcial
    también identifica: «[PACIENTE_1], Paula»)."""
    if present(value, category, output):
        return True
    if category not in NAME_CATEGORIES:
        return False
    words = [w.strip(",.") for w in value.split()]
    return any(len(w) >= 3 and w.lower() not in CONNECTORS and present(w, category, output) for w in words)


ENGINES = ("real", "identity", "oracle", "everything")
VERDICTS = ("block", "review", "pass", "error")


def _document(case: dict[str, Any]):
    from anonymizer import load_text
    from anonymizer.document import Document

    pages = []
    for i, text in enumerate(case["pages"], start=1):
        page = load_text(text, f"{case['id']}.txt").pages[0]
        page.number = i
        pages.append(page)
    return Document(name=f"{case['id']}.txt", pages=pages)


def _union(spans: list[tuple[int, int]]) -> list[tuple[int, int]]:
    out: list[list[int]] = []
    for a, b in sorted(spans):
        if out and a <= out[-1][1]:
            out[-1][1] = max(out[-1][1], b)
        else:
            out.append([a, b])
    return [(a, b) for a, b in out]


def _covered(a: int, b: int, hidden: list[tuple[int, int]], text: str) -> str:
    """«full», «partial» o «none»: qué parte (sin contar espacios ni puntuación) quedó oculta."""
    chars = [i for i in range(a, b) if text[i].isalnum()]
    if not chars:
        return "full"
    inside = sum(1 for i in chars if any(x <= i < y for x, y in hidden))
    return "full" if inside == len(chars) else "partial" if inside else "none"


def _overlaps(a: int, b: int, spans: list[dict[str, Any]], page: int) -> bool:
    return any(s["page"] == page and s["start"] < b and a < s["end"] for s in spans)


def _redact_gold(case: dict[str, Any]) -> str:
    out = []
    for n, text in enumerate(case["pages"], start=1):
        for s in sorted((s for s in case["spans"] if s["page"] == n), key=lambda s: -s["start"]):
            text = text[:s["start"]] + "[X]" + text[s["end"]:]
        out.append(text)
    return "\n\n".join(out)


def evaluate_case(case: dict[str, Any], engine: str = "real", options: dict[str, Any] | None = None) -> dict[str, Any]:
    options = options or {"region": "CL"}
    if engine == "identity":
        output = "\n\n".join(case["pages"])
        detected = {n: [] for n in range(1, len(case["pages"]) + 1)}
    elif engine == "everything":
        output = "\n\n".join("[X]" for _ in case["pages"])
        detected = {n: [(0, len(t))] for n, t in enumerate(case["pages"], start=1)}
    elif engine == "oracle":
        output = _redact_gold(case)
        detected = {n: [(s["start"], s["end"]) for s in case["spans"] if s["page"] == n]
                    for n in range(1, len(case["pages"]) + 1)}
    else:
        from anonymizer.pipeline import anonymize_with_redactor

        result, redactor = anonymize_with_redactor(_document(case), options)
        output = result["text"]
        detected = {}
        for n, text in enumerate(case["pages"], start=1):
            spans = redactor._merge_names(text, redactor._resolve(text, redactor._find_spans(text)))
            detected[n] = [(s.start, s.end) for s in spans]

    gold = []
    for s in case["spans"]:
        text = case["pages"][s["page"] - 1]
        hidden = _union(detected[s["page"]])
        value = text[s["start"]:s["end"]]
        gold.append({"category": s["category"], "coverage": _covered(s["start"], s["end"], hidden, text),
                     "leak": leaks(value, s["category"], output)})
    pred_true = pred_false = clinical_damage = hidden_chars = hidden_gold_chars = 0
    for n, spans in detected.items():
        text = case["pages"][n - 1]
        gold_chars = {i for s in case["spans"] if s["page"] == n for i in range(s["start"], s["end"])}
        neutral_chars = {i for s in case["neutral"] if s["page"] == n for i in range(s["start"], s["end"])}
        for a, b in _union(spans):
            for i in range(a, min(b, len(text))):
                if text[i].isspace() or i in neutral_chars:
                    continue
                hidden_chars += 1
                hidden_gold_chars += i in gold_chars
        for a, b in spans:
            if _overlaps(a, b, case["spans"], n):
                pred_true += 1
            elif not _overlaps(a, b, case["neutral"], n):
                pred_false += 1
            if _overlaps(a, b, case["clinical"], n):
                clinical_damage += 1
    clinical_kept = sum(1 for c in case["clinical"]
                        if present(case["pages"][c["page"] - 1][c["start"]:c["end"]], "CLINICAL", output))
    leaked = any(g["leak"] for g in gold)
    guard_verdict = delivery = None
    delivered_leak = False
    try:
        from anonymizer import guard
    except ImportError:
        guard = None  # la segunda capa todavía no está en esta rama
    if guard is not None:
        source = "\n".join(case["pages"])
        findings = guard.scan(output, source)
        guard_verdict = "error" if any(f.rule == "guard_error" for f in findings) else guard.verdict(findings)
        delivery, delivered_leak = _export_txt(output, source, case)
    return {"id": case["id"], "kind": case["kind"], "noise": case["noise"], "gold": gold,
            "pred_true": pred_true, "pred_false": pred_false, "hidden_chars": hidden_chars,
            "hidden_gold_chars": hidden_gold_chars, "clinical_damage": clinical_damage,
            "clinical_kept": clinical_kept, "clinical_total": len(case["clinical"]), "leaked": leaked,
            "guard": guard_verdict, "delivery": delivery, "delivered_leak": delivered_leak}


def _export_txt(output: str, source: str, case: dict[str, Any]) -> tuple[str, bool]:
    """Entrega verificada: escribe el TXT con la misma vía que la aplicación (`Api._write`, con la
    segunda capa), en una carpeta temporal que se borra, y relee el archivo. Devuelve el resultado
    («written», el código de error o «error») y si el archivo releído contiene alguna fuga."""
    import logging
    import tempfile

    try:
        import api as api_mod
    except ImportError:
        return "unavailable", False
    logging.disable(logging.WARNING)  # los avisos de la aplicación no aportan aquí
    with tempfile.TemporaryDirectory() as tmp:
        target = Path(tmp) / "salida.txt"
        try:
            res = api_mod.Api._write(target, "txt", output, None, {}, source)
        except Exception:  # noqa: BLE001 — un fallo cuenta como error, no como entrega
            return "error", False
        if not res.get("ok"):
            return str(res.get("error") or "error"), False
        written = target.read_text(encoding="utf-8")
    leak = any(leaks(case["pages"][s["page"] - 1][s["start"]:s["end"]], s["category"], written)
               for s in case["spans"])
    return "written", leak


def wilson(k: int, n: int, z: float = 1.96) -> tuple[float, float]:
    if not n:
        return (1.0, 1.0)
    p = k / n
    den = 1 + z * z / n
    mid = (p + z * z / (2 * n)) / den
    half = z * math.sqrt(p * (1 - p) / n + z * z / (4 * n * n)) / den
    return (round(max(0.0, mid - half), 4), round(min(1.0, mid + half), 4))


def _rates(items: list[dict[str, Any]]) -> dict[str, Any]:
    n = len(items)
    tp = sum(1 for g in items if g["coverage"] == "full")
    partial = sum(1 for g in items if g["coverage"] == "partial")
    leaks = sum(1 for g in items if g["leak"])
    return {"total": n, "tp": tp, "partial": partial, "fn": n - tp - partial,
            "sensitivity": round(tp / n, 4) if n else 1.0, "ci95": wilson(tp, n), "leaks": leaks,
            "leak_rate": round(leaks / n, 4) if n else 0.0}


def _missed(r: dict[str, Any]) -> list[str]:
    return sorted({g["category"] for g in r["gold"] if g["coverage"] != "full"})


def summarize(results: list[dict[str, Any]], seconds: float = 0.0) -> dict[str, Any]:
    gold = [g for r in results for g in r["gold"]]
    overall = _rates(gold)
    pt = sum(r["pred_true"] for r in results)
    pf = sum(r["pred_false"] for r in results)
    precision = round(pt / (pt + pf), 4) if pt + pf else 1.0
    hc = sum(r["hidden_chars"] for r in results)
    char_precision = round(sum(r["hidden_gold_chars"] for r in results) / hc, 4) if hc else 1.0
    s = overall["sensitivity"]

    def f_beta(beta: float) -> float:
        return round((1 + beta**2) * precision * s / (beta**2 * precision + s), 4) if precision + s else 0.0

    by_cat: dict[str, list[dict[str, Any]]] = defaultdict(list)
    by_kind: dict[str, list[dict[str, Any]]] = defaultdict(list)
    by_noise: dict[str, list[dict[str, Any]]] = defaultdict(list)
    for r in results:
        for g in r["gold"]:
            by_cat[g["category"]].append(g)
            by_kind[r["kind"]].append(g)
            for noise in r["noise"] or ["sin_variaciones"]:
                by_noise[noise].append(g)
    leaked_docs = [r for r in results if r["leaked"]]
    clean_docs = [r for r in results if not r["leaked"]]
    with_guard = [r for r in results if r["guard"] is not None]
    clinical_total = sum(r["clinical_total"] for r in results)
    kept = sum(r["clinical_kept"] for r in results)
    out = {
        "cases": len(results), "seconds": round(seconds, 1),
        "detection": {**overall, "precision": precision, "char_precision": char_precision,
                      "f1": f_beta(1), "f2": f_beta(2),
                      "predicted_spans": pt + pf, "false_positives": pf,
                      "clinical_damage": sum(r["clinical_damage"] for r in results)},
        "per_category": {k: _rates(v) for k, v in sorted(by_cat.items())},
        "per_kind": {k: _rates(v) for k, v in sorted(by_kind.items())},
        "per_noise": {k: _rates(by_noise[k]) for k in [*NOISES, "sin_variaciones"] if k in by_noise},
        "documents": {"with_leak": len(leaked_docs),
                      "leak_rate": round(len(leaked_docs) / len(results), 4) if results else 0.0},
        "clinical": {"kept": kept, "total": clinical_total,
                     "rate": round(kept / clinical_total, 4) if clinical_total else 1.0},
        "false_negative_examples": [{"id": r["id"], "kind": r["kind"], "noise": r["noise"], "categories": missed}
                                    for r in results if (missed := _missed(r))][:50],
    }
    if with_guard:
        caught = [r for r in leaked_docs if r["guard"] not in (None, "pass")]
        out["second_layer"] = {
            "leaked_documents": len(leaked_docs), "stopped": len(caught),
            # Estimación sobre el texto: guard.scan, sin escribir ni releer archivos.
            "text_estimate_passed_with_leak": len(leaked_docs) - len(caught),
            "clean_documents_stopped": sum(1 for r in clean_docs if r["guard"] not in (None, "pass")),
            "clean_documents": len(clean_docs),
            # «block»: hallazgo crítico; «review»: alerta pendiente; «error»: falla del verificador
            "leaked_by_verdict": {v: sum(1 for r in leaked_docs if r["guard"] == v) for v in VERDICTS},
            "clean_by_verdict": {v: sum(1 for r in clean_docs if r["guard"] == v) for v in VERDICTS},
            # Entregas verificadas: TXT escrito por Api._write y releído.
            "txt_export": {
                "leaked": dict(Counter(r["delivery"] for r in leaked_docs)),
                "clean": dict(Counter(r["delivery"] for r in clean_docs)),
                "written_with_leak": sum(1 for r in results if r["delivered_leak"]),
            },
        }
    return out


def _chunk(args: tuple[list[dict[str, Any]], str, dict[str, Any] | None]) -> list[dict[str, Any]]:
    cases, engine, options = args
    return [evaluate_case(c, engine, options) for c in cases]


def run(n: int, engine: str = "real", workers: int = 1, seed: int = SEED,
        options: dict[str, Any] | None = None) -> dict[str, Any]:
    """`options`: opciones del motor (por defecto {"region": "CL"}), p. ej. {"ner": True}."""
    cases = corpus(n, seed)
    started = time.perf_counter()
    if workers > 1:
        size = max(1, len(cases) // (workers * 4))
        chunks = [(cases[i:i + size], engine, options) for i in range(0, len(cases), size)]
        with ProcessPoolExecutor(workers) as pool:
            results = [r for part in pool.map(_chunk, chunks) for r in part]
    else:
        results = _chunk((cases, engine, options))
    return summarize(results, time.perf_counter() - started)


def _row(name: str, r: dict[str, Any]) -> str:
    lo, hi = r["ci95"]
    return (f"{name:<16} {r['total']:>7} {r['tp']:>7} {r['partial']:>7} {r['fn']:>6} "
            f"{r['sensitivity']:>7.1%} [{lo:.1%}–{hi:.1%}] {r['leaks']:>6}")


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("-n", type=int, default=1000)
    ap.add_argument("--seed", type=int, default=SEED)
    ap.add_argument("--engine", choices=ENGINES, default="real")
    ap.add_argument("--workers", type=int, default=1)
    ap.add_argument("--json")
    ap.add_argument("--option", action="append", default=[], metavar="CLAVE=VALOR",
                    help="opción del motor, p. ej. --option ner=true --option ner_threshold=0.8")
    args = ap.parse_args(argv)
    options: dict[str, Any] = {"region": "CL"}
    for item in args.option:
        key, _, raw = item.partition("=")
        options[key] = json.loads(raw) if raw[:1] in "0123456789-[{\"tf" and raw not in ("", "-") else raw
    m = run(args.n, args.engine, args.workers, args.seed, options)
    d = m["detection"]
    print(f"Casos: {m['cases']} ({m['seconds']} s) · motor: {args.engine}")
    lo, hi = d["ci95"]
    print(f"Sensibilidad {d['sensitivity']:.2%} [{lo:.2%}–{hi:.2%}] · precisión {d['precision']:.2%}"
          f" (por carácter {d['char_precision']:.2%}) · F1 {d['f1']:.3f} · F2 {d['f2']:.3f}")
    print(f"Tramos ocultados {d['predicted_spans']} · FP {d['false_positives']} · daño clínico {d['clinical_damage']}")
    print(f"Documentos con alguna fuga: {m['documents']['with_leak']} ({m['documents']['leak_rate']:.2%})"
          f" · clínico conservado {m['clinical']['rate']:.2%}")
    if "second_layer" in m:
        s = m["second_layer"]
        print(f"Segunda capa (estimación sobre el texto): detiene {s['stopped']} de {s['leaked_documents']}"
              f" con fuga · pasarían con fuga {s['text_estimate_passed_with_leak']} · limpios detenidos"
              f" {s['clean_documents_stopped']} de {s['clean_documents']}")
        x = s["txt_export"]
        print(f"TXT escritos y releídos: con fuga {x['written_with_leak']} · documentos con fuga {x['leaked']}"
              f" · limpios {x['clean']}")
    head = f"{'':<16} {'Datos':>7} {'VP':>7} {'Parcial':>7} {'FN':>6} {'Sensib.':>7} {'IC 95 %':<15} {'Fugas':>6}"
    for title, key in (("Categoría", "per_category"), ("Plantilla", "per_kind"), ("Variación", "per_noise")):
        print(f"\n{title}\n{head}")
        for name, r in m[key].items():
            print(_row(name, r))
    if args.json:
        Path(args.json).write_text(json.dumps(m, ensure_ascii=False, indent=2), encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
