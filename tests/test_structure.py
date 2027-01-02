"""Analizador estructural (fase 1a de docs/arquitectura-deteccion-v2.md). Datos inventados.

Cada prueba de continuación tiene su control negativo: un dato clínico tras la etiqueta de domicilio
nunca entra en el campo."""

from __future__ import annotations

import pytest

from anonymizer import structure

CLINICAL = {"glucosa", "neumonia", "neumonía", "atorvastatina", "hta", "hemoglobina"}


def _fields(text: str, pages=(0,)):
    return structure.analyze(text, pages, lambda w: w in CLINICAL).fields


def _values(text: str, pages=(0,)):
    f = next(f for f in _fields(text, pages) if f.kind == "address")
    return [text[a:b] for a, b in f.segments], f


@pytest.mark.parametrize("text,expected", [
    ("DOMICILIO : AV.\nLos Aromos\n2345, Depto 601, Providencia\nDiagnóstico: HTA",
     ["AV.", "Los Aromos", "2345, Depto 601, Providencia"]),
    ("DOMICILIO : AV.\nLos Aromos\n2345 Providencia", ["AV.", "Los Aromos", "2345 Providencia"]),
    ("DOMICILIO : AV.\nLos Aromos\nN° 2345, Providencia", ["AV.", "Los Aromos", "N° 2345, Providencia"]),
    ("DOMICILIO : AV.\nLos Aromos\n2345 - Providencia", ["AV.", "Los Aromos", "2345"]),
    ("DOMICILIO : AV.\nPEDRO DE VALDIVIA 2552, BLOCK 1, PUENTE ALTO\nControl en 3 días",
     ["AV.", "PEDRO DE VALDIVIA 2552, BLOCK 1, PUENTE ALTO"]),
    ("DOMICILIO : AV.\n\nBRASIL 1234\nDiagnóstico: HTA", ["AV.", "BRASIL 1234"]),
    ("Domicilio: Los Aromos 1234\nDepto 503, Providencia\nGlucosa 92 mg/dL",
     ["Los Aromos 1234", "Depto 503, Providencia"]),
    ("Domicilio: Los Aromos 1234\nProvidencia\nControl", ["Los Aromos 1234", "Providencia"]),
])
def test_an_address_continues_by_shape_not_by_a_fixed_number_of_lines(text, expected):
    assert _values(text)[0] == expected


@pytest.mark.parametrize("line", ["Domicilio: Av. Los Aromos 2345 Na+=139", "Domicilio: Av. Los Aromos 2345 K+=4,1",
                                  "Domicilio: Av. Los Aromos 2345 SpO₂=98%\nDepto 5"])
def test_a_result_on_the_first_line_closes_the_address(line):
    # revisión de Codex 8bb6657 (structure.py:163)
    values, f = _values(line)
    assert values == ["Av. Los Aromos 2345"] and not f.ambiguous, values


def test_a_result_on_the_house_line_closes_the_segment():
    values, _ = _values("DOMICILIO : AV.\nLos Aromos\n2345 Providencia Hb=13.2")
    assert values == ["AV.", "Los Aromos", "2345 Providencia"]


@pytest.mark.parametrize("line", ["Glucosa 92 mg/dL", "PA 120/80 mmHg", "Atorvastatina 20 mg en la noche",
                                  "Diagnóstico: Neumonía", "38,5 °C axilar", "2 comprimidos cada 8 horas",
                                  "## Indicaciones", "Cama 2: Luis Soto", "| Luis | HTA |"])
def test_clinical_lines_and_other_fields_never_join_the_address(line):
    values, f = _values(f"DOMICILIO : AV.\n{line}")
    assert values == ["AV."], values
    assert not f.ambiguous


def test_the_limit_of_lines_marks_the_field_as_ambiguous():
    text = "Domicilio: Av.\nLos Aromos\n2345\nDepto 601\nBlock 4\nTorre 2\nCasa 9\nPiso 3"
    values, f = _values(text)
    assert len(values) == structure.MAX_FIELD_LINES and f.ambiguous and f.closed_by == "limit"


def test_a_field_does_not_cross_a_page_without_review():
    text = "Domicilio: Los Aromos 1234\nDepto 503"
    values, f = _values(text, (0, text.index("Depto")))
    assert values == ["Los Aromos 1234"] and f.ambiguous and f.closed_by == "page"


def test_a_label_alone_takes_the_next_line_and_same_line_labels_are_separate():
    fields = _fields("Paciente:\nAna Pérez Soto\nNombre: Ana Pérez   RUT: 13.775.513-0")
    text = "Paciente:\nAna Pérez Soto\nNombre: Ana Pérez   RUT: 13.775.513-0"
    got = [(f.kind, [text[a:b] for a, b in f.segments]) for f in fields]
    assert got == [("name", ["Ana Pérez Soto"]), ("name", ["Ana Pérez"]), ("id", ["13.775.513-0"])]


def test_positions_point_to_the_original_text():
    text = "**Domicilio:** Pasaje Ñuble 45\n  Depto 7, Ñuñoa"
    for f in _fields(text):
        for a, b in f.segments:
            assert text[a:b].strip() == text[a:b] and text[a:b]


def test_lines_sections_and_records():
    text = "DATOS DEL PACIENTE\nNombre: Ana\n## Diagnóstico\nHTA\nCama 1: Ana | HTA\nCama 2: Luis | DM2\n"
    lay = structure.analyze(text)
    kinds = [ln.kind for ln in lay.lines]
    assert kinds == ["heading", "label", "heading", "heading", "record", "record", "blank"]
    assert [s.kind for s in lay.sections] == ["personal", "clinical", "unknown"]
    assert [text[r.start:r.end].split("\n")[0] for r in lay.records] == ["Cama 1: Ana | HTA", "Cama 2: Luis | DM2"]


@pytest.mark.parametrize("result", ["Cl-=103", "HCO3-=24", "Cl−=103", "HCO3⁻=24"])
def test_a_result_with_a_negative_charge_closes_the_address(result):
    """Revisión de Codex aa02ac8 (#35): «Cl-=103» quedaba dentro del domicilio."""
    text = f"Domicilio: Av. Los Aromos 2345 {result}"
    layout = structure.analyze(text, [0], lambda w: False)
    assert [text[a:b] for f in layout.fields for a, b in f.segments] == ["Av. Los Aromos 2345"]
