"""Analizador estructural (fase 1a de docs/arquitectura-deteccion-v2.md).

Reconoce líneas, secciones, registros y campos lógicos («Etiqueta: valor»), incluidos los valores
que siguen en las líneas siguientes (domicilios en dos o más líneas). Todo se expresa en posiciones
del texto recibido: ningún campo concatena texto, sus segmentos son intervalos del original, así
que la correspondencia con las cajas del PDF (PageMap) se conserva.

Función pura y sin estado. En esta fase todavía no la usa el detector: se calcula y se mide. El
verificador (`guard.py`) no debe importar este módulo (independencia de la segunda capa).
Equivalente en `rust/core/src/structure.rs`.
"""

from __future__ import annotations

import re
from collections.abc import Callable
from dataclasses import dataclass, field

from . import rules

# Límites de recursos por campo: más allá, el campo queda ambiguo (a revisión), no se extiende.
MAX_FIELD_LINES = 6
MAX_FIELD_CHARS = 240
MAX_BLANKS = 2

BLANK, HEADING, LABEL, TABLE_ROW, RECORD, TEXT = "blank", "heading", "label", "table_row", "record", "text"

_HEADING_MD_RE = re.compile(r"^[ \t]*#{1,6}[ \t]+\S")
_RECORD_RE = re.compile(r"^[ \t>*•\-|]*(?:\*\*)?(?:cama|cub[ií]culo|box|sala|bed)[ \t]*(?:n[°º]\.?[ \t]*)?\d",
                        re.IGNORECASE)
_LEAD_RE = re.compile(r"^[ \t]*(?:[-*•>][ \t]+)?(?:\*\*|__)?")
# Etiqueta de un campo clínico: cierra cualquier campo personal abierto.
_CLINICAL_LABEL_RE = re.compile(
    r"^[ \t]*(?:[-*•>][ \t]+)?(?:\*\*|__)?(?:diagn[oó]sticos?|dg|hip[oó]tesis(?:[ \t]+diagn[oó]stica)?|indicaciones"
    r"|tratamiento|rp|receta|medicamentos?|f[aá]rmacos?|examen(?:[ \t]+f[ií]sico)?|ex[aá]menes|laboratorio"
    r"|signos[ \t]+vitales|evoluci[oó]n|plan|antecedentes|anamnesis|motivo(?:[ \t]+de[ \t]+consulta)?|alergias"
    r"|epicrisis|procedimientos?|cie-?10)\b[^\n:]{0,20}[:：]", re.IGNORECASE)
_CLINICAL_TITLES = ("diagn", "indicac", "tratamiento", "evoluc", "examen", "laborator", "signos vitales", "plan",
                    "epicrisis", "anamnesis", "antecedentes", "procedim", "receta", "medicament", "alergia")
_PERSONAL_TITLES = ("identificaci", "datos del paciente", "datos personales", "datos de la paciente", "contacto",
                    "paciente")

# Gramática de continuación de un domicilio.
_UNIT_WORDS = r"depto|dpto|departamento|block|blk|torre|casa|piso|of|oficina|local|interior|int|parcela|lote|sitio"
_STREET_PREFIXES = frozenset(
    "av avda avenida calle pasaje psje pje camino pob poblacion población villa jiron jirón jr calzada diagonal "
    "carrera cra street st road rd avenue ave".split())
_UNIT_LINE_RE = re.compile(rf"^(?:{_UNIT_WORDS})\.?[ \t]*(?:n[°º]\.?[ \t]*)?\d", re.IGNORECASE)
_HOUSE_LINE_RE = re.compile(r"^(?:(?:n[°º]|nro|n[úu]m|#)\.?[ \t]*)?\d{1,5}(?!\d)(?![.,]\d)[A-Za-z]?(?![^\W\d_])",
                            re.IGNORECASE)
# Medida, dosis o fracción: nunca la continuación de un domicilio («92 mg/dL», «120/80», «3 días»).
_MEASURE_RE = re.compile(
    r"\d[ \t]*(?:mg|mcg|ug|g|kg|ml|dl|l|mmhg|mm|cm|ui|u|meq|mmol|lpm|rpm|%|x|hrs?|horas?|d[ií]as?|semanas?"
    r"|meses|años?|°c|ºc)(?![^\W\d_])|(?<!\d)\d{1,3}[ \t]*/[ \t]*\d{1,3}(?!\d)|\d[.,]\d", re.IGNORECASE)
# Comienzo de un resultado en la misma línea («Hb=13.2», «Na+: 139»): cierra el segmento. La fase 2
# (reconocedores clínicos) lo reemplazará.
_RESULT_START_RE = re.compile(r"(?<![\w°º⁺₀-₉])[A-Za-z][A-Za-z0-9°º⁺+₀-₉]{0,11}[\-−⁻]?[ \t]*[=:][ \t]*[-+<>]?\d")
_WORD_RE = re.compile(r"[^\W\d_]+")
_CAP_WORD_RE = re.compile(r"^[^\W\d_a-záéíóúñü]")
_PARTICLES = frozenset({"de", "del", "la", "las", "los", "el", "y"})


def _has_digit(s: str) -> bool:
    return any("0" <= c <= "9" for c in s)


@dataclass(frozen=True)
class Line:
    start: int
    end: int
    page: int
    kind: str


@dataclass(frozen=True)
class Section:
    start: int
    end: int
    title_start: int
    title_end: int
    kind: str  # personal | clinical | unknown


@dataclass(frozen=True)
class Record:
    start: int
    end: int


@dataclass
class Field:
    label_start: int
    label_end: int
    kind: str  # name | address | id | date | phone | email | text
    category: str
    segments: list[tuple[int, int]] = field(default_factory=list)
    closed_by: str = "end"  # label | clinical | section | record | page | blank | limit | shape | end
    ambiguous: bool = False


@dataclass
class Layout:
    lines: list[Line]
    sections: list[Section]
    records: list[Record]
    fields: list[Field]


def _strip_span(text: str, start: int, end: int) -> tuple[int, int]:
    while start < end and text[start] in " \t*_":
        start += 1
    while end > start and text[end - 1] in " \t*_,;:":
        end -= 1
    return start, end


def _lines(text: str, page_starts: tuple[int, ...]) -> list[tuple[int, int, int]]:
    out, pos, page, pages = [], 0, 0, sorted(page_starts)
    while pos <= len(text):
        nl = text.find("\n", pos)
        end = len(text) if nl < 0 else nl
        while page + 1 < len(pages) and pages[page + 1] <= pos:
            page += 1
        out.append((pos, end, page))
        if nl < 0:
            break
        pos = nl + 1
    return out


def _is_heading(s: str) -> bool:
    if _HEADING_MD_RE.match(s):
        return True
    v = s.strip().strip("*_").strip()
    letters = [c for c in v if c.isalpha()]
    return (2 <= len(letters) and len(v) <= 40 and ":" not in v and not _has_digit(v)
            and all(c.isupper() for c in letters) and len(v.split()) <= 5)


def _classify(s: str, is_label: bool) -> str:
    if not s.strip():
        return BLANK
    if _RECORD_RE.match(s):
        return RECORD
    if s.count("|") >= 2 or s.count("\t") >= 2:
        return TABLE_ROW
    if is_label or _CLINICAL_LABEL_RE.match(s):
        return LABEL
    if _is_heading(s):
        return HEADING
    return TEXT


def _section_kind(title: str) -> str:
    t = title.lower()
    if any(k in t for k in _CLINICAL_TITLES):
        return "clinical"
    if any(k in t for k in _PERSONAL_TITLES):
        return "personal"
    return "unknown"


def _value_extent(text: str, start: int, end: int) -> tuple[int, int]:
    """Alcance del valor en la misma línea: hasta otra etiqueta o un separador fuerte."""
    rest = text[start:end]
    cut = len(rest)
    stop = rules.VALUE_STOP_RE.search(rest)
    if stop:
        cut = stop.start()
    nxt = rules.NEXT_LABEL_RE.search(rest[:cut])
    if nxt and nxt.start() > 0:
        cut = nxt.start()
    return _strip_span(text, start, start + cut)


def _cut_result(text: str, start: int, end: int) -> tuple[int, int]:
    """Un resultado («Na+=139», «Hb: 13.2») cierra el tramo de domicilio en la misma línea."""
    cut = _RESULT_START_RE.search(text[start:end])
    if cut and cut.start() > 0:
        return _strip_span(text, start, start + cut.start())
    return start, end


def _address_shape(value: str, previous: str, clinical: Callable[[str], bool]) -> str | None:
    """Forma de la línea como parte de un domicilio, según lo que ya se tomó del campo.

    street: palabras (y número) tras un tipo de vía solo; house: numeración; unit: departamento, block...;
    commune: palabras con mayúscula tras una línea con número (cierra el campo)."""
    v = _LEAD_RE.sub("", value).strip()
    if not v or v.startswith("["):
        return None
    if _UNIT_LINE_RE.match(v):
        return "unit"
    if _MEASURE_RE.search(v):
        return None
    words = _WORD_RE.findall(v)
    head = next((w.lower() for w in words if w.lower() not in _PARTICLES), "")
    if head and clinical(head):
        return None
    if _HOUSE_LINE_RE.match(v):
        return "house" if previous in ("street_prefix", "street") else None
    if words and _CAP_WORD_RE.match(words[0]) and (
            previous == "street_prefix" or previous == "street" and _has_digit(v)):
        return "street"
    if previous in ("house", "street_number", "unit") and words and len(words) <= 3 \
            and all(_CAP_WORD_RE.match(w) or w.lower() in _PARTICLES for w in words) and not _has_digit(v):
        return "commune"
    return None


def _value_state(value: str) -> str:
    words = [w.lower() for w in _WORD_RE.findall(value)]
    if _has_digit(value):
        return "street_number"
    if 1 <= len(words) <= 2 and all(w in _STREET_PREFIXES for w in words):
        return "street_prefix"
    return "street"


def _default_clinical(word: str) -> bool:
    return False


def analyze(text: str, page_starts: tuple[int, ...] = (0,),
            clinical_word: Callable[[str], bool] = _default_clinical) -> Layout:
    """Estructura del texto. `clinical_word` dice si una palabra (en minúsculas) es clínica."""
    lowered = rules.lower_same_length(text)
    regex, active = rules.combined_rules(True, True)
    label_at: dict[int, list[re.Match[str]]] = {}
    raw_lines = _lines(text, page_starts or (0,))
    starts = [s for s, _, _ in raw_lines]
    for m in regex.finditer(lowered):
        i = _line_index(starts, m.start())
        label_at.setdefault(i, []).append(m)

    lines: list[Line] = []
    for i, (start, end, page) in enumerate(raw_lines):
        s = text[start:end]
        found = label_at.get(i)
        is_label = bool(found) and not _LEAD_RE.sub("", text[start:found[0].start()]).strip() if found else False
        lines.append(Line(start, end, page, _classify(s, is_label)))

    sections: list[Section] = []
    records: list[Record] = []
    for ln in lines:
        if ln.kind == HEADING:
            if sections:
                prev = sections[-1]
                sections[-1] = Section(prev.start, ln.start, prev.title_start, prev.title_end, prev.kind)
            sections.append(Section(ln.start, len(text), ln.start, ln.end, _section_kind(text[ln.start:ln.end])))
        if ln.kind == RECORD:
            if records and records[-1].end == len(text):
                records[-1] = Record(records[-1].start, ln.start)
            records.append(Record(ln.start, len(text)))
        elif ln.kind in (HEADING,) and records and records[-1].end == len(text):
            records[-1] = Record(records[-1].start, ln.start)

    fields: list[Field] = []
    for i, matches in sorted(label_at.items()):
        for m in matches:
            group = m.lastgroup or "r0"
            rule = active[int(group[1:])]
            fields.append(_field(text, lines, i, m, rule, clinical_word))
    return Layout(lines, sections, records, fields)


def _line_index(starts: list[int], pos: int) -> int:
    lo, hi = 0, len(starts) - 1
    while lo < hi:
        mid = (lo + hi + 1) // 2
        if starts[mid] <= pos:
            lo = mid
        else:
            hi = mid - 1
    return lo


def _next_content(lines: list[Line], i: int) -> tuple[int | None, int]:
    """Índice de la siguiente línea con texto (saltando hasta MAX_BLANKS en blanco) y cuántas saltó."""
    blanks = 0
    j = i + 1
    while j < len(lines):
        if lines[j].kind != BLANK:
            return j, blanks
        blanks += 1
        if blanks > MAX_BLANKS:
            return None, blanks
        j += 1
    return None, blanks


def _closing(kind: str) -> str | None:
    return {LABEL: "label", HEADING: "section", RECORD: "record", TABLE_ROW: "record"}.get(kind)


def _field(text: str, lines: list[Line], i: int, m: re.Match[str], rule: rules.LabelRule,
           clinical_word: Callable[[str], bool]) -> Field:
    f = Field(m.start(), m.end(), rule.kind, rule.category)
    line = lines[i]
    start, end = _value_extent(text, m.end(), line.end)
    full = end
    if rule.kind == "address":
        start, end = _cut_result(text, start, end)
    if end > start:
        f.segments.append((start, end))
    else:
        # «Nombre:» solo al final de la línea: el valor va en la siguiente (si no es otro campo)
        j, _ = _next_content(lines, i)
        if j is None or _closing(lines[j].kind) or lines[j].page != line.page:
            f.closed_by = "blank" if j is None else (_closing(lines[j].kind) or "page")
            return f
        start, end = _value_extent(text, lines[j].start, lines[j].end)
        full = end
        if rule.kind == "address":
            start, end = _cut_result(text, start, end)
        if end > start:
            f.segments.append((start, end))
        i = j
    if rule.kind != "address" or not f.segments or end < full:  # tras un resultado no sigue el domicilio
        f.closed_by = "label" if end < lines[i].end and text[end:lines[i].end].strip() else "end"
        return f
    # domicilio: continuación por gramática, no por número de líneas
    state = _value_state(text[f.segments[-1][0]:f.segments[-1][1]])
    used = 1
    chars = f.segments[-1][1] - f.segments[-1][0]
    while True:
        j, _ = _next_content(lines, i)
        if j is None:
            f.closed_by = "blank" if i + 1 < len(lines) else "end"
            return f
        nxt = lines[j]
        s, e = _cut_result(text, *_value_extent(text, nxt.start, nxt.end))
        raw = text[s:e]
        closing = _closing(nxt.kind)
        # una línea en mayúsculas sin «#» puede ser la calle («AV.» + «PEDRO DE VALDIVIA»), no un título
        soft = nxt.kind == HEADING and not _HEADING_MD_RE.match(text[nxt.start:nxt.end])
        shape = _address_shape(raw, state, clinical_word) if not closing or soft else None
        if shape is None:
            f.closed_by = closing or "shape"
            return f
        if nxt.page != lines[i].page:
            f.closed_by, f.ambiguous = "page", True  # sigue en otra página: a revisión, sin extender
            return f
        if used >= MAX_FIELD_LINES or chars + (e - s) > MAX_FIELD_CHARS:
            f.closed_by, f.ambiguous = "limit", True
            return f
        f.segments.append((s, e))
        used += 1
        chars += e - s
        i = j
        if shape == "commune":
            f.closed_by = "shape"
            return f
        state = "street_number" if shape == "street" and _has_digit(raw) else shape
