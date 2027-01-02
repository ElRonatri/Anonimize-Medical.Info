from pathlib import Path

import pytest

from anonymizer import anonymize_document, load_bytes, load_text
from anonymizer.lang import detect_language

ES_TEXT = """HOSPITAL CLÍNICO SAN JOSÉ
EPICRISIS
Nombre: JUAN CARLOS PÉREZ GONZÁLEZ   RUT: 12.345.678-9   Edad: 54 años
Fecha de nacimiento: 03/04/1970   Sexo: Masculino
Ficha clínica N° 0045821
Dirección: Av. Los Leones 1234, Providencia
Teléfono: +56 9 8765 4321   Email: jcperez@gmail.com
Madre: María Gómez
Médico tratante: Dr. Roberto Soto Muñoz

ANAMNESIS
Paciente de 54 años, el Sr. Pérez consulta por dolor torácico.
Ingresa el 12/05/2024. Hemoglobina 13.5 g/dL, plaquetas 250.000.
Juan refiere tabaquismo. Controlar con Dr. Soto en 2 semanas.
"""

EN_TEXT = """DISCHARGE SUMMARY
Patient Name: Smith, John A.    MRN: 00482913    DOB: March 14, 1962
Address: 1452 Maple Avenue, Springfield, IL 62704
Phone: (217) 555-0143    SSN: 123-45-6789
Emergency Contact: Mary Smith
Attending Physician: Dr. Emily Chen
Mr. Smith is a 62 y/o male. John reports chest pain. Glucose 98 mg/dL.
Rose petals; rose was found. Admitted 05/02/2024.
"""

SENSITIVE_ES = ["JUAN", "PÉREZ", "Pérez", "GONZÁLEZ", "12.345.678-9", "03/04/1970", "0045821",
                "Leones", "8765", "jcperez", "María Gómez", "Juan refiere"]
SENSITIVE_EN = ["Smith", "John", "00482913", "March 14, 1962", "Maple", "555-0143",
                "123-45-6789", "Mary"]


def run(text, **options):
    return anonymize_document(load_text(text), options)


@pytest.mark.parametrize("fmt", ["markdown", "text"])
def test_spanish_patient_data_removed(fmt):
    result = run(ES_TEXT, output_format=fmt)
    for value in SENSITIVE_ES:
        assert value not in result["text"], value
    assert result["language"] == "es"
    assert "[PACIENTE_1]" in result["text"]
    # Información clínica intacta
    assert "Hemoglobina 13.5 g/dL" in result["text"]
    assert "plaquetas 250.000" in result["text"]
    assert "12/05/2024" in result["text"]  # fechas clínicas se conservan por defecto
    assert "54 años" in result["text"]


def test_professionals_are_optional():
    kept = run(ES_TEXT)
    assert "Roberto Soto Muñoz" in kept["text"]
    removed = run(ES_TEXT, anonymize_professionals=True)
    assert "Soto" not in removed["text"]
    assert "[PROFESIONAL_1]" in removed["text"]
    assert "ANAMNESIS" in removed["text"]


def test_english_document():
    result = run(EN_TEXT, anonymize_professionals=True)
    assert result["language"] == "en"
    for value in SENSITIVE_EN + ["Emily", "Chen"]:
        assert value not in result["text"], value
    assert "[PATIENT_1]" in result["text"]
    assert "rose was found" in result["text"]  # palabra común en minúscula no se toca
    assert "Glucose 98 mg/dL" in result["text"]


def test_all_dates_option():
    result = run(ES_TEXT, anonymize_all_dates=True)
    assert "12/05/2024" not in result["text"]
    assert "[FECHA_1]" in result["text"]


def test_tag_style_and_consistency():
    result = run(ES_TEXT, replacement_style="tag", output_format="text")
    assert "[PACIENTE]" in result["text"]
    assert "_1]" not in result["text"]
    patient = next(e for e in run(ES_TEXT)["entities"] if e["category"] == "PATIENT")
    assert patient["count"] >= 3  # nombre rotulado + "Sr. Pérez" + "Juan refiere"


def test_exclusion_and_custom_terms():
    result = run(ES_TEXT, exclude=["María Gómez"], custom_terms=["Providencia", "San José"])
    assert "María Gómez" in result["text"]
    assert "San José" not in result["text"]
    assert "[OCULTO_1]" in result["text"]


def test_language_override_changes_placeholders():
    result = run(ES_TEXT, language="en")
    assert "[PATIENT_1]" in result["text"]


def test_accent_insensitive_propagation():
    text = "Paciente: José Muñoz\nEl paciente JOSE MUNOZ fue dado de alta. Control Sr. Munoz."
    result = run(text, output_format="text")
    assert "JOSE" not in result["text"] and "Munoz" not in result["text"]


def test_lowercase_words_not_redacted():
    text = "Nombre: Rosa Blanco\nPiel blanco rosa, sin lesiones. La Sra. Blanco refiere mejoría."
    result = run(text, output_format="text")
    assert "Piel blanco rosa" in result["text"]
    assert "Sra. Blanco" not in result["text"]


def test_lab_values_untouched():
    text = ("Nombre: Ana Ruiz\nHemograma: Hb 12.1 g/dL; Leucocitos 7.500/mm3; Plaquetas 1.234.567\n"
            "PA 120/80 mmHg. FC 78 lpm. Sat 98%. Glicemia 105 mg/dL a las 10:30.")
    result = run(text, output_format="text")
    for value in ["12.1", "7.500", "120/80", "10:30", "105 mg/dL", "1.234.567"]:
        assert value in result["text"], value


def test_detect_language():
    assert detect_language("El paciente presenta dolor y fiebre de 3 días") == "es"
    assert detect_language("The patient reports pain and fever for 3 days") == "en"


def test_pdf_with_tables(tmp_path: Path):
    reportlab = pytest.importorskip("reportlab")  # noqa: F841
    import sys

    sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "scripts"))
    import make_samples

    pdf = tmp_path / "es.pdf"
    make_samples.epicrisis_es(pdf)
    result = anonymize_document(load_bytes(pdf.name, pdf.read_bytes()), {"anonymize_professionals": True})
    text = result["text"]
    assert result["pages"] == 2
    for value in ["ROJAS", "Rojas", "María", "15.234.567-K", "21/08/1985", "778201", "Acacias",
                  "7123", "mf.rojas", "Pedro", "Valenzuela", "9.876.543-2"]:
        assert value not in text, value
    assert "| Hemoglobina | 12.8 | g/dL | 12.0 - 16.0 |" in text
    assert text.count("Página") == 2  # sólo los separadores; el pie "Página N" se elimina

    pdf_en = tmp_path / "en.pdf"
    make_samples.lab_report_en(pdf_en)
    result = anonymize_document(load_bytes(pdf_en.name, pdf_en.read_bytes()))
    assert result["language"] == "en"
    for value in ["Johnson", "Robert", "55120934", "07/19/1958", "Oak Street", "555-0199"]:
        assert value not in result["text"], value
    assert "| Glucose | 142 | H | 70-99 mg/dL |" in result["text"]


def test_invalid_file_type():
    from anonymizer import ExtractionError

    with pytest.raises(ExtractionError):
        load_bytes("foto.png", b"\x89PNG....")


def test_ip_at_end_of_sentence():
    result = run("Paciente: Ana Ruiz\nAcceso desde 10.0.12.7. Revisar 192.168.1.20 y 10.0.0.300.", output_format="text")
    assert "10.0.12.7" not in result["text"] and "192.168.1.20" not in result["text"]
    assert "10.0.0.300" in result["text"]  # no es una IP válida


def test_aggressive_numbers_do_not_override_recognized_data():
    text = "Nombre: Ana Ruiz\nFicha clínica N° 0098123\nPlaquetas 1.234.567"
    result = run(text, output_format="text", aggressive_numbers=True)
    assert "[N_FICHA_1]" in result["text"]
    assert "[NUMERO_1]" in result["text"] and "1.234.567" not in result["text"]


# --------------------------------------------------------------------------- palabras a censurar

CENSOR_TEXT = ("Paciente: Juan Pérez Soto\nRUT: 15.234.567-K\nCorreo: jp@correo.cl\n"
               "Juan visitó a Juanita. Ficha 12345678 y 123456789. Derivado a Clínica Los Andes.")


def test_custom_terms_are_hidden_in_addition_to_automatic_detection():
    out = anonymize_document(load_text(CENSOR_TEXT), {"custom_terms": ["clinica los andes"],
                                                      "output_format": "text", "region": "CL"})["text"]
    assert "Clínica Los Andes" not in out and "[OCULTO_1]" in out
    assert "Pérez" not in out and "15.234.567-K" not in out and "jp@correo.cl" not in out  # automático sigue


def test_only_custom_hides_exactly_the_list():
    result = anonymize_document(load_text(CENSOR_TEXT), {
        "custom_terms": ["Juan", "12345678", "CLINICA LOS ANDES"], "only_custom": True,
        "output_format": "text", "region": "CL"})
    out = result["text"]
    # Sólo la lista: palabra completa, sin importar mayúsculas ni tildes.
    assert "Juanita" in out and "123456789" in out  # no son la palabra completa
    assert "Clínica Los Andes" not in out and "12345678 " not in out
    # Nada automático: el resto queda visible.
    assert "Pérez Soto" in out and "15.234.567-K" in out and "jp@correo.cl" in out
    assert {e["category"] for e in result["entities"]} == {"CUSTOM"}


def test_only_custom_with_empty_list_hides_nothing():
    result = anonymize_document(load_text(CENSOR_TEXT), {"only_custom": True, "output_format": "text"})
    assert result["replacements"] == 0 and result["text"].strip() == CENSOR_TEXT.strip()


def test_only_custom_respects_restored_values():
    out = anonymize_document(load_text(CENSOR_TEXT), {
        "custom_terms": ["Juan", "Juanita"], "only_custom": True, "exclude": ["Juanita"],
        "output_format": "text"})["text"]
    assert "Juanita" in out and "Juan visitó" not in out


def test_equals_separator_for_labels_preserves_clinical_equations():
    text = (
        "Nombre= Paula Catalina González\n"
        "RUT= 13.775.513-0\n"
        "Fecha de nacimiento= 21/08/1985\n"
        "Paciente = Luis Soto Edad = 45 años\n"
        "Teléfono= +56 9 7123 4567\n"
        "Dirección= Av. Los Leones 1234\n"
        "pH = 7.35 · PaCO2 = 40 · Hb = 13.2 · Na= 139 · K= 4.1\n"
    )
    out = anonymize_document(load_text(text), {"output_format": "text", "region": "CL"})["text"]
    for leaked in ("Paula", "Catalina", "González", "13.775.513-0", "21/08/1985",
                   "Luis", "Soto", "7123 4567", "Los Leones 1234"):
        assert leaked not in out, f"Fugó {leaked!r} en:\n{out}"
    for clinical in ("45 años", "pH = 7.35", "PaCO2 = 40", "Hb = 13.2", "Na= 139", "K= 4.1"):
        assert clinical in out, f"Se perdió valor clínico {clinical!r} en:\n{out}"



@pytest.mark.parametrize("line,leaks,clinical", [
    ("Domicilio= Los Aromos 1234 Hb= 13.2", ["Aromos", "1234"], "Hb= 13.2"),
    ("Nombre= Paula Soto pH = 7.35", ["Paula", "Soto"], "pH = 7.35"),
    ("RUT= 13.775.513-0 K= 4.1", ["13.775.513-0"], "K= 4.1"),
    ("Teléfono= +56 9 7123 4567 Na=139", ["7123 4567"], "Na=139"),
    ("Dirección: Los Leones 1234 PaCO2=40", ["Leones"], "PaCO2=40"),
    ("Domicilio= Los Aromos 1234 T°=37,2", ["Aromos", "1234"], "T°=37,2"),
    ("Domicilio= Los Aromos 1234 SatO2=98%", ["Aromos", "1234"], "SatO2=98%"),
    ("Domicilio: Los Aromos 1234 Na+=139", ["Aromos", "1234"], "Na+=139"),
    ("Domicilio: Los Aromos 1234 K+=4,1", ["Aromos", "1234"], "K+=4,1"),
    ("Domicilio: Los Aromos 1234 SpO₂=98%", ["Aromos", "1234"], "SpO₂=98%"),
    ("Domicilio: Los Aromos 1234 Tº=37,2", ["Aromos", "1234"], "Tº=37,2"),
])
def test_an_equation_after_a_sensitive_field_is_kept(line, leaks, clinical):
    out = anonymize_document(load_text(line), {"output_format": "text", "region": "CL"})["text"]
    for leak in leaks:
        assert leak not in out, out
    assert clinical in out, out


@pytest.mark.parametrize("line", ["Domicilio: Los Aromos 1234 Depto=503, Providencia",
                                  "Domicilio: Los Aromos 1234 Block=2, Providencia",
                                  "Domicilio: Los Aromos 1234 Piso=5, Providencia",
                                  "Domicilio: Los Aromos 1234 Depto.=503, Providencia",
                                  "Domicilio: Los Aromos 1234 Interior=403, Providencia",
                                  "Domicilio: Los Aromos 1234 CP=7500000, Providencia",
                                  # revisión de Codex 8bb6657: otro campo del domicilio con «=»
                                  "Domicilio: Los Aromos 1234 Código postal=7500000",
                                  "Domicilio: Los Aromos 1234 Unidad=905"])
def test_an_address_part_with_equals_is_not_a_lab_result(line):
    out = anonymize_document(load_text(line), {"output_format": "text", "region": "CL"})["text"]
    for leak in ("Aromos", "503", "=2", "=5", "403", "7500000", "Providencia", "905"):
        assert leak not in out, out


@pytest.mark.parametrize("line", ["Código postal: 7500000", "Código postal=7500000", "Zip code: 94110"])
def test_a_postal_code_alone_is_hidden_with_its_label(line):
    # revisión de Codex 8bb6657: un valor de domicilio sin letras no se registraba y quedaba visible
    out = anonymize_document(load_text(line + "\nPA 120/80 mmHg\nHb=13.2"), {"output_format": "text", "region": "CL"})
    assert line.split()[-1].lstrip(":=") not in out["text"], out["text"]
    assert "PA 120/80 mmHg" in out["text"] and "Hb=13.2" in out["text"]


@pytest.mark.parametrize("result", ["Cl-=103", "HCO3-=24", "Cl−=103", "HCO3⁻=24", "Na+=139"])
def test_a_result_with_a_charge_after_the_address_is_kept(result):
    """Revisión de Codex aa02ac8 (#27 rules.py:262): el cloruro y el bicarbonato se perdían."""
    out = anonymize_document(load_text(f"Domicilio: Los Aromos 2345 {result}\nPA 120/80", "x.txt"),
                             {"region": "CL", "output_format": "text"})["text"]
    assert result in out and "Aromos" not in out and "2345" not in out, out
