"""Cobertura local de anotaciones BRAT de MEDDOCAN. Solo imprime agregados."""
import argparse
import importlib.util
import json
import os
import subprocess
import sys
import time
from collections import Counter, defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "backend"))


def corpus(root, split):
    folder = root / split / "brat"
    files = sorted(folder.glob("*.txt"))
    if len(files) != (500 if split == "train" else 250) or len(list(folder.glob("*.ann"))) != len(files):
        raise ValueError("Partición incompleta")
    for path in files:
        text = path.read_text(encoding="utf-8")
        labels = []
        for line in path.with_suffix(".ann").read_text(encoding="utf-8").splitlines():
            _, span, value = line.split("\t", 2)
            category, start, end = span.split()
            a, b = int(start), int(end)
            if not 0 <= a < b <= len(text) or text[a:b] != value:
                raise ValueError(f"Desajuste BRAT en {path.name}")
            labels.append((category, a, b))
        yield text, labels


def detect(engine, texts, binary):
    if engine == "rust":
        data = "".join(json.dumps(t, ensure_ascii=False) + "\n" for t in texts)
        result = subprocess.run([binary], input=data, capture_output=True, encoding="utf-8", check=True)
        for line in result.stdout.splitlines():
            yield json.loads(line)
    elif engine == "presidio":
        os.environ["TLDEXTRACT_PUBLIC_SUFFIX_LIST_URLS"] = ""
        from presidio_analyzer import AnalyzerEngine
        from presidio_analyzer.nlp_engine import SpacyNlpEngine

        if not importlib.util.find_spec("es_core_news_sm"):
            raise RuntimeError("Falta el modelo local es_core_news_sm")
        nlp = SpacyNlpEngine(models=[{"lang_code": "es", "model_name": "es_core_news_sm"}])
        analyzer = AnalyzerEngine(nlp_engine=nlp, supported_languages=["es"])
        for t in texts:
            yield [(r.start, r.end) for r in analyzer.analyze(text=t, language="es")]
    else:
        from anonymizer.detector import Options, Redactor, build_knowledge

        opts = Options(region="ES", ner=engine == "ner", anonymize_all_dates=True, anonymize_professionals=True)
        for t in texts:
            knowledge = build_knowledge(t, opts, "es")
            if opts.ner and not knowledge.ner_summary["used"]:
                raise RuntimeError("NER local inactivo")
            redactor = Redactor(knowledge, opts, "es")
            yield [(a, b) for a, b, _ in redactor.locate(t)]


def metrics(hits, predicted, gold):
    p = hits / predicted if predicted else 0
    r = hits / gold if gold else 0
    return {"precision": p, "recall": r, "f1": 2 * hits / (predicted + gold or 1),
            "f2": 5 * hits / (predicted + 4 * gold or 1)}


def score(docs, predictions):
    categories = defaultdict(Counter)
    exact = Counter()
    chars = Counter()
    incomplete = 0
    for (text, labels), spans in zip(docs, predictions, strict=True):
        found = {tuple(pair) for pair in spans}
        if any(not 0 <= a < b <= len(text) for a, b in found):
            raise ValueError("Intervalo fuera del texto")
        gold = {(a, b) for _, a, b in labels}
        expected = {i for a, b in gold for i in range(a, b)}
        marked = {i for a, b in found for i in range(a, b)}
        incomplete += bool(expected - marked)
        for label, a, b in labels:
            hits = len(marked.intersection(range(a, b)))
            categories[label]["full" if hits == b-a else "partial" if hits else "miss"] += 1
        for counter, ref, pred in ((exact, gold, found), (chars, expected, marked)):
            counter.update(hits=len(ref & pred), predicted=len(pred), gold=len(ref))
    totals = sum(categories.values(), Counter())
    return {"documents": len(docs), "incomplete": incomplete, "categories": categories,
            "coverage": totals, "exact": metrics(**exact), "characters": metrics(**chars)}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("corpus", type=Path)
    parser.add_argument("--engine", choices=["python", "rust", "presidio", "ner"], default="python")
    parser.add_argument("--parity", action="store_true", help="Comparar también intervalos Python y Rust")
    parser.add_argument("--binary", default="rust/target/release/examples/meddocan")
    parser.add_argument("--split", choices=["dev", "train", "test"], default="dev")
    args = parser.parse_args()
    docs = list(corpus(args.corpus, args.split))
    start = time.perf_counter()
    report = score(docs, detect(args.engine, [t for t, _ in docs], args.binary))
    elapsed = time.perf_counter() - start
    if args.parity:
        texts = [t for t, _ in docs]
        report["python_rust_different_documents"] = sum(
            set(py) != set(map(tuple, rs))
            for py, rs in zip(detect("python", texts, args.binary), detect("rust", texts, args.binary), strict=True)
        )
    print(json.dumps(dict(report, engine=args.engine, split=args.split, seconds=elapsed),
                     sort_keys=True, indent=2))
