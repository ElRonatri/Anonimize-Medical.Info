"""Calles sin etiqueta y NASS (revisión de Codex 8bb6657: MEDDOCAN calles 250/413 e ID de aseguramiento
1/198 en test). Reglas diseñadas con train; datos inventados con la misma forma."""

from __future__ import annotations

import pytest

from anonymizer import load_text
from anonymizer.pipeline import anonymize_document


def _out(text: str, region: str = "ES") -> str:
    return anonymize_document(load_text(text, "x.txt"), {"region": region, "output_format": "text"})["text"]


@pytest.mark.parametrize("street", [
    "Calle Antracita 7, 4 Izq", "Paseo Vall d´Hebron, 119-129", "Paseo de la Casilla 27, 6 B",
    "c/ Santa Teresa de Jesús, 8", "Avda. Collado De Tirobarra, 3, 2 C", "C/ Cruz del Rayo, 16, 1 C",
    "Calle de Verín, 19, 1B", "Av. Embajadores 23, 5D", "Calle Montevideo,66", "Avenida de Córdoba s/n",
    "Calle Tudela, 27, 4 der.", "C/. Postas, 8", "Plaza de la Encarnación, 32", "Glorieta de Bilbao, 4",
    "Travesía del Sol, 12", "Rúa do Vilar, 18", "Carrer de Balmes, 150", "Ctra. de Valencia, 21",
])
def test_an_unlabelled_street_is_hidden_with_its_floor_and_door(street):
    out = _out(f"Remitido por: Dra. Ana Gil Soto {street} 28036 Madrid. Control en 3 días.")
    assert street not in out and "Control en 3 días" in out, out
    # ningún resto del número, piso o puerta
    tail = street.split()[-1].strip(".,")
    assert f" {tail}" not in out.split("Soto")[-1].split("28036")[0] if "Soto" in out else True


@pytest.mark.parametrize("line", ["NASS: 26 63514095.", "NASS: 26 37482910 04.", "NASS: 55-55012378-99.",
                                  "NUSS: 28 12345678 90", "Nº de afiliación: 28/12345678/90"])
def test_the_social_security_number_is_hidden(line):
    out = _out(line + "\nPA 120/80 mmHg")
    digits = "".join(c for c in line if c.isdigit())
    assert not any(part in out for part in line.split()[-1].strip(".").split("-")), out
    assert digits[-8:] not in "".join(c for c in out if c.isdigit()), out
    assert "PA 120/80 mmHg" in out


@pytest.mark.parametrize("text", ["Bloqueo AV grado 2 intermitente.", "Calle Sol 12, 3 a 5 veces al día",
                                  "Se indica paseo de 30 minutos diarios.", "Plaza 2 días de reposo"])
def test_clinical_text_near_street_words_is_kept(text):
    out = _out(text)
    for kept in ("grado 2", "5 veces", "30 minutos", "2 días"):
        if kept in text:
            assert kept in out, out


@pytest.mark.parametrize("line", ["domicilio= calle los aromos 2978 casa 25, ñuñoa",
                                  "direccion - pasaje el roble 4042, block 8, concepción",
                                  "vive en calle los aromos 4851, rancagua"])
def test_a_lowercase_street_is_still_hidden(line):
    out = _out(line + "\nPCR 12.4 mg/L", region="CL")
    assert "aromos" not in out and "roble" not in out and "PCR 12.4 mg/L" in out, out


@pytest.mark.parametrize("text, hidden", [
    ("Remitido por: Dra. Begoña Zalba Etayo Avda. San Juan Bosco, no 15 Hospital Clínico 50009 Zaragoza",
     ["Begoña", "Zalba", "Etayo", "Bosco"]),
    ("Remitido por: Dr. Luis Moyano Calvo C/ Eduardo Rivas, 3 28018 Madrid.", ["Moyano", "Calvo", "Rivas"]),
])
def test_when_two_data_touch_the_one_that_loses_is_not_left_visible(text, hidden):
    out = anonymize_document(load_text(text, "x.txt"), {"region": "ES", "output_format": "text",
                                                        "anonymize_professionals": True})["text"]
    assert not any(h in out for h in hidden), out


def test_the_remainder_of_a_losing_span_is_trimmed_and_never_a_single_character():
    from anonymizer.detector import Redactor, Span

    text = "xx Ana Gil, Calle Sol 12"
    spans = [Span(3, 14, "PERSON", "p"), Span(12, 24, "ADDRESS", "a"), Span(2, 12, "ID", "i")]
    got = [(text[s.start:s.end], s.category) for s in Redactor._resolve(text, spans)]
    assert got == [("Ana Gil", "PERSON"), ("Calle Sol 12", "ADDRESS")], got


@pytest.mark.parametrize("text, kept, hidden", [
    ("Calle Norte 1234, 5 U de insulina", "5 U de insulina", "Norte"),
    ("Calle Norte 1234, 2 L de oxígeno", "2 L de oxígeno", "Norte"),
    ("Calle Sol 12 5U de insulina", "5U de insulina", "Sol 12"),
    ("Calle de 9 de Julio 4532\nPA 120/80", "PA 120/80", "Julio"),
    ("Avenida 21 de Mayo 1250, 3 B", "", "Mayo"),
    ("Calle Los Aromos 1234 de Ñuñoa", "", "1234"),
])
def test_doses_after_a_street_are_kept_and_a_date_in_the_street_name_is_hidden(text, kept, hidden):
    """Revisión de Codex aa02ac8 (#39 rules.py:315 y :320)."""
    out = _out(text, region="CL")
    assert kept in out and hidden not in out, out
