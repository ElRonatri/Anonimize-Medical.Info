"""Caracteres invisibles, de ancho completo y tildes separadas (NFD) no deben dejar datos a la vista.

Un espacio de ancho cero dentro de un RUT, un guion suave en un apellido o una tilde separada
(texto copiado de la web, de Word o de un PDF) no se ven, pero cortaban las reglas del detector.
"""
from __future__ import annotations

import pytest

from anonymizer import load_text
from anonymizer.document import Block, clean_text, clean_with_map
from anonymizer.pipeline import anonymize_document
from anonymizer.redact_pdf import Box, PageMap, _line_join

ZW = "\u200b"
CASES = {
    # caso: (texto de entrada, lo que no debe quedar a la vista, dato clínico que se conserva)
    "rut_zwsp": (f"RUT: 12.3{ZW}45.678-5\nDiagnóstico: Neumonía", ["45.678", "12.3"], "Neumonía"),
    "prose_zwsp": (f"Se adjuntan antecedentes de Ju{ZW}an Pé{ZW}rez Soto, RUT 12.345.678-5.\nPA 120/80 mmHg",
                   ["Ju", "rez Soto", "Pérez"], "PA 120/80 mmHg"),
    "label_zwsp": (f"Paciente: Ju{ZW}an Pé{ZW}rez Soto\nGlucosa 92 mg/dL", ["Ju", "rez", "Soto"], "Glucosa 92 mg/dL"),
    "soft_hyphen": ("Paciente: Mar\u00adía Gonzá\u00adlez\nRUT: 12.345.678-5", ["Mar", "lez"], None),
    "word_joiner_email": ("Correo: juan\u2060.perez@mail.cl\nHTA", ["juan", "perez"], "HTA"),
    "bom_name": ("\ufeffPaciente: Rosa Elvira Muñoz\nHTA", ["Rosa", "Muñoz"], "HTA"),
    "nfd_name": ("Paciente: Jose\u0301 Nu\u0301n\u0303ez\nHTA", ["Jos", "ez"], "HTA"),
    "bidi_rut": ("RUT: \u202a12.345.678-5\u202c\nHTA", ["345.678"], "HTA"),
    "fullwidth_rut": ("RUT: １２.３４５.６７８-５\nHTA", ["３４５", "345.678"], "HTA"),
}


def _visible(text: str) -> str:
    """Lo que ve quien lee: sin invisibles y con las tildes compuestas."""
    return clean_text(text)


@pytest.mark.parametrize("case", sorted(CASES))
def test_invisible_characters_do_not_leave_data_visible(case):
    source, leaks, clinical = CASES[case]
    out = anonymize_document(load_text(source, "x.txt"), {"region": "CL"})["text"]
    visible = _visible(out)
    for leak in leaks:
        assert leak not in visible, f"{case}: quedó {leak!r} en {out!r}"
    if clinical:
        assert clinical in visible


@pytest.mark.parametrize("case", sorted(CASES))
def test_the_raw_source_fails_the_control(case):
    # control: sin anonimizar, la fuga se ve (la prueba de arriba sí detectaría una fuga)
    source, leaks, _ = CASES[case]
    assert any(leak in _visible(source) for leak in leaks)


def test_clean_text_rules():
    assert clean_text(f"a{ZW}b\u00adc\u2060d\ufeffe\u200ef") == "abcdef"
    assert clean_text("１２３ＡＢＣ\u3000x") == "123ABC x"
    assert clean_text("Jose\u0301") == "José"
    assert clean_text("línea\u2028otra") == "línea otra"
    plain = "Paciente: José Núñez, PA 120/80 mmHg, SatO2 98 %, 37,5 °C"
    assert clean_text(plain) is plain  # sin cambios: el mismo objeto (camino rápido)


def test_clean_with_map_points_each_character_to_its_source():
    text = f"Ju{ZW}an Jose\u0301"
    cleaned, index = clean_with_map(text)
    assert cleaned == "Juan José"
    assert [text[i] for i in index] == list("Juan Jos") + ["e"]
    assert clean_with_map("sin cambios") == ("sin cambios", list(range(11)))


def test_blocks_are_cleaned_when_created():
    assert Block("line", text=f"Ju{ZW}an").text == "Juan"
    assert Block("table", rows=[[f"1{ZW}2", "Ｘ"]]).rows == [["12", "X"]]


def test_pdf_page_map_keeps_one_box_per_visible_character():
    boxes = [Box(float(i), 0.0, float(i) + 1, 10.0) for i in range(6)]
    page_map = PageMap()
    _line_join(page_map, [(f"Ju{ZW}an\u00ad", boxes, 0.0), (ZW, [Box(9.0, 0, 9.5, 10)], 0.0)])
    assert page_map.text == "Juan\n"
    assert [b.x0 for b in page_map.boxes[:4]] == [0.0, 1.0, 3.0, 4.0]
