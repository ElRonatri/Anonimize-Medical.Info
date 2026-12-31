"""Corpus sintético con datos anotados: métricas por categoría y reglas sin etiqueta.

Todos los datos son inventados (scripts/synth_corpus.py). Los umbrales protegen contra
regresiones; no son una validación clínica.
"""

from __future__ import annotations

import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))

from anonymizer import anonymize_document, load_text  # noqa: E402
from eval_corpus import document, evaluate, present  # noqa: E402
from synth_corpus import corpus, rut_dv  # noqa: E402


@pytest.fixture(scope="module")
def metrics():
    return evaluate(corpus(80))


def test_the_corpus_is_deterministic_and_synthetic():
    a, b = corpus(12), corpus(12)
    assert a == b
    assert {c["kind"] for c in a} == {"epicrisis", "laboratorio", "varios_pacientes", "interconsulta"}
    from anonymizer.validators import v_run_cl

    assert rut_dv(12345678) == "5"
    ruts = [i["value"] for c in corpus(40) for i in c["pii"] if i["category"] == "ID"]
    assert ruts and all(v_run_cl(r) for r in ruts)  # dígito verificador válido (aunque inventados)


def test_the_evaluator_detects_a_leak():
    """Control: si la salida fuera el texto original, todos los datos serían falsos negativos."""
    case = corpus(1)[0]
    original = "\n".join(case["pages"])
    for item in case["pii"]:
        assert present(item["value"], item["category"], original), item["category"]
    # y con separadores cambiados el número igual se reconoce
    assert present("12.345.678-5", "ID", "rut 12345678 5")
    assert present("+56 9 8765 4321", "PHONE", "fono 56-9-8765-4321")
    assert not present("12.345.678-5", "ID", "rut [RUN_CL_1]")


def test_recall_per_category(metrics):
    per = metrics["per_category"]
    for category in ("ID", "PHONE", "EMAIL", "ADDRESS", "BIRTHDATE", "RECORD", "PERSON"):
        assert per[category]["recall"] == 1.0, (category, per[category])
    # PATIENT: las únicas fallas conocidas son nombres que coinciden con el del médico tratante
    # (los profesionales no se ocultan por defecto).
    assert per["PATIENT"]["recall"] >= 0.99, per["PATIENT"]
    assert metrics["recall"] >= 0.99


def test_no_clinical_information_is_lost(metrics):
    assert metrics["clinical_lost"] == [], metrics["clinical_lost"][:5]
    assert metrics["precision"] >= 0.99


def _out(text: str, **options) -> str:
    return anonymize_document(load_text(text, "nota.txt"), {"region": "CL", **options})["text"]


@pytest.mark.parametrize("text,leak", [
    ("Cama 2: Juan Pedro Rivera Flores, RUT 14.567.890-2. Dg: Neumonía.", "Rivera"),
    ("Estimado colega: derivo a Pedro Álvarez Díaz por dolor torácico.", "Álvarez"),
    ("Acompaña su hija Bernardita Quiroga, quien recibe indicaciones.", "Quiroga"),
    ("La paciente Rosa Tapia Jara refiere cefalea.", "Tapia"),
    ("Contactar al (2) 2333 1430 en horario hábil.", "2333"),
    ("Celular 9 8765 4321.", "8765"),
    ("Estimado colega: derivo a\nPedro Álvarez Díaz por dolor torácico.", "Álvarez"),
    # OCR: valor rotulado ilegible (grupos separados, correo sin arroba): se oculta igual
    ("Cama 3: Ana Mora, RUT 14. 029. 171-4,  Dg: Fractura.", "029"),
    ("Correo: tomas.munozSsalud cl", "munozSsalud"),
])
def test_unlabelled_identifiers_are_hidden(text, leak):
    assert leak not in _out(text)


@pytest.mark.parametrize("text,kept", [
    ("Médico tratante: Dr. Andrés Valenzuela Ortiz RUT: 9.876.543-2", "Valenzuela"),
    ("Paciente Diabético Tipo 2 insulinorrequiriente.", "Diabético Tipo 2"),
    ("Signo de Murphy positivo. Escala de Glasgow 15.", "Murphy"),
    ("Plaquetas 245.000 /uL, leucocitos 7.200 /uL.", "245.000"),
])
def test_clinical_text_and_professionals_are_kept(text, kept):
    assert kept in _out(text)


def test_a_patient_repeated_across_pages_and_documents():
    case = next(c for c in corpus(8) if c["kind"] == "interconsulta")
    out = anonymize_document(document(case), {"region": "CL"})["text"]
    for item in case["pii"]:
        assert not present(item["value"], item["category"], out), item["category"]
