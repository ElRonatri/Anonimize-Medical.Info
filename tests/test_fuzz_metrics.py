"""Corpus sintético con variaciones y sus métricas (fase 4). Rápido: 500 casos (~2 s).

La batería de 10 000 casos se corre a mano: `python scripts/eval_fuzz.py -n 10000 --workers 4`.

Controles: el texto sin anonimizar debe fallar (sensibilidad 0, todos los documentos con fuga) y
ocultar todo debe delatar la pérdida clínica; así se sabe que la métrica detectaría un problema.
Los mínimos son la línea base medida (`docs/fuzzing-privacidad.md`): si bajan, algo empeoró. No se
deben rebajar para que el CI pase.
"""

from __future__ import annotations

import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))

from eval_fuzz import run  # noqa: E402
from fuzz_corpus import corpus  # noqa: E402

CATEGORIES = {"PATIENT", "PERSON", "ID", "PHONE", "EMAIL", "ADDRESS", "BIRTHDATE", "RECORD"}


def test_corpus_is_deterministic_and_annotations_point_at_the_values():
    a, b = corpus(60), corpus(60)
    assert a == b
    assert corpus(60, seed=1) != a
    for case in a:
        for group in ("spans", "clinical", "neutral"):
            for s in case[group]:
                value = case["pages"][s["page"] - 1][s["start"]:s["end"]]
                assert value.strip() and value == value.strip(), (case["id"], group)
        assert {s["category"] for s in case["spans"]} <= CATEGORIES
    assert {c["kind"] for c in a} == {"ficha", "prosa", "tabla", "turno", "receta"}
    assert any(c["noise"] for c in a) and any(not c["noise"] for c in a)


def test_the_unanonymized_text_fails_every_privacy_metric():
    m = run(200, engine="identity")
    assert m["detection"]["sensitivity"] == 0.0
    assert m["documents"]["leak_rate"] == 1.0
    assert all(c["leaks"] == c["total"] for c in m["per_category"].values())


def test_hiding_everything_is_caught_by_the_clinical_metrics():
    m = run(200, engine="everything")
    assert m["detection"]["sensitivity"] == 1.0
    assert m["clinical"]["rate"] == 0.0 and m["detection"]["char_precision"] < 0.5


def test_a_perfect_anonymizer_scores_one_and_leaks_nothing():
    m = run(200, engine="oracle")
    d = m["detection"]
    assert d["sensitivity"] == d["precision"] == d["char_precision"] == 1.0
    assert m["documents"]["with_leak"] == 0 and m["clinical"]["rate"] == 1.0


@pytest.fixture(scope="module")
def real():
    return run(500)


def test_baseline_of_the_engine_does_not_get_worse(real):
    d = real["detection"]
    assert d["sensitivity"] >= 0.87, d
    assert d["precision"] >= 0.98 and d["char_precision"] >= 0.99, d
    assert real["clinical"]["rate"] >= 0.98
    cats = {k: v["sensitivity"] for k, v in real["per_category"].items()}
    floors = {"EMAIL": 1.0, "RECORD": 1.0, "PERSON": 1.0, "ID": 0.95, "BIRTHDATE": 0.95,
              "ADDRESS": 0.86, "PHONE": 0.80, "PATIENT": 0.77}
    assert all(cats[k] >= v for k, v in floors.items()), cats


def test_the_report_has_no_values(real):
    text = repr(real)
    for case in corpus(500)[:50]:
        for s in case["spans"]:
            value = case["pages"][s["page"] - 1][s["start"]:s["end"]]
            if len(value) > 5:
                assert value not in text


def test_txt_deliveries_are_counted_from_files_written_and_reread():
    """Con la segunda capa (PR #20): las entregas con fuga salen de archivos releídos, no del texto."""
    pytest.importorskip("anonymizer.guard")
    m = run(150)
    x = m["second_layer"]["txt_export"]
    assert sum(x["leaked"].values()) == m["documents"]["with_leak"]
    assert x["written_with_leak"] == x["leaked"].get("written", 0)
    assert set(x["leaked"]) <= {"written", "privacy_check_failed", "privacy_review_required", "error"}
