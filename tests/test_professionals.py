"""Nombres de profesionales: ni se filtran como pacientes ni quedan visibles si se anonimizan."""

from __future__ import annotations

import pytest

from anonymizer import anonymize_document, load_text
from anonymizer.detector import Options, Redactor, build_knowledge

PATIENT = "Paciente: María José González Pérez\n"


def run(text: str, professionals: bool) -> str:
    result = anonymize_document(load_text(PATIENT + text), {"anonymize_professionals": professionals,
                                                            "region": "CL"})
    return result["text"]


# --------------------------------------------------------------------------- apellido compartido

def test_doctor_sharing_the_patient_surname_is_not_a_patient():
    text = "Médico tratante: Dr. Pedro González Salinas\nControl con Dr. González en 1 semana."
    off = run(text, False)
    assert "Dr. Pedro González Salinas" in off and "Dr. González en" in off
    on = run(text, True)
    assert "PACIENTE_1] Salinas" not in on and "Dr. [PROFESIONAL_1] en" in on
    assert on.count("[PROFESIONAL_1]") == 2


def test_patient_surname_alone_is_still_hidden():
    text = "Dr. Pedro González Salinas.\nLa paciente González refiere dolor."
    for professionals in (False, True):
        out = run(text, professionals)
        assert "paciente [PACIENTE_1] refiere" in out


def test_patient_full_name_is_never_unhidden_after_a_role_word():
    """Seguro: sólo un apellido suelto queda visible por contexto, nunca el nombre completo."""
    out = run("Residente María José González Pérez ingresa a sala.", False)
    assert "González" not in out and "María José" not in out


# --------------------------------------------------------------------------- formas de nombrarlos

@pytest.mark.parametrize("text,count", [
    ("Evaluado por Dr. P. Salinas y Dra. A. Rojas.", 2),
    ("Enfermera Ana Rojas Lillo administra tratamiento.\nKinesióloga Carla Muñoz Vera realiza KTR.", 2),
    ("Nutricionista Paula Soto Díaz indica régimen.", 1),
    ("EU Ana Rojas, TENS Luis Vera, Dr(a). Carla Muñoz, Psicóloga Inés Mora, Interno Diego Lagos.", 5),
    ("MÉDICO TRATANTE: DR. PEDRO SALINAS MORA", 1),
    ("Evaluado por: Ana Rojas Lillo\nVisado por: Luis Vera Soto", 2),
])
def test_professional_forms_are_anonymized_when_asked(text, count):
    out = run(text, True)
    assert all(f"[PROFESIONAL_{n}]" in out for n in range(1, count + 1)), out
    for leaked in ("Salinas", "Rojas", "Muñoz", "Soto Díaz", "Lagos", "SALINAS", "Vera"):
        assert leaked not in out, out
    assert "[PACIENTE_2]" not in out


def test_signature_block_is_a_professional_not_a_patient():
    signature = "\nNombre: Pedro Salinas Mora\nMédico Cirujano\n"
    assert "Pedro Salinas Mora" in run(signature, False)
    on = run(signature, True)
    assert "[PROFESIONAL_1]" in on and "[PACIENTE_2]" not in on and "Salinas" not in on


def test_bare_signature_line_is_anonymized_when_asked():
    on = run("\nPedro Salinas Mora\nMédico Cirujano - Medicina Interna\n", True)
    assert "Salinas" not in on and "[PROFESIONAL_1]" in on


def test_prose_after_a_role_word_is_not_a_signature():
    """"Médico indica reposo" no es una línea de firma: el nombre anterior sigue oculto."""
    out = run("Nombre: Juana Paz Riquelme\nMédico indica reposo absoluto.", False)
    assert "Riquelme" not in out


def test_pdf_locate_uses_the_same_decision():
    text = PATIENT + "Control con Dr. González en 1 semana."
    opts = Options.from_dict({"anonymize_professionals": True})
    redactor = Redactor(build_knowledge(text, opts, "es"), opts, "es")
    redactor.redact(text)
    spans = redactor.locate("Control con Dr. González en 1 semana.")
    assert [p for _, _, p in spans] == ["[PROFESIONAL_1]"]
