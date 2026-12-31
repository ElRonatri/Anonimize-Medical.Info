"""Generador de documentos clínicos SINTÉTICOS con variaciones («fuzzing») y anotación por posición.

Todo es inventado: nombres combinados al azar, RUT con dígito verificador válido generados al azar,
teléfonos, correos y direcciones ficticias. No usa ni necesita documentos reales.

Diferencias con `synth_corpus.py`:
- cada dato personal queda anotado con su posición exacta (`start`, `end`) en el texto, para medir
  aciertos, falsos positivos y omisiones carácter por carácter;
- cada caso combina variaciones al azar y las registra en `noise` para medir por tipo de variación:
  mayúsculas o minúsculas, sin tildes, separadores de etiqueta, ruido de OCR, espacios extra,
  valores partidos en dos líneas, tablas, varios pacientes, texto sin etiquetas;
- trampas que deben conservarse (epónimos, instituciones, resultados, dosis, rangos, fechas de
  atención) anotadas como `clinical`, y médicos tratantes como `neutral` (se conservan por defecto:
  no cuentan ni como acierto ni como error).

Caso: {"id", "kind", "noise": [...], "pages": [str], "spans": [{"category","start","end","page"}],
       "clinical": [{"start","end","page"}], "neutral": [{"start","end","page"}]}
Las posiciones son por página, en caracteres. Determinista (semilla fija).

Uso:
    python scripts/fuzz_corpus.py -n 10000 --jsonl corpus.jsonl
"""

from __future__ import annotations

import argparse
import json
import random
import sys
import unicodedata
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))

from synth_corpus import (  # noqa: E402
    COMMUNES,
    DIAGNOSES,
    DOMAINS,
    EPONYMS,
    FIRST,
    LABS,
    LAST,
    MEDS,
    RELATIONS,
    STREETS,
    rut_dv,
)

SEED = 20270101
NOISES = ["upper", "lower", "no_accents", "separator", "ocr", "spaces", "line_break"]
PATIENT_LABELS = ["Nombre", "Paciente", "Nombre del paciente", "Pcte", "NOMBRE", "Nombre completo"]
ID_LABELS = ["RUT", "RUN", "R.U.T.", "Rut", "C.I.", "Cédula"]
PHONE_LABELS = ["Teléfono", "Fono", "Tel.", "Celular", "Contacto"]
SEPARATORS = [": ", " : ", ":\t", " - ", "= ", ":  "]
OCR_DIGITS = {"0": "O", "1": "l", "5": "S", "8": "B"}
# Trampas más difíciles: números largos y frases con mayúsculas que NO son datos personales.
HARD_TRAPS = ["Servicio de Medicina Interna", "Unidad de Paciente Crítico", "Código FONASA 0101001",
              "Lote 202405123", "N° de orden 45123987", "Escala de Barthel 85", "Clasificación Child Pugh B",
              "Protocolo GES Diabetes", "Interconsulta a Cardiología Adultos", "Programa Cardiovascular Sur",
              "Dosis 1.250.000 UI", "Hora 14:35", "Presión 120/80 mmHg", "Peso 72.500 g"]
EXTRA_FIRST = ["Wanjiru", "Aiyana", "Ximena", "Yerko", "Bastián", "Maite", "Emilio", "Agustina", "Renata", "Gaspar"]
EXTRA_LAST = ["Kamau", "Lefebre", "Huenchullán", "Quispe", "Okonkwo", "Yáñez", "Ñancupil", "Zúñiga"]


def _no_accents(s: str) -> str:
    return "".join(c for c in unicodedata.normalize("NFKD", s) if not unicodedata.combining(c))


class Page:
    """Texto que se va armando con sus anotaciones."""

    def __init__(self) -> None:
        self.parts: list[str] = []
        self.size = 0
        self.spans: list[dict[str, Any]] = []
        self.clinical: list[dict[str, int]] = []
        self.neutral: list[dict[str, int]] = []

    def add(self, text: str) -> None:
        self.parts.append(text)
        self.size += len(text)

    def _mark(self, text: str) -> tuple[int, int]:
        start = self.size
        self.add(text)
        return start, self.size

    def pii(self, category: str, text: str) -> None:
        start, end = self._mark(text)
        self.spans.append({"category": category, "start": start, "end": end})

    def clin(self, text: str) -> None:
        start, end = self._mark(text)
        self.clinical.append({"start": start, "end": end})

    def keep(self, text: str) -> None:
        start, end = self._mark(text)
        self.neutral.append({"start": start, "end": end})

    @property
    def text(self) -> str:
        return "".join(self.parts)


class Fuzz:
    def __init__(self, seed: int) -> None:
        self.r = random.Random(seed)
        self.noise: set[str] = set()
        self.used: set[str] = set()  # palabras de nombres de este caso

    # ------------------------------------------------------------ variaciones
    def pick_noise(self) -> None:
        r = self.r
        self.noise = {n for n in NOISES if r.random() < 0.18}
        self.used = set()
        if "upper" in self.noise and "lower" in self.noise:
            self.noise.discard("lower")

    def style(self, s: str) -> str:
        """Mayúsculas, minúsculas o sin tildes (en etiquetas y valores por igual)."""
        if "no_accents" in self.noise:
            s = _no_accents(s)
        if "upper" in self.noise:
            s = s.upper()
        elif "lower" in self.noise:
            s = s.lower()
        return s

    def sep(self) -> str:
        return self.r.choice(SEPARATORS) if "separator" in self.noise else ": "

    def ocr_digits(self, s: str) -> str:
        if "ocr" not in self.noise:
            return s
        out = []
        for c in s:
            out.append(OCR_DIGITS[c] if c in OCR_DIGITS and self.r.random() < 0.15 else c)
        return "".join(out)

    def ocr_letters(self, s: str) -> str:
        if "ocr" not in self.noise or self.r.random() < 0.5:
            return s
        return s.replace("m", "rn", 1) if "m" in s else s.replace("l", "1", 1)

    def gap(self) -> str:
        return self.r.choice(["  ", "   ", " \t"]) if "spaces" in self.noise else " "

    # ------------------------------------------------------------ datos
    def person(self) -> dict[str, str]:
        r = self.r
        firsts = FIRST + EXTRA_FIRST
        lasts = LAST + EXTRA_LAST
        first = r.choice(firsts)
        second = r.choice([f for f in firsts if f != first]) if r.random() < 0.35 else ""
        last1, last2 = r.sample(lasts, 2)
        full = " ".join(p for p in (first, second, last1, last2) if p)
        self.used |= {_no_accents(w).lower() for w in (first, second, last1, last2) if w}
        if r.random() < 0.15:  # «Apellido, Nombre»
            full = f"{last1} {last2}, {first}"
        return {"first": first, "last1": last1, "full": full, "short": f"{first} {last1}"}

    def rut(self) -> str:
        r = self.r
        n = r.randint(3_000_000, 27_999_999)
        dv = rut_dv(n)
        dotted = f"{n:,}".replace(",", ".")
        value = r.choice([f"{dotted}-{dv}", f"{n}-{dv}", f"{dotted}-{dv.lower()}", f"{n}{dv}", f"{dotted} - {dv}"])
        return self.ocr_digits(value)

    def phone(self) -> str:
        r = self.r
        a, b = r.randint(1000, 9999), r.randint(1000, 9999)
        value = r.choice([f"+56 9 {a} {b}", f"+569{a}{b}", f"9 {a} {b}", f"(2) 2{r.randint(100, 999)} {b}",
                          f"+56-9-{a}-{b}", f"56 9 {a}{b}"])
        return self.ocr_digits(value)

    def email(self, p: dict[str, str]) -> str:
        user = self.r.choice([f"{p['first']}.{p['last1']}", f"{p['first'][0]}{p['last1']}",
                              f"{p['last1']}{self.r.randint(10, 99)}", f"{p['first']}_{self.r.randint(1, 999)}"])
        return f"{_no_accents(user).lower()}@{self.r.choice(DOMAINS)}"

    def address(self) -> str:
        r = self.r
        extra = r.choice(["", f", depto {r.randint(11, 99)}", f", block {r.randint(1, 9)}",
                          f" casa {r.randint(1, 40)}"])
        return f"{r.choice(STREETS)} {r.randint(100, 4999)}{extra}, {r.choice(COMMUNES)}"

    def date(self, lo: int = 1935, hi: int = 2015) -> str:
        r = self.r
        d, m, y = r.randint(1, 28), r.randint(1, 12), r.randint(lo, hi)
        return r.choice([f"{d:02d}/{m:02d}/{y}", f"{d}-{m}-{y}", f"{d:02d}.{m:02d}.{y}"])

    # ------------------------------------------------------------ piezas
    def field(self, page: Page, label: str, category: str, value: str) -> None:
        page.add(self.style(label) + self.sep())
        if "line_break" in self.noise and " " in value and self.r.random() < 0.4:
            # el mismo dato, partido en dos líneas (como lo deja el OCR o un PDF): una sola anotación
            value = value.replace(" ", "\n", 1)
        page.pii(category, value)
        page.add("\n")

    def clinical_block(self, page: Page) -> None:
        r = self.r
        dx = r.choice(DIAGNOSES)
        page.add(self.style("Diagnóstico") + ": ")
        page.clin(dx)
        page.add(".\n")
        for name, value, unit in r.sample(LABS, 2):
            page.add(f"{name}{self.gap()}")
            page.clin(f"{value} {unit}")
            page.add("\n")
        page.add("Rango de referencia leucocitos: ")
        page.clin("4.500 - 11.000")
        page.add(".\nFecha de ingreso: ")
        page.clin(self.date(2020, 2026))
        page.add(".\nExamen: ")
        page.clin(r.choice(EPONYMS))
        page.add(".\nIndicación: ")
        page.clin(r.choice(MEDS))
        page.add(". Nota: ")
        page.clin(r.choice(HARD_TRAPS))
        page.add(f". Cama {r.randint(1, 40)}.\n")

    def other_person(self) -> dict[str, str]:
        """Un profesional que no comparte ninguna palabra con los nombres del caso (así una fuga
        medida es una fuga y no el nombre del médico, que se conserva por defecto)."""
        used = set(self.used)
        while True:
            d = self.person()
            words = {_no_accents(w).lower() for w in d["short"].split()}
            if not words & used:
                self.used = used | words
                return d

    def doctor(self, page: Page) -> None:
        d = self.other_person()
        page.add(self.r.choice(["Control con Dr. ", "Médico tratante: Dra. ", "Firma: Dr. "]))
        page.keep(d["short"])
        page.add(".\n")


# ---------------------------------------------------------------- plantillas
def ficha(f: Fuzz) -> list[Page]:
    p, rel = f.person(), f.person()
    page = Page()
    page.add(f.style("Epicrisis") + "\n")
    f.field(page, f.r.choice(PATIENT_LABELS), "PATIENT", f.ocr_letters(f.style(p["full"])))
    f.field(page, f.r.choice(ID_LABELS), "ID", f.rut())
    f.field(page, "Fecha de nacimiento", "BIRTHDATE", f.date())
    f.field(page, "Dirección", "ADDRESS", f.style(f.address()))
    f.field(page, f.r.choice(PHONE_LABELS), "PHONE", f.phone())
    f.field(page, "Correo", "EMAIL", f.email(p))
    f.field(page, f.r.choice(["Ficha clínica", "N° ficha", "Historia clínica"]), "RECORD",
            f.ocr_digits(str(f.r.randint(100000, 9999999))))
    f.clinical_block(page)
    page.add(f"Acompaña su {f.r.choice(RELATIONS)} ")
    page.pii("PERSON", f.style(rel["short"]))
    page.add(".\n")
    page2 = Page()
    page2.add("Evolución: ")
    page2.add(f.r.choice(["La paciente ", "El paciente ", "Sra. ", "Sr. "]))
    page2.pii("PATIENT", f.style(p["last1"]))
    page2.add(" evoluciona favorablemente.\n")
    f.doctor(page2)
    return [page, page2]


def prosa(f: Fuzz) -> list[Page]:
    p = f.person()
    page = Page()
    page.add("Estimado colega: derivo a ")
    page.pii("PATIENT", f.style(p["short"] if f.r.random() < 0.5 else p["full"]))
    page.add(", contactar al ")
    page.pii("PHONE", f.phone())
    page.add(" o a ")
    page.pii("EMAIL", f.email(p))
    page.add(".\n")
    f.clinical_block(page)
    page.add("Se conversa con ")
    page.pii("PATIENT", f.style(p["first"]))
    page.add(" sobre el tratamiento.\n")
    f.doctor(page)
    return [page]


def tabla(f: Fuzz) -> list[Page]:
    p = f.person()
    page = Page()
    page.add("Laboratorio Clínico | Paciente | ")
    page.pii("PATIENT", f.style(p["full"]))
    page.add(" | RUT | ")
    page.pii("ID", f.rut())
    page.add("\nExamen | Resultado | Unidad\n")
    for name, value, unit in f.r.sample(LABS, 4):
        page.add(f"{name} | ")
        page.clin(value)
        page.add(f" | {unit}\n")
    page.add("Validado por | ")
    page.keep(f.other_person()["short"])
    page.add("\n")
    return [page]


def turno(f: Fuzz) -> list[Page]:
    page = Page()
    page.add(f.style("Entrega de turno") + " · Sala 3\n")
    for bed in range(1, f.r.randint(3, 6)):
        p = f.person()
        page.add(f"Cama {bed}: ")
        page.pii("PATIENT", f.style(p["full"]))
        page.add(", RUT ")
        page.pii("ID", f.rut())
        page.add(". Dg: ")
        page.clin(f.r.choice(DIAGNOSES))
        page.add(".\n")
    return [page]


def receta(f: Fuzz) -> list[Page]:
    p = f.person()
    page = Page()
    page.add("RECETA MÉDICA\n")
    f.field(page, "Paciente", "PATIENT", f.style(p["full"]))
    page.add("Edad: 54 años\n")
    page.add("Rp: ")
    page.clin(f.r.choice(MEDS))
    page.add("\n")
    f.field(page, "Domicilio", "ADDRESS", f.style(f.address()))
    f.doctor(page)
    return [page]


TEMPLATES = {"ficha": ficha, "prosa": prosa, "tabla": tabla, "turno": turno, "receta": receta}


def case(f: Fuzz, cid: str, kind: str) -> dict[str, Any]:
    f.pick_noise()
    pages = TEMPLATES[kind](f)
    out: dict[str, Any] = {"id": cid, "kind": kind, "noise": sorted(f.noise),
                           "pages": [p.text for p in pages], "spans": [], "clinical": [], "neutral": []}
    for n, p in enumerate(pages, start=1):
        out["spans"] += [{**s, "page": n} for s in p.spans]
        out["clinical"] += [{**s, "page": n} for s in p.clinical]
        out["neutral"] += [{**s, "page": n} for s in p.neutral]
    return out


def corpus(n: int = 1000, seed: int = SEED) -> list[dict[str, Any]]:
    f = Fuzz(seed)
    kinds = list(TEMPLATES)
    return [case(f, f"fuzz-{i:05d}", kinds[i % len(kinds)]) for i in range(n)]


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("-n", type=int, default=1000)
    ap.add_argument("--seed", type=int, default=SEED)
    ap.add_argument("--jsonl")
    args = ap.parse_args(argv)
    cases = corpus(args.n, args.seed)
    if args.jsonl:
        with open(args.jsonl, "w", encoding="utf-8") as fh:
            for c in cases:
                fh.write(json.dumps(c, ensure_ascii=False) + "\n")
    spans = sum(len(c["spans"]) for c in cases)
    print(f"{len(cases)} casos sintéticos, {spans} datos anotados")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
