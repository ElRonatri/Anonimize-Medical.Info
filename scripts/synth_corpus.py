"""Corpus de documentos clínicos SINTÉTICOS con sus datos personales anotados.

Todos los datos son inventados (combinaciones al azar de nombres comunes, RUT con dígito
verificador válido pero generados al azar, teléfonos, correos y direcciones ficticias). Sirve para
medir la detección por categoría (sensibilidad, precisión, falsos negativos) sin usar documentos
reales.

Cada caso:
    {"id", "kind", "pages": [texto de cada página], "pii": [{"category", "value"}],
     "clinical": [valores clínicos que deben conservarse]}

Uso:
    python scripts/synth_corpus.py                       # imprime un resumen
    python scripts/synth_corpus.py --jsonl salida.jsonl  # escribe el corpus
El corpus es determinista (semilla fija): el mismo código produce el mismo corpus.
"""

from __future__ import annotations

import argparse
import json
import random
import sys
from typing import Any

SEED = 20261231

FIRST = ["Juan", "María", "José", "Ana", "Luis", "Carmen", "Pedro", "Rosa", "Francisco", "Isabel",
         "Diego", "Valentina", "Matías", "Camila", "Sebastián", "Fernanda", "Tomás", "Javiera",
         "Cristóbal", "Antonia", "Ignacio", "Constanza", "Benjamín", "Catalina", "Joaquín", "Paula"]
LAST = ["González", "Muñoz", "Rojas", "Díaz", "Pérez", "Soto", "Contreras", "Silva", "Martínez",
        "Sepúlveda", "Morales", "Rodríguez", "López", "Fuentes", "Hernández", "Torres", "Araya",
        "Flores", "Espinoza", "Valenzuela", "Castillo", "Tapia", "Reyes", "Gutiérrez", "Castro",
        "Pizarro", "Álvarez", "Vásquez", "Sánchez", "Fernández", "Carrasco", "Cortés", "Herrera",
        "Núñez", "Jara", "Vergara", "Rivera", "Figueroa", "Riquelme", "Bravo"]
STREETS = ["Av. Los Leones", "Calle Las Acacias", "Pasaje El Roble", "Av. Pedro de Valdivia",
           "Calle Los Aromos", "Av. Grecia", "Pasaje Los Olmos", "Calle San Martín", "Av. Irarrázaval"]
COMMUNES = ["Providencia", "Ñuñoa", "Maipú", "La Florida", "Puente Alto", "Valparaíso", "Temuco",
            "Concepción", "Viña del Mar", "Rancagua"]
DOMAINS = ["correo.cl", "mail.com", "ejemplo.cl", "salud.cl"]
RELATIONS = ["hija", "hijo", "esposa", "esposo", "madre", "padre", "hermana", "hermano"]

LABS = [("Hemoglobina", "13.1", "g/dL"), ("Leucocitos", "7.200", "/uL"), ("Plaquetas", "245.000", "/uL"),
        ("Creatinina", "0.9", "mg/dL"), ("Glicemia", "98", "mg/dL"), ("Sodio", "139", "mEq/L"),
        ("Potasio", "4.1", "mEq/L"), ("PCR", "12.4", "mg/L"), ("TSH", "2.3", "uUI/mL"),
        ("HbA1c", "6.8", "%")]
DIAGNOSES = ["Neumonía adquirida en la comunidad", "Hipertensión arterial crónica",
             "Diabetes mellitus tipo 2", "Colecistitis aguda litiásica", "Insuficiencia cardíaca",
             "Infección urinaria baja", "Asma bronquial", "Fractura de radio distal"]
# Trampas: texto clínico con mayúsculas que parece un nombre y debe conservarse.
EPONYMS = ["Signo de Murphy positivo", "Enfermedad de Crohn en remisión", "Síndrome de Guillain Barré descartado",
           "Escala de Glasgow 15", "Maniobra de Valsalva negativa", "Enfermedad de Parkinson",
           "Paciente Diabético Tipo 2 insulinorrequiriente", "Hospital Padre Hurtado",
           "Test de Romberg negativo", "Bloqueo de Rama Derecha"]
MEDS = ["Losartán 50 mg cada 12 horas", "Metformina 850 mg con almuerzo", "Paracetamol 1 g cada 8 horas",
        "Amoxicilina 500 mg cada 8 horas por 7 días", "Atorvastatina 20 mg en la noche",
        "Salbutamol 2 puff cada 6 horas"]


def rut_dv(number: int) -> str:
    total, factor = 0, 2
    for d in reversed(str(number)):
        total += int(d) * factor
        factor = 2 if factor == 7 else factor + 1
    rest = 11 - total % 11
    return {11: "0", 10: "K"}.get(rest, str(rest))


class Gen:
    def __init__(self, seed: int):
        self.r = random.Random(seed)

    def person(self) -> dict[str, str]:
        r = self.r
        first = r.choice(FIRST)
        second = r.choice([f for f in FIRST if f != first]) if r.random() < 0.4 else ""
        last1, last2 = r.sample(LAST, 2)
        number = r.randint(5_000_000, 25_999_999)
        dv = rut_dv(number)
        return {"first": first, "second": second, "last1": last1, "last2": last2,
                "full": " ".join(p for p in (first, second, last1, last2) if p),
                "short": f"{first} {last1}", "number": str(number), "dv": dv}

    def rut(self, p: dict[str, str]) -> str:
        n, dv = p["number"], p["dv"]
        dotted = f"{int(n):,}".replace(",", ".")
        return self.r.choice([f"{dotted}-{dv}", f"{n}-{dv}", f"{dotted}-{dv.lower()}", f"{n}{dv}"])

    def phone(self) -> str:
        r = self.r
        a, b = r.randint(1000, 9999), r.randint(1000, 9999)
        return r.choice([f"+56 9 {a} {b}", f"+569{a}{b}", f"9 {a} {b}", f"(2) 2{r.randint(100, 999)} {b}",
                         f"+56 2 2{r.randint(100, 999)} {b}"])

    def email(self, p: dict[str, str]) -> str:
        user = self.r.choice([f"{p['first']}.{p['last1']}", f"{p['first'][0]}{p['last1']}",
                              f"{p['last1']}{self.r.randint(10, 99)}"])
        user = (user.lower().replace("á", "a").replace("é", "e").replace("í", "i").replace("ó", "o")
                .replace("ú", "u").replace("ñ", "n"))
        return f"{user}@{self.r.choice(DOMAINS)}"

    def address(self) -> str:
        r = self.r
        extra = r.choice(["", f", depto {r.randint(11, 99)}", f", block {r.randint(1, 9)}"])
        return f"{r.choice(STREETS)} {r.randint(100, 4999)}{extra}, {r.choice(COMMUNES)}"

    def date(self) -> str:
        r = self.r
        return f"{r.randint(1, 28):02d}/{r.randint(1, 12):02d}/{r.randint(1935, 2015)}"

    def labs(self, k: int) -> list[tuple[str, str, str]]:
        return self.r.sample(LABS, k)


def _case(cid: str, kind: str, pages: list[str], pii: list[tuple[str, str]], clinical: list[str]) -> dict[str, Any]:
    seen: set[tuple[str, str]] = set()
    items = []
    for cat, value in pii:
        if (cat, value) not in seen:
            seen.add((cat, value))
            items.append({"category": cat, "value": value})
    return {"id": cid, "kind": kind, "pages": pages, "pii": items, "clinical": clinical}


def epicrisis(g: Gen, cid: str) -> dict[str, Any]:
    """Ficha completa con etiquetas, menciones en el texto y un familiar."""
    p, rel, doc = g.person(), g.person(), g.person()
    rut, phone, email, addr, birth = g.rut(p), g.phone(), g.email(p), g.address(), g.date()
    relation = g.r.choice(RELATIONS)
    rel_name = f"{rel['first']} {p['last1']}" if g.r.random() < 0.5 else rel["short"]
    dx, meds = g.r.sample(DIAGNOSES, 2), g.r.sample(MEDS, 2)
    labs = g.labs(3)
    trap = g.r.choice(EPONYMS)
    name_line = g.r.choice([f"Nombre: {p['full']}", f"Paciente: {p['full']}", f"NOMBRE: {p['full'].upper()}"])
    page1 = "\n".join([
        "EPICRISIS",
        name_line,
        f"RUT: {rut}",
        f"Fecha de nacimiento: {birth}",
        f"Dirección: {addr}",
        f"Teléfono: {phone}",
        f"Correo: {email}",
        f"Ficha clínica: {g.r.randint(100000, 999999)}",
        "",
        "DIAGNÓSTICO DE EGRESO",
        f"1. {dx[0]}.",
        f"2. {dx[1]}.",
        "",
        "EVOLUCIÓN",
        f"Paciente ingresa por {dx[0].lower()}. {g.r.choice(['La Sra.', 'El Sr.', 'El paciente', 'La paciente'])} "
        f"{p['last1']} evoluciona favorablemente. {p['first']} tolera régimen al segundo día.",
        f"Acompaña su {relation} {rel_name}, quien recibe indicaciones.",
        f"Examen físico: {trap}.",
    ])
    page2 = "\n".join([
        "EXÁMENES",
        *[f"{n}: {v} {u}" for n, v, u in labs],
        "",
        "INDICACIONES AL ALTA",
        *[f"- {m}" for m in meds],
        f"Control en policlínico con Dr. {doc['short']} en 2 semanas.",
        f"Ante dudas, contactar al {phone}.",
    ])
    ficha = page1.split("Ficha clínica: ")[1].split("\n")[0]
    pii = [("PATIENT", p["full"]), ("PATIENT", p["last1"]), ("PATIENT", p["first"]), ("ID", rut),
           ("BIRTHDATE", birth), ("ADDRESS", addr), ("PHONE", phone), ("EMAIL", email), ("RECORD", ficha),
           ("PERSON", rel_name)]
    clinical = [dx[0], dx[1], *[f"{n}: {v} {u}" for n, v, u in labs], *meds, trap]
    return _case(cid, "epicrisis", [page1, page2], pii, clinical)


def lab_report(g: Gen, cid: str) -> dict[str, Any]:
    """Informe de laboratorio: tabla de resultados y encabezado repetido en cada página."""
    p = g.person()
    rut = g.rut(p)
    labs = g.labs(6)
    header = f"Laboratorio Clínico · Paciente: {p['full']} · RUT {rut}"
    pages = []
    for k in range(2):
        rows = labs[k * 3:(k + 1) * 3]
        pages.append("\n".join([header, "Examen | Resultado | Unidad",
                                *[f"{n} | {v} | {u}" for n, v, u in rows], f"Página {k + 1} de 2"]))
    pii = [("PATIENT", p["full"]), ("ID", rut)]
    return _case(cid, "laboratorio", pages, pii, [f"{n}" for n, _, _ in labs] + [v for _, v, _ in labs])


def multi_patient(g: Gen, cid: str) -> dict[str, Any]:
    """Listado de turno con varios pacientes en la misma página."""
    people = [g.person() for _ in range(4)]
    lines = ["ENTREGA DE TURNO · SALA 3"]
    pii: list[tuple[str, str]] = []
    clinical = []
    for bed, p in enumerate(people, start=1):
        rut = g.rut(p)
        dx = g.r.choice(DIAGNOSES)
        lines.append(f"Cama {bed}: {p['full']}, RUT {rut}. Dg: {dx}.")
        pii += [("PATIENT", p["full"]), ("ID", rut)]
        clinical.append(dx)
    return _case(cid, "varios_pacientes", ["\n".join(lines)], pii, clinical)


def referral_unlabelled(g: Gen, cid: str) -> dict[str, Any]:
    """Interconsulta en prosa: datos sin etiquetas, nombre repetido en otra página."""
    p = g.person()
    phone, email = g.phone(), g.email(p)
    dx = g.r.choice(DIAGNOSES)
    page1 = (f"INTERCONSULTA\nEstimado colega: derivo a {p['full']} por {dx.lower()}. "
             f"Se puede contactar al {phone} o a {email}.")
    page2 = f"Se adjuntan antecedentes. {p['first']} {p['last1']} no presenta alergias conocidas."
    pii = [("PATIENT", p["full"]), ("PATIENT", f"{p['first']} {p['last1']}"), ("PHONE", phone), ("EMAIL", email)]
    return _case(cid, "interconsulta", [page1, page2], pii, [dx.lower(), "alergias"])


KINDS = [epicrisis, lab_report, multi_patient, referral_unlabelled]


def corpus(n: int = 80, seed: int = SEED) -> list[dict[str, Any]]:
    g = Gen(seed)
    return [KINDS[i % len(KINDS)](g, f"sint-{i:03d}") for i in range(n)]


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--jsonl")
    ap.add_argument("-n", type=int, default=80)
    args = ap.parse_args(argv)
    cases = corpus(args.n)
    if args.jsonl:
        with open(args.jsonl, "w", encoding="utf-8") as fh:
            for c in cases:
                fh.write(json.dumps(c, ensure_ascii=False) + "\n")
    kinds: dict[str, int] = {}
    for c in cases:
        kinds[c["kind"]] = kinds.get(c["kind"], 0) + 1
    print(f"{len(cases)} casos sintéticos: {kinds}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
