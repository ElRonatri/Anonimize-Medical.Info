"""Detección de datos personales y reemplazo por marcadores."""

from __future__ import annotations

import functools
import re
import unicodedata
from collections.abc import Iterable
from dataclasses import dataclass, field
from functools import lru_cache
from pathlib import Path
from typing import Any

from . import fastmatch, identifiers, rules, rut_ocr
from . import ner as ner_engine
from .lang import PLACEHOLDERS

NAME_CATEGORIES = ("PATIENT", "PERSON", "PROFESSIONAL")
CATEGORY_PRIORITY = {c: i for i, c in enumerate(
    ("PATIENT", "BIRTHDATE", "ID", "RECORD", "PERSON", "PHONE", "EMAIL", "ADDRESS",
     "PROFESSIONAL", "ORGANIZATION", "CUSTOM", "URL", "IP", "DATE"))}

DIGIT_KINDS = {"ID", "RECORD", "PHONE"}

# Motor para buscar los valores ya detectados (nombres, apellidos, términos personalizados e
# identificadores) en cada línea:
#   "aho"   Aho-Corasick: una pasada, el costo no crece con la cantidad de valores.
#   "regex" una expresión con alternativas: más rápida con pocos valores (sin preparación).
#   "auto"  (por defecto) Aho-Corasick a partir de AHO_MIN_TERMS valores de un mismo tipo.
_ENGINES = ("auto", "aho", "regex")
_literal_engine = "auto" if fastmatch.AVAILABLE else "regex"
AHO_MIN_TERMS = 100  # punto de cruce medido con scripts/bench.py (ver docs/benchmarks.md)


def set_literal_engine(engine: str) -> None:
    global _literal_engine
    if engine not in _ENGINES:
        raise ValueError(f"motor desconocido: {engine}")
    if engine != "regex" and not fastmatch.AVAILABLE:
        raise RuntimeError("pyahocorasick no está instalado")
    _literal_engine = engine


def literal_engine() -> str:
    return _literal_engine


# --------------------------------------------------------------------------- normalización

_NON_ALNUM_RE = re.compile(r"[^0-9a-z]")
_SEP_CLASS_RE = re.compile(r"[/.\-]")


@lru_cache(maxsize=65536)
def strip_accents(text: str) -> str:
    return "".join(c for c in unicodedata.normalize("NFKD", text) if not unicodedata.combining(c))


@lru_cache(maxsize=65536)
def norm(text: str) -> str:
    return " ".join(strip_accents(text).lower().split())


@lru_cache(maxsize=65536)
def norm_digits(text: str) -> str:
    return _NON_ALNUM_RE.sub("", strip_accents(text).lower())


def lookup_key(text: str) -> str:
    """Forma canónica para identificar a qué literal corresponde una coincidencia."""
    return _SEP_CLASS_RE.sub("/", norm(text.replace(",", " ")))


_EQUIV = {"a": "aáàäâ", "e": "eéèëê", "i": "iíìïî", "o": "oóòöô", "u": "uúùüû",
          "n": "nñ", "c": "cç"}


def _norm_char_pattern(ch: str) -> str:
    if ch in _EQUIV:
        return f"[{_EQUIV[ch]}]"
    if ch in "/.-":
        return r"[/.\-]"
    return re.escape(ch)


def fuzzy_text_pattern(value: str, space: str = r"\s+") -> str:
    """Regex que ignora tildes, mayúsculas y diferencias de espacios.

    Un carácter de compatibilidad («º», «ª», «₂», «²») se busca tal cual o en su forma normalizada:
    «Los Aromos Nº 1234» se normaliza a «no 1234», que no aparece en el texto original."""
    out = []
    words = value.split()
    for i, word in enumerate(words):
        if i:
            out.append(space)
        for c in word:
            n = norm(c)
            if unicodedata.normalize("NFKD", c) != unicodedata.normalize("NFD", c):
                out.append(f"(?:{re.escape(c)}|{''.join(_norm_char_pattern(x) for x in n if x != ' ')})")
            else:
                out.extend(_norm_char_pattern(x) for x in n)
    return "".join(out)


def fuzzy_digits_pattern(value: str) -> str:
    """Regex para identificadores: tolera puntos, guiones, espacios y dos puntos entre
    caracteres, en cualquier cantidad (el OCR deja "14. 029. 171-4" o "452: 4"), igual que el
    motor Aho-Corasick."""
    chars = norm_digits(value)
    return r"[\s.\-/():]*".join(re.escape(c) for c in chars)


def compile_terms(terms: Iterable[str]) -> re.Pattern[str] | None:
    """Una sola regex precompilada (insensible a tildes/mayúsculas) para una lista de términos."""
    terms = sorted({t for t in terms if t and t.strip()}, key=len, reverse=True)
    if not terms:
        return None
    alternatives = "|".join(fuzzy_text_pattern(t) for t in terms)
    return re.compile(rf"(?<![\w])(?:{alternatives})(?![\w])", re.IGNORECASE)


# --------------------------------------------------------------------------- opciones

@dataclass
class Options:
    language: str = "auto"  # auto | es | en
    output_format: str = "markdown"  # markdown | text
    replacement_style: str = "numbered"  # numbered | tag
    anonymize_professionals: bool = False
    anonymize_all_dates: bool = False
    anonymize_addresses: bool = True
    remove_repeated: bool = True
    page_markers: bool = True
    region: str = "general"  # general | all | latam | europe | ... | código ISO de país
    aggressive_numbers: bool = False  # ocultar cualquier secuencia de >= 7 dígitos
    custom_terms: list[str] = field(default_factory=list)
    only_custom: bool = False  # censurar EXACTAMENTE custom_terms: sin detección automática
    whitelist: list[str] = field(default_factory=list)  # términos que nunca se anonimizan
    ner: bool = False  # segunda pasada con NER (sólo variante de build --ner)
    ner_orgs: bool = False  # además, organizaciones (hospitales, clínicas...)
    ner_threshold: float = ner_engine.DEFAULT_THRESHOLD
    exclude: list[str] = field(default_factory=list)

    @classmethod
    def from_dict(cls, data: dict[str, Any] | None) -> Options:
        data = data or {}
        opts = cls()
        for key, value in data.items():
            if hasattr(opts, key) and value is not None:
                setattr(opts, key, value)
        opts.custom_terms = [t.strip() for t in (opts.custom_terms or []) if t and t.strip()]
        opts.whitelist = [t.strip() for t in (opts.whitelist or []) if t and t.strip()]
        opts.exclude = [t for t in (opts.exclude or []) if t]
        return opts


# --------------------------------------------------------------------------- conocimiento

@dataclass
class Literal:
    category: str
    key: str
    value: str
    source: str  # fragmento regex (sin límites) que reconoce el valor
    digits: bool = False  # identificador numérico: se compara sin separadores
    name_token: bool = False  # exige mayúscula inicial en la coincidencia
    label: str | None = None  # marcador específico (p. ej. RUN_CL, PASAPORTE)

    @property
    def lookup(self) -> str:
        return norm_digits(self.value) if self.digits else lookup_key(self.value)


class Knowledge:
    """Valores concretos detectados en el documento (nombres, IDs, fechas...).

    Todos los literales se combinan en DOS expresiones regulares precompiladas (texto y
    dígitos), de modo que cada línea se recorre una sola vez sin importar cuántos
    valores se hayan detectado.
    """

    def __init__(self, excluded: set[str], whitelist: list[str] | None = None):
        self.excluded = excluded
        self.whitelist = {norm(t) for t in (whitelist or [])}
        self.whitelist_re = compile_terms(whitelist or [])
        self.literals: dict[tuple[str, bool], Literal] = {}
        self.token_keys: dict[str, tuple[str, str]] = {}  # token normalizado -> (cat, key)
        self.name_keys: dict[str, tuple[str, set[str]]] = {}  # key -> (cat, tokens)
        # token -> personas que lo usan (un apellido puede ser del paciente Y del médico)
        self.token_owners: dict[str, list[str]] = {}
        # Nombres completos de profesionales (con o sin anonimizarlos): delimitan el contexto en
        # el que un apellido compartido es del profesional y no del paciente.
        self.professional_re: re.Pattern[str] | None = None
        self._counter = 0
        self.text_re: re.Pattern[str] | None = None
        self.digit_re: re.Pattern[str] | None = None
        self.text_lookup: dict[str, list[Literal]] = {}
        self.digit_lookup: dict[str, list[Literal]] = {}
        self.term_matcher: fastmatch.TermMatcher | None = None
        self.digit_matcher: fastmatch.TermMatcher | None = None
        self.ner_summary: dict[str, Any] = {"used": False}

    def is_excluded(self, value: str) -> bool:
        n = norm(value)
        return n in self.excluded or n in self.whitelist or norm_digits(value) in self.excluded

    # ---------------------------------------------------------------- compilación
    def compile(self) -> Knowledge:
        """Prepara la búsqueda de todos los literales.

        * Nombres, apellidos y términos personalizados -> Aho-Corasick (si está disponible).
        * Resto de textos (direcciones, fechas, correos) -> una regex combinada.
        * Identificadores numéricos -> otra regex combinada (tolera separadores).
        """
        def use_aho(count: int) -> bool:
            return _literal_engine == "aho" or (_literal_engine == "auto" and count >= AHO_MIN_TERMS)

        literals = list(self.literals.values())
        names = [lit for lit in literals if lit.name_token or lit.category == "CUSTOM"]
        digit_lits = [lit for lit in literals if lit.digits]
        self.term_matcher = fastmatch.TermMatcher() if use_aho(len(names)) else None
        self.digit_matcher = fastmatch.TermMatcher(digits=True) if use_aho(len(digit_lits)) else None
        groups: dict[bool, list[Literal]] = {False: [], True: []}
        self.text_lookup, self.digit_lookup = {}, {}
        for lit in literals:
            if self.term_matcher is not None and (lit.name_token or lit.category == "CUSTOM"):
                self.term_matcher.add(lit.value, lit)
                continue
            if self.digit_matcher is not None and lit.digits:
                self.digit_matcher.add(lit.value, lit)
                continue
            groups[lit.digits].append(lit)
            table = self.digit_lookup if lit.digits else self.text_lookup
            table.setdefault(lit.lookup, []).append(lit)

        def build(lits: list[Literal]) -> re.Pattern[str] | None:
            if not lits:
                return None
            ordered = sorted(lits, key=lambda item: len(item.value), reverse=True)
            # Fin de cada valor: si termina en dígito sólo se exige que no siga OTRO dígito. El OCR
            # suele pegar el campo siguiente ("21/08/1985Edad:", "778201Previsión:"); con el
            # límite de palabra estricto esos datos quedaban visibles. Los nombres mantienen
            # el límite estricto ("Rosa" no debe ocultarse dentro de "Rosalía").
            alternatives = [f"(?:{lit.source}){_end_boundary(lit.value)}" for lit in ordered]
            alternatives = list(dict.fromkeys(alternatives))  # sin duplicados, O(n)
            return re.compile(rf"(?<![\w])(?:{'|'.join(alternatives)})", re.IGNORECASE)

        self.text_re = build(groups[False])
        self.digit_re = build(groups[True])
        for matcher in (self.term_matcher, self.digit_matcher):
            if matcher is not None:
                matcher.build()
        return self

    def _store(self, slot: tuple[str, bool], literal: Literal) -> None:
        self.literals[slot] = literal

    # ---------------------------------------------------------------- valores simples
    def add_value(self, category: str, value: str, label: str | None = None) -> None:
        value = value.strip(" .,;:-|")
        if len(value) < 3 or self.is_excluded(value):
            return
        digits = category in DIGIT_KINDS
        if digits:
            canon = norm_digits(value)
            if sum(c.isdigit() for c in canon) < 3:
                return
            source = fuzzy_digits_pattern(value)
            key = f"{category}:{canon}"
        else:
            source = fuzzy_text_pattern(value)
            key = f"{category}:{norm(value)}"
        existing = self.literals.get((key, False))
        if existing is not None:
            if label and not existing.label:
                existing.label = label
            return
        self._store((key, False), Literal(category, key, value, source, digits=digits, label=label))

    def add_custom(self, term: str) -> None:
        if self.is_excluded(term):
            return
        key = f"CUSTOM:{norm(term)}"
        self._store((key, False), Literal("CUSTOM", key, term, fuzzy_text_pattern(term)))

    # ---------------------------------------------------------------- nombres
    def add_name(self, category: str, raw: str) -> None:
        tokens = parse_name(raw)
        if not tokens:
            return
        full = " ".join(tokens)
        if self.is_excluded(full):
            return
        significant = [t for t in tokens if _significant(t) and not self.is_excluded(t)]
        if not significant:
            return
        sig_norm = {norm(t) for t in significant}

        # ¿Corresponde a una persona ya conocida? Pacientes y profesionales nunca se mezclan:
        # "Dr. González" no es el paciente González aunque compartan apellido.
        key = None
        professional = category == "PROFESSIONAL"
        known = [owner for t in sig_norm if (owner := self._first_owner(t, professional))]
        if known:
            keys = set(known)
            if len(keys) == 1:
                existing_key = keys.pop()
                existing_tokens = self.name_keys[existing_key][1]
                if sig_norm <= existing_tokens or len(sig_norm & existing_tokens) >= 2:
                    key = existing_key
                    category = self.name_keys[existing_key][0]
        if key is None:
            self._counter += 1
            key = f"{category}:{self._counter}"
            self.name_keys[key] = (category, set())
        self.name_keys[key][1].update(sig_norm)
        for t in sig_norm:
            owners = self.token_owners.setdefault(t, [])
            if key not in owners:
                owners.append(key)

        # Nombre completo como literal (prioridad por longitud)
        if len(tokens) > 1:
            slot = (f"{key}|{norm(full)}", True)
            if slot not in self.literals:
                self._store(slot, Literal(category, key, full, fuzzy_text_pattern(full, r",?\s+"),
                                          name_token=True))

        # Cada apellido/nombre por separado (propagación)
        for token in significant:
            t_norm = norm(token)
            if t_norm in self.token_keys:
                continue
            self.token_keys[t_norm] = (category, key)
            self._store((f"{key}|{t_norm}", True),
                        Literal(category, key, token, fuzzy_text_pattern(token), name_token=True))


    def _first_owner(self, token: str, professional: bool) -> str | None:
        for key in self.token_owners.get(token, ()):
            if (self.name_keys[key][0] == "PROFESSIONAL") == professional:
                return key
        return None

    def professional_key(self, text: str) -> str | None:
        """Profesional al que pertenece `text` (un nombre o apellido), si se conoce."""
        for token in parse_name(text) or text.split():
            key = self._first_owner(norm(token), True)
            if key is not None:
                return key
        return None

    def set_professionals(self, names: list[str]) -> None:
        full = {" ".join(tokens) for raw in names
                if len(tokens := parse_name(raw)) > 1 and sum(_significant(t) for t in tokens) > 1}
        if full:
            alternatives = sorted({fuzzy_text_pattern(n, r",?\s+") for n in full}, key=len, reverse=True)
            self.professional_re = re.compile(rf"(?<![\w])(?:{'|'.join(alternatives)})(?![\w])", re.IGNORECASE)


def _end_boundary(value: str) -> str:
    """Límite derecho de un literal: tras un dígito basta con que no siga otro dígito."""
    return r"(?![0-9])" if value[-1:].isdigit() else r"(?![\w])"


def _significant(token: str) -> bool:
    plain = token.strip(".,'’-")
    return (len(plain) >= 3 and plain.lower() not in rules.PARTICLES
            and norm(plain) not in _NON_NAME_NORM and not rules.INITIAL_RE.match(token))


_NON_NAME_NORM = {norm(w) for w in rules.NON_NAME_WORDS}
_TITLES_NORM = {norm(w) for w in rules.TITLES}


# Sustantivos que encabezan un término clínico o una institución, no un nombre («Escala Glasgow se
# mantiene», «Unidad Coronaria recibe»): sólo para el sujeto con verbo clínico (rules.SUBJECT_PERSON_RE).
_OCR_LETTER = {"0": "o", "1": "l", "5": "s", "8": "b"}
_SUBJECT_NOT_NAME = frozenset("""
escala score test signo signos prueba maniobra clasificacion indice grado estadio tipo sindrome enfermedad
examen control unidad servicio hospital clinica centro consultorio cesfam programa protocolo equipo turno
glasgow apgar barthel sala box cama pabellon urgencia policlinico
""".split())


def parse_name(raw: str) -> list[str]:
    """Extrae la secuencia de tokens que forman un nombre propio al inicio de `raw`."""
    # «Núñez·RUT», «Núñez•RUT»: el OCR pegó el signo (y la palabra siguiente) al apellido
    tokens = raw.replace(",", " , ").replace("·", "· ").replace("•", "• ").replace("|", "| ").split()
    out: list[str] = []
    comma_used = False
    # quitar tratamientos iniciales (Dr., Sra., Mr. ...)
    while tokens and norm(tokens[0].rstrip(".")) in _TITLES_NORM:
        tokens.pop(0)
    for tok in tokens:
        if tok == ",":
            if out and not comma_used and len(out) <= 3:
                comma_used = True
                continue
            break
        bare = tok.rstrip(".:;·•|")
        lower = bare.lower()
        if not bare:
            break
        if out and lower in rules.PARTICLES and tok == bare:
            out.append(bare)
            continue
        if rules.INITIAL_RE.match(tok):
            out.append(tok)
            continue
        if not rules.NAME_TOKEN_RE.match(bare) or norm(bare) in _NON_NAME_NORM:
            break
        out.append(bare)
        if tok != bare:  # terminó con punto, dos puntos, etc.
            break
        if len(out) >= 7:
            break
    while out and (out[-1].lower() in rules.PARTICLES):
        out.pop()
    if not any(_significant(t) for t in out):
        return []
    return out


# --------------------------------------------------------------------------- extracción de valores rotulados

_ID_VALUE_RE = re.compile(r"^[A-Za-z]{0,4}[\s.\-]?\d[\dA-Za-z.\-/]*")
# Palabra pegada al final de un identificador por el OCR: "778201Previsión" -> "778201".
_GLUED_WORD_RE = re.compile(r"(?<=\d)[A-ZÁÉÍÓÚÑ][a-záéíóúñ]{2,}.*$")
_PHONE_VALUE_RE = re.compile(r"\+?\(?\d[\d\s().\-]{5,22}\d")
# Valor rotulado que el OCR dejó ilegible: se oculta igual (falla cerrado). Un RUT con los grupos
# separados ("14. 029. 171-4", "23. 613. 167 k"), un correo roto ("ana.rojasSsalud cl",
# "ana. rojas@salud. cl") o un nombre con la primera letra en minúscula ("isabel Soto Núñez").
_SPACED_ID_RE = re.compile(r"^\d[\d .:\-/]{3,20}[\dkK](?![\dA-Za-z])")


def _loose_email(value: str) -> str | None:
    v = value.strip()
    if 5 <= len(v) <= 60 and len(v.split()) <= 4 and ("@" in v or "." in v) and any(c.isalpha() for c in v):
        return v
    return None


def _cut_value(rest: str, address: bool = False) -> str:
    stop = rules.VALUE_STOP_RE.search(rest)
    if stop:
        rest = rest[: stop.start()]
    result = rules.clinical_result_start(rest)
    if result:  # un resultado clínico tras el valor es otro campo
        rest = rest[:result]
    nxt = rules.NEXT_LABEL_RE.search(rest)
    # en un domicilio, «Código postal=7500000» o «Unidad=905» siguen siendo parte del valor: sólo «:»
    # abre otro campo (revisión de Codex 8bb6657)
    if nxt and nxt.start() > 0 and not (address and nxt.group(0).endswith("=")):
        rest = rest[: nxt.start()]
    return rest.strip()


def _match_date(value: str) -> str | None:
    for pattern in rules.DATE_PATTERNS:
        m = pattern.search(value)
        if m and m.start() <= 2:
            return m.group(0)
    return None


def _signature_lines(text: str) -> list[tuple[int, int]]:
    """Líneas inmediatamente anteriores a una línea de profesión ("Médico Cirujano"): la firma."""
    lines: list[tuple[int, int]] = []
    previous: tuple[int, int] | None = None
    pos = 0
    for line in text.split("\n"):
        end = pos + len(line)
        if line.strip():
            if previous is not None and rules.PROFESSION_LINE_RE.match(line):
                lines.append(previous)
            previous = (pos, end)
        pos = end + 1
    return lines


def _signature_names(text: str) -> list[str]:
    """Nombres solos en la línea de firma ("Pedro Salinas Mora" / "Médico Cirujano")."""
    names = []
    for start, end in _signature_lines(text):
        line = text[start:end].strip().rstrip(".")
        tokens = parse_name(line)
        if 2 <= len(tokens) and " ".join(tokens) == " ".join(line.replace(",", " ").split()):
            names.append(line)
    return names


def _dash_mid_line(text: str, m: re.Match[str]) -> bool:
    """La etiqueta termina en « - » y no abre la línea: no es un campo («epicrisis paciente - …»)."""
    if not m.group(0).rstrip().endswith(("-", "–")):
        return False
    return bool(text[text.rfind("\n", 0, m.start()) + 1:m.start()].strip(" \t*#>-•"))


def _extract_labeled(knowledge: Knowledge, text: str, opts: Options) -> list[tuple[int, int]]:
    """Una sola pasada (regex combinada y precompilada) sobre el texto completo en minúsculas.

    Las reglas no cruzan saltos de línea; si la etiqueta queda sola al final de la línea
    ("Nombre:" + salto), el valor se toma de la línea siguiente.

    Devuelve los tramos de texto donde va el valor de una etiqueta de nombre.
    """
    name_spans: list[tuple[int, int]] = []
    length = len(text)
    lowered = rules.lower_same_length(text)
    regex, active = rules.combined_rules(bool(opts.anonymize_professionals),
                                         bool(opts.anonymize_addresses))
    signatures = _signature_lines(text)
    for m in regex.finditer(lowered):
        group = m.lastgroup or "r0"  # siempre hay un grupo con nombre (r0, r1, ...)
        rule = active[int(group[1:])]
        if rule.colon_required and _dash_mid_line(text, m):
            continue
        if rule.kind == "name" and rule.category != "PROFESSIONAL" and \
                any(a <= m.start() < b for a, b in signatures):
            # "Nombre: Pedro Salinas" + "Médico Cirujano" en la línea siguiente: es quien firma.
            if not opts.anonymize_professionals:
                continue
            rule = _SIGNATURE_RULE
        line_end = text.find("\n", m.end())
        line_end = length if line_end < 0 else line_end
        rest = text[m.end():line_end]
        address = rule.kind == "address"
        value = _cut_value(rest, address)
        span_end = line_end
        if not value and not rest.strip() and line_end < length:
            next_end = text.find("\n", line_end + 1)
            span_end = length if next_end < 0 else next_end
            value = _cut_value(text[line_end + 1: span_end], address)
        if value:
            _register_value(knowledge, rule, value)
            if address and span_end == line_end and not any(ch.isalpha() for ch in value) \
                    and sum("0" <= ch <= "9" for ch in value) >= 3:
                # «Código postal: 7500000»: un número solo no se busca en el resto del texto; se oculta
                # junto con su etiqueta (revisión de Codex 8bb6657)
                _register_value(knowledge, rule, text[m.start(): m.end() + rest.find(value) + len(value)])
            if rule.kind == "name":
                name_spans.append((m.end(), span_end))
                if span_end == line_end and line_end < length and len(parse_name(value)) <= 2:
                    # «Nombre: Jara» + «Rojas, Diego»: el nombre sigue en la línea de abajo (revisión de
                    # Codex aa02ac8, fuzz-00050). Sólo si esa línea entera es un nombre.
                    next_end = text.find("\n", line_end + 1)
                    next_end = length if next_end < 0 else next_end
                    below = text[line_end + 1:next_end]
                    if _name_continuation(below):
                        _register_value(knowledge, rule, below.strip().rstrip("."))
                        name_spans.append((line_end + 1, next_end))
            if rule.kind == "address" and span_end == line_end:
                # el resto de la misma línea tras un hueco, «|», «;» o « - »: «Interior=403», «CP 7500000»,
                # «Depto 12», la comuna (revisión de Codex 8bb6657)
                for part in _same_line_parts(rest[rest.find(value) + len(value):]):
                    _register_value(knowledge, rule, part)
            if rule.kind == "address" and line_end < length:
                # «Domicilio: Av.» / «Domicilio: Av. Pedro» + salto (y hasta dos líneas en blanco): la
                # dirección sigue abajo. Sólo si la línea parece una dirección: nunca otro campo
                # («Diagnóstico: …») ni un valor clínico («Glucosa 92 mg/dL») (revisión de Codex 9291a09).
                cont, cont_end = _next_line(text, line_end)
                if not any(ch.isdigit() for ch in value):
                    kind = _continuation_kind(cont)
                    if not (kind == "sure" or kind == "maybe" and _street_prefix_only(value)):
                        continue
                    _register_value(knowledge, rule, cont)
                    if not any(ch.isdigit() for ch in cont):
                        # la calle sin número y la numeración abajo («Los Aromos» + «2345, Providencia»)
                        nxt, nxt_end = _next_line(text, cont_end)
                        # la línea tal cual: el corte de valor se detiene en « - » («2345 - Providencia»)
                        house = _house_part(text[text.rfind("\n", 0, nxt_end) + 1:nxt_end]) if nxt else None
                        if house:
                            _register_value(knowledge, rule, house)
                            cont_end = nxt_end
                    cont, cont_end = _next_line(text, cont_end)
                # y el departamento o el block en la línea siguiente («Depto 503, Providencia»)
                if _UNIT_LINE_RE.match(cont.strip()):
                    _register_value(knowledge, rule, cont)
    return name_spans


def _name_continuation(line: str) -> bool:
    """Una línea que es entera un nombre de 2 a 4 palabras («Rojas, Diego», «Pérez Soto»)."""
    line = line.strip().rstrip(".")
    if not line or ":" in line or line.count(",") > 1 or len(line) > 60:
        return False
    tokens = parse_name(line)
    if not 2 <= len(tokens) <= 4 or " ".join(tokens) != " ".join(line.replace(",", " ").split()):
        return False
    return not any(norm(t) in _context_rejects() or norm(t) in _NON_NAME_NORM for t in tokens)


def _next_line(text: str, line_end: int) -> tuple[str, int]:
    """La siguiente línea con texto, saltando hasta dos líneas en blanco, y dónde termina."""
    pos = line_end
    for _ in range(3):
        if pos >= len(text):
            return "", len(text)
        nxt = text.find("\n", pos + 1)
        end = len(text) if nxt < 0 else nxt
        line = text[pos + 1: end]
        if line.strip():
            return _cut_value(line), end
        pos = end
    return "", pos


_CONT_LABEL_RE = re.compile(r"^[^\W\d_][\w .()/]{0,30}:")
# Un número con unidad («92 mg/dL», «20 mg», «3 días») o una fracción («120/80»): un valor clínico.
_CONT_UNIT_RE = re.compile(
    r"\d[ \t]*(?:mg|mcg|ug|g|kg|ml|dl|l|mmhg|mm|cm|ui|u|meq|mmol|lpm|rpm|%|x|hrs?|horas?|d[ií]as?|semanas?"
    r"|meses|años?)(?![^\W\d_])", re.IGNORECASE)
_CONT_FRACTION_RE = re.compile(r"\d[ \t]*/[ \t]*\d")
# Señales fuertes de dirección, aunque la calle tenga nombre clínico o común (revisión de Codex
# 1cbe184): «Colón 1234-B», «Brasil 1234/5», «21 de Mayo 987», «Depto 503, Providencia».
# Igual en `guard.py` (propio del verificador) y en `rust/core/src/detector.rs`.
_MONTHS = "enero|febrero|marzo|abril|mayo|junio|julio|agosto|septiembre|setiembre|octubre|noviembre|diciembre"
_CALENDAR_STREET_RE = re.compile(rf"^\d{{1,2}}[ \t]+de[ \t]+(?:{_MONTHS})[ \t]+(?P<n>\d{{1,5}})(?!\d)", re.IGNORECASE)
_HOUSE_SUFFIX_RE = re.compile(r"(?<!\d)\d{1,5}[ \t]?-[ \t]?[A-Za-z](?![^\W\d_])|(?<!\d)\d{1,5}[A-Z](?![^\W\d_])")
_BIG_FRACTION_RE = re.compile(r"(?<!\d)\d{4,5}[ \t]*/[ \t]*\d{1,4}(?!\d)")
_UNIT_LINE_RE = re.compile(
    r"^(?:depto|dpto|departamento|block|blk|torre|casa|piso|of|oficina|local|parcela|lote|sitio|condominio)"
    r"\.?[ \t]*(?:n[°º]\.?[ \t]*)?\d", re.IGNORECASE)
# Numeración al comienzo de la línea bajo una calle sin número: «2345», «2345, Providencia»,
# «2345 Providencia», «N° 2345, Providencia», «2345 - Providencia», «2345-B, Depto 601» (revisión de
# Codex f0619f3 y d36c9be). Sólo la parte del domicilio: la comuna con mayúscula o una unidad con número;
# nunca un campo siguiente («Hb=13.2») ni una dosis o un signo vital («2 comprimidos», «38,5 °C»).
_UNIT_WORDS = "depto|dpto|departamento|block|blk|torre|casa|piso|of|oficina|local|interior|int"
_HOUSE_PART_RE = re.compile(
    r"^(?P<num>(?:(?i:n[°º]|nro|n[úu]m|#)\.?[ \t]*)?\d{1,5}[A-Za-z]?(?:[ \t]*-[ \t]*[A-Za-z0-9]{1,3}(?![^\W\d_]))?)"
    r"(?P<tail>(?:(?:[ \t]*[,\-–][ \t]*|[ \t]+)(?:(?i:" + _UNIT_WORDS + r")\.?[ \t]*(?:(?i:n[°º])\.?[ \t]*)?"
    r"\d{1,5}[A-Za-z]?|[A-ZÁÉÍÓÚÑ][^\W\d_]*(?![\w°º⁺₀-₉+]*[ \t]*[=:])))*)")


def _house_part(line: str) -> str | None:
    v = line.strip()
    m = _HOUSE_PART_RE.match(v)
    if not m or (not m.group("tail") and v[m.end():].strip()):
        return None
    words = [norm(w) for w in re.findall(r"[^\W\d_]+", m.group("tail"))]
    head = next((w for w in words if w not in _UNIT_WORDS.split("|")), "")
    if head and (head in _context_rejects() or head in _NON_NAME_NORM):
        return None
    return m.group(0).rstrip(" ,-–")


_CONT_PARTICLES = frozenset({"de", "del", "la", "las", "los", "el", "y"})

# Resto de la línea de un domicilio cortado por un separador: cada tramo que sea parte de la vivienda
# (unidad con número o letra, código postal, comuna con mayúscula). Se detiene en el primer tramo que
# no lo sea (otro campo, un resultado, un signo vital). Igual en `rust/core/src/detector.rs`.
_TAIL_SEP_RE = re.compile(r"(?:[ \t]*[|;,][ \t]*|[ \t]+[-–][ \t]+|[ \t]+)")
_TAIL_PART_RE = re.compile(
    r"(?i:" + _UNIT_WORDS + r"|unidad|parcela|lote|sitio|condominio)\.?(?![^\W\d_])[ \t]*[=:#]?[ \t]*"
    r"(?:(?i:n[°º])\.?[ \t]*)?(?:[A-Za-z]?\d{1,5}[A-Za-z]?|[A-Z])(?![\w])"
    r"|(?i:c\.?[ \t]?p\.?|c[oó]digo[ \t]+postal)(?![^\W\d_])[ \t]*[=:#]?[ \t]*\d{3,8}(?![\w])")
_TAIL_COMMUNE_RE = re.compile(
    r"[A-ZÁÉÍÓÚÑ][^\W\d_]+(?:[ \t]+(?:de|del|la|las|los|el|y|[A-ZÁÉÍÓÚÑ][^\W\d_]+)){0,3}"
    r"(?=[ \t]*(?:$|[|;,]|[ \t]-[ \t]|[ \t]{2}|\t))")

_TAIL_NOT_COMMUNE = frozenset({"sin", "con", "no", "por", "en", "para", "se", "muy", "bajo", "sobre"})


def _same_line_parts(tail: str) -> list[str]:
    parts: list[str] = []
    pos = 0
    while pos < len(tail):
        sep = _TAIL_SEP_RE.match(tail, pos)
        if not sep:
            break
        start = sep.end()
        m = _TAIL_PART_RE.match(tail, start)
        if not m:
            c = _TAIL_COMMUNE_RE.match(tail, start)
            raw = re.findall(r"[^\W\d_]+", c.group(0)) if c else []
            words = [norm(w) for w in raw if norm(w) not in _CONT_PARTICLES]
            # ninguna palabra clínica o común («Sin Alergias»); una sigla sola no es comuna («HTA»)
            if not words or norm(raw[0]) in _TAIL_NOT_COMMUNE \
                    or any(w in _context_rejects() or w in _NON_NAME_NORM for w in words) \
                    or len(raw) == 1 and raw[0].isupper():
                break
            m = c
        assert m is not None
        parts.append(m.group(0))
        pos = m.end()
    return parts


def _address_signal(v: str) -> bool:
    """La línea tiene forma de dirección aunque su primera palabra sea clínica o común."""
    cal = _CALENDAR_STREET_RE.match(v)
    if cal and not 1900 <= int(cal.group("n")) <= 2100:
        return True
    return bool(_HOUSE_SUFFIX_RE.search(v) or _BIG_FRACTION_RE.search(v) or _UNIT_LINE_RE.match(v))


def _continuation_kind(line: str) -> str | None:
    """«sure»: parece el resto de una dirección (palabras y número); «maybe»: sólo palabras."""
    v = line.strip()
    if not v or v.startswith("[") or _CONT_LABEL_RE.match(v) or _CONT_UNIT_RE.search(v):
        return None
    if _address_signal(v):
        return "sure"
    if _CONT_FRACTION_RE.search(v):
        return None
    words = [norm(w) for w in re.findall(r"[^\W\d_]+", v)]
    head = next((w for w in words if w not in _CONT_PARTICLES), "")
    if not head or head in _context_rejects() or head in _NON_NAME_NORM:
        return None
    if any(ch.isdigit() for ch in v):
        return "sure"
    return "maybe" if len(words) >= 2 else None


# Tipo de vía sin el resto de la dirección («Domicilio: Av.»): la dirección sigue en otra línea.
STREET_PREFIXES = frozenset(
    "av avda avenida calle pasaje psje pje camino pob poblacion villa jiron jr calzada diagonal carrera cra "
    "street st road rd avenue ave".split())


def _street_prefix_only(value: str) -> bool:
    words = [norm(w) for w in re.findall(r"[^\W\d_]+", value)]
    return 1 <= len(words) <= 2 and all(w in STREET_PREFIXES for w in words) and not any(c.isdigit() for c in value)


_SIGNATURE_RULE = rules.LabelRule("PROFESSIONAL", "name", ())


def _register_value(knowledge: Knowledge, rule: rules.LabelRule, value: str) -> None:
    kind = rule.kind
    if kind == "name":
        fixed = value[:1].upper() + value[1:]
        if value[:1].islower() and not parse_name(value) and len(parse_name(fixed)) >= 2:
            # el nombre (con mayúscula) y además el texto tal cual (los nombres sólo se buscan
            # con mayúscula inicial, para no tomar palabras comunes)
            knowledge.add_value(rule.category, " ".join(value.split()[:len(parse_name(fixed))]))
            value = fixed
        elif len(parse_name(value)) < 2 and (loose := _context_person_name(value)):
            # en minúscula o con un parentesco delante ("Contacto: hermano jürgen müller"): igual
            # que tras un contexto de persona
            knowledge.add_value(rule.category, loose)
            if given := _comma_given_names(value, loose):
                # «paciente: díaz quispe, paula»: el nombre de pila tras la coma (fuzz, minúsculas)
                knowledge.add_value(rule.category, given[0])
                loose = f"{loose} {given[1]}"
            value = _capitalized(loose)
        knowledge.add_name(rule.category, value)
    elif kind == "date":
        date = _match_date(value)
        if date:
            knowledge.add_value(rule.category, date)
    elif kind == "id":
        if _match_date(value):
            return
        m = _ID_VALUE_RE.match(_GLUED_WORD_RE.sub("", value))
        best = m.group(0).rstrip(".-/") if m and sum(c.isdigit() for c in m.group(0)) >= 3 else ""
        s = _SPACED_ID_RE.match(value.lstrip(" ,.;:"))
        if s and sum(c.isdigit() for c in s.group(0)) >= max(5, sum(c.isdigit() for c in best) + 1):
            best = s.group(0)  # el OCR partió el número: se toma completo
        if best:
            knowledge.add_value(rule.category, best)
    elif kind == "phone":
        for m in _PHONE_VALUE_RE.finditer(value):
            if sum(c.isdigit() for c in m.group(0)) >= 7:
                knowledge.add_value(rule.category, m.group(0).strip())
    elif kind == "email":
        m = rules.EMAIL_RE.search(value)
        if m:
            knowledge.add_value(rule.category, m.group(0))
        elif guess := _loose_email(value):
            knowledge.add_value(rule.category, guess)
    elif kind == "address":
        if any(c.isalpha() for c in value) and len(value) >= 3:
            knowledge.add_value(rule.category, value)
    else:
        knowledge.add_value(rule.category, value)


def _professional_names(text: str) -> list[str]:
    """Nombres que las reglas identifican como profesionales (etiqueta, tratamiento, profesión o
    firma), se anonimicen o no."""
    names: list[str] = []

    class _Collector(Knowledge):
        def add_name(self, category: str, raw: str) -> None:
            if category == "PROFESSIONAL":
                names.append(raw)

    _extract_labeled(_Collector(set()), text, Options(anonymize_professionals=True, anonymize_addresses=False))
    for pattern in rules.PROFESSIONAL_PATTERNS:
        names.extend(m.group("name") for m in pattern.finditer(text))
    names.extend(_signature_names(text))
    return names


def _professional_tokens(text: str) -> set[str]:
    """Palabras de los nombres de profesionales (para que el NER no los tome como personas)."""
    return {norm(t) for raw in _professional_names(text) for t in parse_name(raw) if _significant(t)}


def _ner_pass(knowledge: Knowledge, text: str, opts: Options, lang: str) -> dict[str, Any]:
    """Agrega nombres (y organizaciones) del NER a la propagación habitual."""
    summary: dict[str, Any] = {"used": False, "model": ner_engine.available_models().get(lang),
                               "persons": 0, "orgs": 0}
    if not opts.ner or not ner_engine.available(lang):
        return summary
    try:
        threshold = min(0.99, max(0.3, float(opts.ner_threshold)))
    except (TypeError, ValueError):
        threshold = ner_engine.DEFAULT_THRESHOLD
    # Palabras de etiqueta («Teléfono», «Nombre»...), excepciones del usuario y, si no se
    # anonimizan profesionales, sus nombres: el modelo no distingue roles.
    stop = set(knowledge.whitelist | knowledge.excluded | _NON_NAME_NORM)
    if not opts.anonymize_professionals:
        stop |= _professional_tokens(text)
    for entity in ner_engine.find_entities(text, lang, threshold, orgs=bool(opts.ner_orgs), stop=frozenset(stop)):
        if entity.label == "PERSON":
            knowledge.add_name("PERSON", entity.text)
            summary["persons"] += 1
        else:
            knowledge.add_value("ORGANIZATION", entity.text)
            summary["orgs"] += 1
    summary["used"] = True
    return summary


_CONTEXT_WORD_RE = re.compile(rf"^[{rules.LETTER}]+(?:['’\\-][{rules.LETTER}]+)*$")
_CONTEXT_PARTICLES = frozenset({"de", "del", "la", "las", "los", "van", "von", "da", "di"})


@functools.lru_cache(maxsize=1)
def _context_rejects() -> frozenset[str]:
    """Términos clínicos (sin la sección de epónimos: «Wilson» o «Bell» también son apellidos)."""
    path = Path(__file__).resolve().parent / "data" / "clinical_terms.txt"
    words: set[str] = set()
    skip = False
    for line in path.read_text(encoding="utf-8").splitlines():
        if line.startswith("# ---"):
            skip = "ep" in line and "nimos" in line
        if skip:
            continue
        words.update(norm(w) for w in line.split("#", 1)[0].split())
    return frozenset(words)


def _capitalized(name: str) -> str:
    return " ".join(t if norm(t) in _CONTEXT_PARTICLES else t[:1].upper() + t[1:] for t in name.split())


# Terminaciones de adjetivos clínicos habituales («diabetico», «consciente», «orientada», «afebril»):
# tras la coma no se toman como nombre de pila, para no ocultar el estado del paciente.
_CLINICAL_ADJ_RE = re.compile(r"(?:ic[oa]|ad[oa]|id[oa]|ente|il|os[oa]|iv[oa]|dor[a]?|ant[e])s?$")


# Forma de término clínico (procedimiento, inflamación, estado): «colecistectomía», «apendicitis»,
# «postoperado». En un listado de camas, el campo con una de estas palabras no es un nombre.
_CLINICAL_WORD_RE = re.compile(
    r"(?:ectomia|tomia|stomia|plastia|scopia|grafia|itis|osis|emia|algia|patia|operad[oa]s?)$|^post|^pre$")


_BED_FIELD_END_RE = re.compile(rf"[ \t]*[,.(\-–]?[ \t]*(?:{rules._ID_WORDS})(?![\w])|\.[ \t]+\S")


def _comma_given_names(value: str, loose: str) -> tuple[str, str] | None:
    """«díaz quispe, paula»: apellidos de un nombre rotulado, coma y nombre de pila, en minúscula.

    Devuelve (texto tal cual desde los apellidos hasta el nombre de pila, nombre de pila) o None. Como
    en `parse_name`, hasta tres palabras antes de la coma; después, una o dos palabras que terminan el
    campo (fin de línea o separador) y no son términos clínicos ni palabras comunes.
    """
    words = loose.split()
    if len(words) > 3:
        return None
    m = re.search(r"[ \t]+".join(map(re.escape, words)) + r"[ \t]*,[ \t]*", value)
    if not m:
        return None
    tail = re.match(r"([^\W\d_]{2,})(?:[ \t]+([^\W\d_]{2,}))?[ \t]*(?=$|\n|[|;\t]|[ \t]{2,})", value[m.end():])
    if not tail:
        return None
    rejects = _context_rejects()
    given = [w for w in tail.groups() if w]
    for w in given:
        key = norm(w)
        if (key in rejects or key in _CONTEXT_PARTICLES or key in rules.PERSON_CONTEXT_STOP
                or key in rules.PERSON_CONTEXT_LEAD or w.lower() in rules.NON_NAME_WORDS
                or key in rules.NON_NAME_WORDS or _CLINICAL_ADJ_RE.search(key)):
            return None
    return value[m.start():m.end() + tail.end()].rstrip(), " ".join(given)


def _context_person_name(rest: str) -> str:
    """Nombre tras un contexto de persona (PERSON_CONTEXT_RE), con o sin mayúsculas; "" si no hay.

    Se saltan artículos y parentescos; el nombre son las palabras siguientes (2 a 5, partículas
    aparte) hasta una palabra funcional, un verbo o estado habitual, un término clínico, un número
    o un signo de puntuación.
    """
    words = rest.split()[:12]
    i = 0
    while i < len(words):  # artículos, posesivos y parentescos ("a su hija,")
        core = words[i].strip(":,;.()\"'«»")
        if norm(core) not in rules.PERSON_CONTEXT_LEAD:
            break
        i += 1
    rejects = _context_rejects()
    kept: list[str] = []
    for word in words[i:]:
        core = word.strip("\"'«»(")
        ends = core != core.rstrip(".,;:)")
        core = core.rstrip(".,;:)")
        key = norm(core)
        if not _CONTEXT_WORD_RE.match(core) or len(core) < 2 and key not in _CONTEXT_PARTICLES:
            break
        if key in _CONTEXT_PARTICLES:
            if not kept or ends:
                break
            kept.append(core)
            continue
        if (key in rules.PERSON_CONTEXT_STOP or key in rules.PERSON_CONTEXT_LEAD or key in rejects
                or core.lower() in rules.NON_NAME_WORDS or key in rules.NON_NAME_WORDS):
            break
        kept.append(core)
        if ends or len(kept) >= 7:
            break
    while kept and norm(kept[-1]) in _CONTEXT_PARTICLES:
        kept.pop()
    if sum(norm(w) not in _CONTEXT_PARTICLES for w in kept) < 2:
        return ""  # un nombre suelto no basta
    return " ".join(kept)


def build_knowledge(text: str, opts: Options, lang: str | None = None) -> Knowledge:
    excluded = {norm(v) for v in opts.exclude} | {norm_digits(v) for v in opts.exclude if norm_digits(v)}
    knowledge = Knowledge(excluded, opts.whitelist)

    if opts.only_custom:  # sólo las palabras del usuario: ni reglas, ni patrones, ni NER
        knowledge.ner_summary = {"used": False}
        for term in opts.custom_terms:
            knowledge.add_custom(term)
        return knowledge.compile()

    labeled_names = _extract_labeled(knowledge, text, opts)

    professionals = _professional_names(text)
    knowledge.set_professionals(professionals)
    if opts.anonymize_professionals:
        for name in professionals:
            knowledge.add_name("PROFESSIONAL", name)
    for pattern in rules.PERSON_PATTERNS:
        for m in pattern.finditer(text):
            knowledge.add_name("PERSON", m.group("name"))
    # Nombres sin etiqueta (por contexto): nunca un profesional ya reconocido ("Médico tratante:
    # Dr. Andrés Valenzuela Ortiz RUT ..."), aunque esté junto a un RUT, ni un trozo de un nombre
    # ya rotulado ("Paciente: Pérez, Juan RUT ..."): la etiqueta manda en su propia línea.
    pro_tokens = [{norm(t) for t in parse_name(n) if _significant(t)} for n in professionals]
    for pattern in rules.CONTEXT_PERSON_PATTERNS:
        for m in pattern.finditer(text):
            if any(a <= m.start("name") < b for a, b in labeled_names):
                continue
            sig = {norm(t) for t in parse_name(m.group("name")) if _significant(t)}
            if sig and not any(sig <= p or len(sig & p) >= 2 for p in pro_tokens if p):
                knowledge.add_name("PERSON", m.group("name"))
    for m in rules.SUBJECT_PERSON_RE.finditer(text):
        raw = m.group("name")
        # «Marta R0jas»: se valida como «Marta Rojas»; un dígito confundido por palabra, como máximo.
        clean = rules.OCR_DIGIT_RE.sub(lambda d: _OCR_LETTER[d.group(0)], raw)
        damaged = clean != raw
        if damaged and any((n := len(rules.OCR_DIGIT_RE.findall(w))) > 1 or (n and (len(w) < 4 or len(w) - n < 3))
                           for w in raw.split()):
            continue  # «A1c», «R00jas»: no es una letra confundida en un nombre
        tokens = [norm(t) for t in parse_name(clean)]
        if len(tokens) < 2 or any(t in _context_rejects() or t in _NON_NAME_NORM or t in _SUBJECT_NOT_NAME
                                  for t in tokens) \
                or any(a <= m.start("name") < b for a, b in labeled_names):
            continue
        sig = {norm(t) for t in parse_name(clean) if _significant(t)}
        if sig and not any(sig <= p or len(sig & p) >= 2 for p in pro_tokens if p):
            if damaged:
                # La forma dañada se oculta tal cual, y también cada palabra dañada sola («R0jas» repetido).
                # El nombre leído («Marta Rojas») se busca en todo el documento; «1» puede ser «l» o «i».
                knowledge.add_value("PERSON", raw)
                for w in raw.split():
                    if rules.OCR_DIGIT_RE.search(w):
                        knowledge.add_value("PERSON", w)
                knowledge.add_name("PERSON", clean)
                if "1" in raw:
                    knowledge.add_name("PERSON", rules.OCR_DIGIT_RE.sub(
                        lambda d: "i" if d.group(0) == "1" else _OCR_LETTER[d.group(0)], raw))
            else:
                knowledge.add_name("PERSON", raw)

    # Persona tras un contexto fuerte (familiar, acompañante, contacto de emergencia...), con o
    # sin mayúsculas y aunque el nombre no sea conocido ("su madre renata flores"): el texto tal
    # cual se oculta en cualquier forma, y el nombre con mayúsculas también, como en una etiqueta.
    for m in rules.PERSON_CONTEXT_RE.finditer(text):
        line_end = text.find("\n", m.end())
        rest = text[m.end():line_end if line_end >= 0 else len(text)]
        if not rest.strip(" \t:,") and line_end >= 0:  # el OCR dejó el nombre en la línea siguiente
            nxt = text.find("\n", line_end + 1)
            rest = text[line_end + 1:nxt if nxt >= 0 else len(text)]
        name = _context_person_name(rest)
        if not name or any(a <= m.end() < b for a, b in labeled_names):
            continue
        fixed = _capitalized(name)
        sig = {norm(t) for t in parse_name(fixed) if _significant(t)}
        if sig and not any(sig <= p or len(sig & p) >= 2 for p in pro_tokens if p):
            knowledge.add_value("PERSON", name)
            knowledge.add_name("PERSON", fixed)

    # Listado de camas: el campo tras «Cama N:» es el paciente si tiene forma de nombre (dos palabras o
    # más sin términos clínicos, como tras un contexto de persona; «Cama 3: paciente estable» no).
    for m in rules.BED_ROSTER_RE.finditer(text):
        line_end = text.find("\n", m.end())
        rest = text[m.end():line_end if line_end >= 0 else len(text)]
        # el campo: hasta un separador, la etiqueta siguiente («. Dg:») o el documento («, RUT …»)
        field = _cut_value(rest)
        if cut := _BED_FIELD_END_RE.search(field):
            field = field[:cut.start()]
        field = field.rstrip(" \t,.;")
        rejects = _context_rejects()
        if any(norm(w.strip(".,;:()")) in rejects or _CLINICAL_WORD_RE.search(norm(w.strip(".,;:()")))
               for w in field.split()):
            continue  # «Cama 7: Post operado colecistectomía»: un término clínico en el campo
        name = _context_person_name(field)
        if not name or any(a <= m.end() < b for a, b in labeled_names):
            continue
        raw = name
        if given := _comma_given_names(field, name):
            raw, name = given[0], f"{name} {given[1]}"
        fixed = _capitalized(name)
        sig = {norm(t) for t in parse_name(fixed) if _significant(t)}
        if sig and not any(sig <= p or len(sig & p) >= 2 for p in pro_tokens if p):
            knowledge.add_value("PATIENT", raw)
            knowledge.add_name("PATIENT", fixed)

    if identifiers.resolver_region(opts.region) is not None:
        for hit in identifiers.contextuales(text):
            category, label = _identifier_category(hit.etiqueta)
            knowledge.add_value(category, hit.texto, label)
    if _chile_active(opts.region):
        # RUT deteriorado por el OCR o sin formato (módulo 11 + contexto, ver rut_ocr.py): se oculta
        # donde aparezca y también su forma normal en el resto del documento.
        for cand in rut_ocr.find(text):
            knowledge.add_value("ID", cand.canonical, "RUN_CL")
            if "\n" in cand.raw:  # partido entre líneas: cada trozo también (se redacta por línea)
                for piece in cand.raw.split("\n"):
                    if sum(c in "0123456789" for c in piece) >= 3:
                        knowledge.add_value("ID", piece.strip(), "RUN_CL")

    knowledge.ner_summary = _ner_pass(knowledge, text, opts, lang) if lang else {"used": False}

    for term in opts.custom_terms:
        knowledge.add_custom(term)
    return knowledge.compile()


def _chile_active(region: str | None) -> bool:
    countries = identifiers.resolver_region(region)
    return countries is not None and (not countries or "CL" in countries)


def _identifier_category(etiqueta: str) -> tuple[str, str | None]:
    """Etiqueta del módulo de identificadores -> (categoría, marcador específico)."""
    if etiqueta == "FICHA_CLINICA":
        return "RECORD", None  # usa el marcador localizado [N_FICHA] / [RECORD_NO]
    return "ID", etiqueta


# Marcadores específicos que se traducen según el idioma de salida.
LOCALIZED_LABELS = {
    "PASAPORTE": {"es": "PASAPORTE", "en": "PASSPORT"},
    "NUMERO": {"es": "NUMERO", "en": "NUMBER"},
}


# --------------------------------------------------------------------------- redacción

@dataclass
class Span:
    start: int
    end: int
    category: str
    key: str
    label: str | None = None
    rank: int = 2  # desempate ante el mismo texto: menor = más específico

    @property
    def length(self) -> int:
        return self.end - self.start


_DIGIT_RE = re.compile(r"\d")
_URL_HINT_RE = re.compile(r"www\.|https?://", re.IGNORECASE)

_JOINABLE_GAP = re.compile(r"^[\s,]*(?:(?:de|del|la|las|los|y|e|van|von|da|di)[\s,]+)*$", re.IGNORECASE)


class Redactor:
    def __init__(self, knowledge: Knowledge, opts: Options, lang: str):
        self.knowledge = knowledge
        self.opts = opts
        self.lang = lang if lang in PLACEHOLDERS else "es"
        self.countries = identifiers.resolver_region(opts.region)
        self.chile = _chile_active(opts.region)
        self.numbers: dict[tuple[str, str], int] = {}
        self.per_category: dict[str, int] = {}
        self.report: dict[str, dict[str, Any]] = {}

    # ---------------------------------------------------------------- placeholders
    def placeholder(self, category: str, key: str, specific: str | None = None) -> str:
        if specific:
            label = LOCALIZED_LABELS.get(specific, {}).get(self.lang, specific)
        else:
            label = PLACEHOLDERS[self.lang].get(category, category)
        if self.opts.replacement_style == "tag":
            return f"[{label}]"
        number_key = (label, key)
        if number_key not in self.numbers:
            self.per_category[label] = self.per_category.get(label, 0) + 1
            self.numbers[number_key] = self.per_category[label]
        return f"[{label}_{self.numbers[number_key]}]"

    # ---------------------------------------------------------------- spans
    def _literal_spans(self, text: str, spans: list[Span]) -> None:
        kn = self.knowledge
        for matcher in (kn.term_matcher, kn.digit_matcher):
            if matcher is None:
                continue
            for start, end, candidates in matcher.finditer(text):
                upper = text[start].isupper()
                for lit in candidates:
                    if lit.name_token and not upper:
                        continue
                    spans.append(Span(start, end, lit.category, lit.key, lit.label, 1 if lit.label else 2))
                    break
        for regex, table, keyfn in ((kn.text_re, kn.text_lookup, lookup_key),
                                    (kn.digit_re, kn.digit_lookup, norm_digits)):
            if regex is None:
                continue
            for m in regex.finditer(text):
                found = m.group(0)
                for lit in table.get(keyfn(found), ()):
                    if lit.name_token and not found[:1].isupper():
                        continue
                    spans.append(Span(m.start(), m.end(), lit.category, lit.key, lit.label,
                                      1 if lit.label else 2))
                    break

    def _find_spans(self, text: str) -> list[Span]:
        spans: list[Span] = []
        self._literal_spans(text, spans)
        if self.opts.only_custom:  # sin correos, teléfonos, identificadores ni fechas automáticos
            return spans

        # Filtros rápidos: casi todos los patrones necesitan dígitos, "@" o "www/http".
        has_digit = _DIGIT_RE.search(text) is not None
        if "@" in text:
            self._pattern_spans(text, spans, rules.EMAIL_RE, "EMAIL")
        if _URL_HINT_RE.search(text):
            self._pattern_spans(text, spans, rules.URL_RE, "URL")
        if has_digit:
            self._digit_spans(text, spans)
        if (self.countries is not None or self.opts.aggressive_numbers) and \
                (rules.ID_CANDIDATE_RE.search(text) or (has_digit and self.chile)):
            self._identifier_spans(text, spans)

        spans = self._professional_context(text, spans)

        wl = self.knowledge.whitelist_re
        if wl is not None and spans:
            allowed = [(m.start(), m.end()) for m in wl.finditer(text)]
            if allowed:
                spans = [s for s in spans if not any(a <= s.start and s.end <= b for a, b in allowed)]
        return spans

    def _professional_context(self, text: str, spans: list[Span]) -> list[Span]:
        """Nombres dentro del nombre de un profesional ("Dr. González", "Enfermera Ana Rojas").

        Un apellido que comparte con el paciente no debe ocultarse como [PACIENTE]: si los
        profesionales no se anonimizan, queda visible; si se anonimizan, lleva su marcador.
        """
        if not any(s.category in NAME_CATEGORIES and s.category != "PROFESSIONAL" for s in spans):
            return spans
        ranges = [m.span("name") for pattern in rules.PROFESSIONAL_PATTERNS for m in pattern.finditer(text)]
        if self.knowledge.professional_re is not None:
            ranges += [m.span() for m in self.knowledge.professional_re.finditer(text)]
        if not ranges:
            return spans
        out = []
        for span in spans:
            # Sólo una palabra suelta (el apellido compartido): el nombre completo de un paciente
            # nunca queda visible, aunque vaya tras una profesión ("Residente Juan Pérez Soto").
            inside = span.category in NAME_CATEGORIES and span.category != "PROFESSIONAL" and \
                len(text[span.start:span.end].split()) == 1 and \
                any(a <= span.start and span.end <= b for a, b in ranges)
            if not inside:
                out.append(span)
            elif self.opts.anonymize_professionals:
                key = self.knowledge.professional_key(text[span.start:span.end])
                out.append(Span(span.start, span.end, "PROFESSIONAL", key, rank=span.rank) if key else span)
        return out

    def _pattern_spans(self, text: str, spans: list[Span], regex: re.Pattern[str], category: str,
                       digits: bool = False) -> None:
        excluded = self.knowledge.is_excluded
        for m in regex.finditer(text):
            value = m.group(0)
            if excluded(value):
                continue
            key = f"{category}:{norm_digits(value) if digits else norm(value)}"
            spans.append(Span(m.start(), m.end(), category, key))

    def _digit_spans(self, text: str, spans: list[Span]) -> None:
        add_pattern = functools.partial(self._pattern_spans, text, spans)
        if rules.IP_HINT_RE.search(text):
            add_pattern(rules.IP_RE, "IP")
        if rules.ID_CANDIDATE_RE.search(text):
            for regex in rules.ID_PATTERNS:
                add_pattern(regex, "ID", digits=True)
            if self.chile:
                add_pattern(rules.MOBILE_CL_RE, "PHONE", digits=True)
            for regex in rules.PHONE_PATTERNS:
                add_pattern(regex, "PHONE", digits=True)
        if self.opts.anonymize_addresses:
            for regex in rules.ADDRESS_PATTERNS:
                add_pattern(regex, "ADDRESS")
        if self.opts.anonymize_all_dates:
            for regex in rules.DATE_PATTERNS:
                add_pattern(regex, "DATE")

    def _identifier_spans(self, text: str, spans: list[Span]) -> None:
        excluded = self.knowledge.is_excluded
        # Identificadores por país (validados con dígito verificador cuando existe).
        hits = identifiers.estructurales(text, self.countries) if self.countries is not None else []
        if self.opts.aggressive_numbers:
            hits += identifiers.agresivos(text)
        if self.chile:
            hits += [identifiers.Hallazgo(c.start, c.end, c.canonical, "RUN_CL", "estructural")
                     for c in rut_ocr.find(text)]
        for hit in hits:
            if excluded(hit.texto):
                continue
            category, label = _identifier_category(hit.etiqueta)
            rank = 3 if hit.capa == "agresiva" else 0
            spans.append(Span(hit.inicio, hit.fin, category, f"{category}:{norm_digits(hit.texto)}",
                              label, rank))

    @staticmethod
    def _resolve(text: str, spans: list[Span]) -> list[Span]:
        # A igual longitud gana lo más específico. La capa agresiva (rank 3, "[NUMERO]") siempre
        # pierde frente a un dato reconocido (p. ej. N° de ficha), sea cual sea su categoría.
        spans.sort(key=lambda s: (-s.length, s.rank >= 3, CATEGORY_PRIORITY.get(s.category, 99),
                                  s.rank, s.start))
        chosen: list[Span] = []
        for span in spans:
            overlapping = sorted((c for c in chosen if span.start < c.end and c.start < span.end),
                                 key=lambda c: c.start)
            if not overlapping:
                chosen.append(span)
                continue
            # El que pierde no se descarta entero: lo que queda fuera del ganador también es un dato
            # («Dra. Begoña Zalba Etayo Avda. San Juan 13»: profesional y dirección se tocan).
            at = span.start
            for c in [*overlapping, Span(span.end, span.end, "", "")]:
                a, b = at, min(c.start, span.end)
                while a < b and not text[a].isalnum():
                    a += 1
                while b > a and not text[b - 1].isalnum():
                    b -= 1
                if b - a >= 2:
                    chosen.append(Span(a, b, span.category, span.key, span.label, span.rank))
                at = max(at, c.end)
        chosen.sort(key=lambda s: s.start)
        return chosen

    def _merge_names(self, text: str, spans: list[Span]) -> list[Span]:
        merged: list[Span] = []
        for span in spans:
            if (merged and span.category in NAME_CATEGORIES and merged[-1].key == span.key
                    and _JOINABLE_GAP.match(text[merged[-1].end:span.start])):
                merged[-1] = Span(merged[-1].start, span.end, span.category, span.key)
            else:
                merged.append(span)
        return merged

    def locate(self, text: str) -> list[tuple[int, int, str]]:
        """Tramos a ocultar en `text`: (inicio, fin, marcador). No modifica el reporte.

        Usa las mismas reglas que `redact` (y los mismos números de marcador si el valor ya se
        vio): sirve para ubicar los datos en otra representación del documento (PDF censurado).
        """
        if not text or not text.strip():
            return []
        spans = self._merge_names(text, self._resolve(text, self._find_spans(text)))
        return [(s.start, s.end, self.placeholder(s.category, s.key, s.label)) for s in spans]

    def redact(self, text: str) -> str:
        if not text or not text.strip():
            return text
        spans = self._merge_names(text, self._resolve(text, self._find_spans(text)))
        if not spans:
            return text
        out, pos = [], 0
        for span in spans:
            original = text[span.start:span.end]
            replacement = self.placeholder(span.category, span.key, span.label)
            out.append(text[pos:span.start])
            out.append(replacement)
            pos = span.end
            report_key = replacement if self.opts.replacement_style != "tag" else f"{replacement}|{span.key}"
            entry = self.report.setdefault(report_key, {
                "category": span.category, "placeholder": replacement,
                "values": [], "count": 0,
            })
            entry["count"] += 1
            clean = " ".join(original.split())
            if clean not in entry["values"]:
                entry["values"].append(clean)
        out.append(text[pos:])
        return "".join(out)

    def entities(self) -> list[dict[str, Any]]:
        items = sorted(self.report.values(),
                       key=lambda e: (CATEGORY_PRIORITY.get(e["category"], 99), e["placeholder"]))
        return [dict(e) for e in items]
