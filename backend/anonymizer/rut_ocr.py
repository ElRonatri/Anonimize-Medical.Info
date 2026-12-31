"""RUT/RUN chilenos que el OCR deterioró: dígito verificador (módulo 11) + contexto.

Un dígito verificador válido por sí solo no demuestra que un número sea un RUT (1 de cada 11
números lo tiene). Por eso hay dos niveles:

- **Con etiqueta** (aunque esté deteriorada: «AUT», «RU7», «R.U.T», «R U N», «Cédula», «C.I.»),
  en la misma línea o al final de la anterior: se toleran confusiones de OCR en los dígitos
  (O/o→0, I/l/|→1, S/s→5, B→8, Z/z→2; como máximo `MAX_CONFUSIONS`), separadores irregulares y
  un salto de línea dentro del número.
- **Sin etiqueta**: sólo dígitos reales (y K final), con forma de RUT: sin separadores
  («137755130»), con puntos de miles («13.775.513 0») o con un único separador antes del dígito
  verificador («13775513 0»). Se descarta si va seguido de una unidad o un porcentaje (un valor
  clínico) o si forma parte de un número decimal.

La normalización Unicode es carácter a carácter (dígitos de ancho completo u otras escrituras,
guiones tipográficos), así que las posiciones devueltas son las del texto original. Nada se
combina: cada carácter tiene una sola lectura, sin explosión combinatoria.
"""

from __future__ import annotations

import re
import unicodedata
from dataclasses import dataclass

MAX_CONFUSIONS = 3
CONFUSIONS = {"O": "0", "o": "0", "D": "0", "I": "1", "l": "1", "|": "1", "S": "5", "s": "5",
              "B": "8", "Z": "2", "z": "2"}
_DASHES = "\u2010\u2011\u2012\u2013\u2014\u2212\ufe63\uff0d"
_D = "0-9OoDIl|SsBZz"

# Candidato: 8 o 9 caracteres «de dígito» (cuerpo de 7-8 + verificador), con hasta 2 separadores
# entre cada uno y como mucho un salto de línea.
_CANDIDATE_RE = re.compile(
    rf"(?<![\w.,\-])[{_D}](?:[ \t.\-]{{0,2}}(?:\n[ \t]*)?[{_D}]){{6,7}}[ \t.\-]{{0,2}}(?:\n[ \t]*)?[{_D}kK](?![\w])"
    rf"(?![.,]\d)")
# Formas de RUT sin etiqueta (sólo dígitos reales).
_BARE_RE = re.compile(r"^(?:\d{7,8}[\dkK]|\d{1,2}\.\d{3}\.\d{3}[ \-]?[\dkK]|\d{7,8}[ \-][\dkK])$")
# Lo que sigue a un valor clínico: unidades, porcentaje, «x10».
_UNIT_AFTER_RE = re.compile(
    r"^[ \t]*(?:%|x[ \t]*10|/|mg|g\b|kg|ml|mL|l\b|L\b|ug|mcg|µg|ui|UI|u/|U/|mm|cm|mmHg|mEq|mmol|"
    r"meq|lpm|rpm|bpm|kcal|cel|cél|copias|años|hrs?\b|min\b|seg\b)", re.IGNORECASE)
_LABEL_WORDS = {"RUT", "RUN", "ROL", "CI", "CEDULA", "DNI", "DOCUMENTO", "IDENTIFICACION", "ID", "IDENT"}
_ID_LABELS = ("RUT", "RUN")


# Primer código de cada bloque de dígitos decimales que se reconoce (ancho completo, árabe-índico,
# devanagari, bengalí, matemáticos). La misma tabla en Rust (rut_ocr.rs).
DIGIT_ZEROS = (0xFF10, 0x0660, 0x06F0, 0x0966, 0x09E6, 0x1D7CE, 0x1D7D8, 0x1D7E2, 0x1D7EC, 0x1D7F6)
SPACES = "\u00a0\u1680\u2000\u2001\u2002\u2003\u2004\u2005\u2006\u2007\u2008\u2009\u200a\u202f\u205f\u3000"


def _unicode_map(text: str) -> str:
    """Misma longitud: dígitos Unicode -> ASCII, guiones tipográficos -> «-», espacios raros -> « »."""
    out = []
    for ch in text:
        if ch.isascii():
            out.append(ch)
        elif ch in _DASHES:
            out.append("-")
        elif ch in SPACES:
            out.append(" ")
        else:
            code = ord(ch)
            zero = next((z for z in DIGIT_ZEROS if z <= code < z + 10), None)
            out.append(str(code - zero) if zero is not None else ch)
    return "".join(out)


def valid_dv(body: str, dv: str) -> bool:
    """Dígito verificador del RUN chileno (módulo 11)."""
    if not body.isdigit() or not 6 <= len(body) <= 8:
        return False
    total, factor = 0, 2
    for d in reversed(body):
        total += int(d) * factor
        factor = factor + 1 if factor < 7 else 2
    r = 11 - total % 11
    return dv.upper() == ("0" if r == 11 else "K" if r == 10 else str(r))


def _edit1(a: str, b: str) -> bool:
    if a == b:
        return True
    if len(a) == len(b):
        return sum(x != y for x, y in zip(a, b, strict=True)) == 1
    if abs(len(a) - len(b)) != 1:
        return False
    short, long_ = (a, b) if len(a) < len(b) else (b, a)
    return any(long_[:i] + long_[i + 1:] == short for i in range(len(long_)))


def _strip_accents(s: str) -> str:
    return "".join(c for c in unicodedata.normalize("NFKD", s) if not unicodedata.combining(c))


def is_id_label(word: str) -> bool:
    """«RUT», «R.U.T.», «R U N», «AUT» (OCR), «Cédula», «C.I.»..."""
    key = _strip_accents(re.sub(r"[^\w]|_", "", word)).upper()
    key = key.replace("0", "O").replace("1", "I").replace("7", "T").replace("8", "B")
    if key in _LABEL_WORDS:
        return True
    return 2 <= len(key) <= 4 and any(_edit1(key, lab) for lab in _ID_LABELS)


def _label_before(text: str, start: int) -> bool:
    """¿Hay una etiqueta de identidad justo antes (≤ 3 palabras, misma línea o fin de la anterior)?"""
    line_start = text.rfind("\n", 0, start) + 1
    before = text[line_start:start]
    if not before.strip() and line_start > 0:  # el número empieza la línea: mirar el final de la anterior
        prev_start = text.rfind("\n", 0, line_start - 1) + 1
        before = text[prev_start:line_start - 1]
    before = before[-24:]
    words = re.findall(r"[^\s:#=]+", before)
    tail = words[-3:]
    candidates = list(tail) + ["".join(tail[i:]) for i in range(len(tail))]
    # «R U T» / «R. U. T.»: letras sueltas al final
    return any(is_id_label(w) for w in candidates if w)


@dataclass(frozen=True)
class Candidate:
    start: int
    end: int
    raw: str
    canonical: str  # «13.775.513-0»
    labeled: bool


def _canonical(body: str, dv: str) -> str:
    rev = body[::-1]
    groups = [rev[i:i + 3][::-1] for i in range(0, len(rev), 3)]
    return ".".join(reversed(groups)) + "-" + dv.upper()


def find(text: str) -> list[Candidate]:
    """RUT válidos (módulo 11) deteriorados por el OCR o sin el formato habitual."""
    mapped = _unicode_map(text)
    out: list[Candidate] = []
    for m in _CANDIDATE_RE.finditer(mapped):
        raw = m.group(0)
        chars = [c for c in raw if c not in " \t.-\n"]
        labeled = _label_before(mapped, m.start())
        digits, confused = [], 0
        for i, c in enumerate(chars):
            if c.isdigit():
                digits.append(c)
            elif i == len(chars) - 1 and c in "kK":
                digits.append("K")
            elif c in CONFUSIONS:
                digits.append(CONFUSIONS[c])
                confused += 1
            else:
                break
        else:
            if confused and (not labeled or confused > MAX_CONFUSIONS):
                continue
            body, dv = "".join(digits[:-1]), digits[-1]
            if body.startswith("0") or not valid_dv(body, dv):
                continue
            if not labeled:
                if "\n" in raw or not _BARE_RE.match(raw) or _UNIT_AFTER_RE.match(mapped[m.end():m.end() + 8]):
                    continue
            out.append(Candidate(m.start(), m.end(), text[m.start():m.end()], _canonical(body, dv), labeled))
    return out
