"""Segundo detector de privacidad, independiente del motor principal (`detector.py`).

Revisa el resultado ya anonimizado (y, si se le da, el original) con reglas propias: no usa las
entidades, diccionarios ni expresiones regulares del detector. Su objetivo es encontrar lo que el
motor principal nunca reconoció. Lo usa `file_guard.py` sobre el archivo final serializado en
memoria, antes de escribirlo.

Hallazgos:
- **critical**: dato personal casi seguro (correo, RUT válido con formato o con etiqueta,
  teléfono con forma de teléfono, valor sin ocultar tras una etiqueta de identidad, nombre tras un
  contexto de persona, palabra del nombre del paciente del original que reaparece). Bloquea.
- **review**: candidato ambiguo (secuencia de palabras con mayúscula que parece un nombre, número
  largo sin contexto). No bloquea por sí solo; se informa para revisión.

Un hallazgo nunca lleva el valor: sólo la categoría, la regla, la severidad, la página (si se
conoce) y la posición en el texto revisado (para resaltarlo localmente en la interfaz).
Ante un error interno, `scan` devuelve un hallazgo crítico (`guard_error`): ante la duda, bloquear.
"""

from __future__ import annotations

import re
import unicodedata
from dataclasses import asdict, dataclass, replace
from pathlib import Path

CRITICAL = "critical"
REVIEW = "review"

_UP = ("A-ZÁÉÍÓÚÑÜÀÈÌÒÙÂÊÎÔÛÄËÏÖÇÃÅÆÐÕØÝÞĀĂĄĆĈĊČĎĐĒĔĖĘĚĜĞĠĢĤĦĨĪĬĮİĲĴĶĹĻĽĿŁŃŅŇŊŌŎŐŒŔŖŘŚŜŞŠŢŤŦŨŪŬŮŰŲ"
       "ŴŶŸŹŻŽƠƯȘȚẠẢẤẦẨẪẬẮẰẲẴẶẸẺẼẾỀỂỄỆỈỊỌỎỐỒỔỖỘỚỜỞỠỢỤỦỨỪỬỮỰỲỴỶỸ")
_LO = ("a-záéíóúñüàèìòùâêîôûäëïöçßãåæðõøýþÿāăąćĉċčďđēĕėęěĝğġģĥħĩīĭįıĳĵķĸĺļľŀłńņňŉŋōŏőœŕŗřśŝşšţťŧũū"
       "ŭůűųŵŷźżžſơưșțạảấầẩẫậắằẳẵặẹẻẽếềểễệỉịọỏốồổỗộớờởỡợụủứừửữựỳỵỷỹ")
_L = _UP + _LO

# Marcadores que deja el anonimizador: «[PACIENTE_1]», «[RUN_CL_2]», «[REDACTED]», «███».
PLACEHOLDER_RE = re.compile(r"\[[A-ZÁÉÍÓÚÑ_]+(?:_\d+)?\]|█+")
_PAGE_RE = re.compile(r"^(?:-{3}\s*)?[*=\s]*(?:P[áa]gina|Page)\s+(\d+)\b", re.IGNORECASE | re.MULTILINE)


@dataclass(frozen=True)
class Finding:
    category: str   # NAME, ID, EMAIL, PHONE, ADDRESS, BIRTHDATE, RECORD, LABELED, ERROR
    rule: str       # regla del verificador que lo encontró
    severity: str   # critical | review
    start: int      # posición en el texto revisado (para resaltar localmente; nunca se registra)
    end: int
    page: int | None = None
    where: str = "text"  # text | metadata | filename | header | footer | comment | annotation...

    def public(self) -> dict[str, object]:
        """Lo que puede salir del proceso (interfaz, informe): sin el valor."""
        d = asdict(self)
        return d


def _plain(s: str) -> str:
    return "".join(c for c in unicodedata.normalize("NFKD", s) if not unicodedata.combining(c)).lower()


# ------------------------------------------------------------------ léxico propio (no el del detector)

_COMMON = frozenset(_plain(w) for w in """
a al ante bajo con contra de del desde durante en entre hacia hasta mediante para por segun sin
sobre tras y e o u ni que como cuando donde quien el la los las lo un una unos unas su sus mi
se le les ya no si muy mas menos tambien hoy ayer luego antes despues bien mal este esta esto
ese esa eso aquel otro otra todo toda cada ambos
paciente pacientes usuario usuaria doctor doctora dr dra medico medica tratante enfermera enfermero
servicio unidad hospital clinica centro cesfam consultorio policlinico urgencia urgencias sala
cama box pabellon uci uti upc departamento seccion area salud red publica privado privada regional
nacional universidad universitario facultad
diagnostico diagnosticos antecedentes evolucion indicaciones tratamiento examen examenes laboratorio
epicrisis ingreso egreso alta control interconsulta informe resultado resultados procedimiento
protocolo operatorio receta certificado nota resumen plan motivo consulta historia ficha anamnesis
fecha hora edad sexo masculino femenino lunes martes miercoles jueves viernes sabado domingo enero
febrero marzo abril mayo junio julio agosto septiembre octubre noviembre diciembre
diabetes mellitus hipertension arterial insuficiencia cardiaca renal cronica aguda enfermedad
neumonia asma epoc cancer tumor anemia infarto miocardio fractura dolor fiebre tos sindrome
tipo grado estadio signo escala test score glasgow apgar murphy parkinson alzheimer crohn down
maniobra prueba valsalva babinski lasegue blumberg rovsing romberg
anonimize medical microsoft macintosh word office windows generator producer pdfium reportlab
hemograma glicemia creatinina orina radiografia ecografia tomografia resonancia biopsia
mg ml kg ui mmhg lpm rpm dosis comprimido comprimidos ampolla cada horas dias
ingresa ingreso refiere presenta acude consulta evoluciona cursa niega relata tolera mantiene requiere
recibe queda permanece describe encuentra presento refirio consulto
""".split())

_PERSON_CONTEXT_RE = re.compile(
    r"(?<![\w])(?i:su[ \t]+)?(?i:madre|padre|hij[oa]|espos[oa]|herman[oa]|abuel[oa]|t[ií][oa]|niet[oa]"
    r"|sobrin[oa]|pareja|c[oó]nyuge|tutor[a]?|apoderad[oa]|cuidador[a]?|familiar|acompa[ñn]ante"
    r"|acompa[ñn]ad[oa][ \t]+por|contacto[ \t]+de[ \t]+emergencia|representante[ \t]+legal"
    r"|identificad[oa][ \t]+como|derivad[oa][ \t]+por|deriv[oa][ \t]+a|se[ \t]+llama|llamad[oa]"
    r"|nombre[ \t]+del[ \t]+paciente)(?![\w])[ \t]*[:,]?[ \t]*")
_WORD_RE = re.compile(rf"[{_L}][{_L}'’\-]*")

# Etiquetas de identidad (propias del verificador) y su categoría.
_LABELS = [
    (r"nombre(?:s)?(?:[ \t]+(?:del[ \t]+)?paciente|[ \t]+completo)?|paciente|apellidos?|patient(?:[ \t]+name)?|name",
     "NAME"),
    (r"r\.?[ \t]?u\.?[ \t]?[tn]\.?|c[ée]dula|c\.?[ \t]?i\.?|dni|documento(?:[ \t]+de[ \t]+identidad)?|pasaporte"
     r"|passport|ssn|id(?:entificaci[oó]n)?", "ID"),
    (r"direcci[oó]n|domicilio|address|calle", "ADDRESS"),
    (r"tel[ée]fono|tel\.?|fono|celular|m[oó]vil|phone|contacto[ \t]+telef[oó]nico", "PHONE"),
    (r"correo(?:[ \t]+electr[oó]nico)?|e-?mail|mail", "EMAIL"),
    (r"fecha[ \t]+de[ \t]+nacimiento|f\.?[ \t]?nac\.?|nacimiento|date[ \t]+of[ \t]+birth|dob|nacid[oa][ \t]+el",
     "BIRTHDATE"),
    (r"ficha(?:[ \t]+cl[ií]nica)?|historia[ \t]+cl[ií]nica|n[°º]?[ \t]*(?:de[ \t]+)?(?:ficha|historia)|h\.?c\.?"
     r"|mrn|n[°º][ \t]*(?:de[ \t]+)?paciente|registro|episodio|n[°º][ \t]*(?:de[ \t]+)?atenci[oó]n|folio",
     "RECORD"),
    (r"contacto(?:[ \t]+de[ \t]+emergencia)?|madre|padre|tutor[a]?|apoderad[oa]|representante(?:[ \t]+legal)?"
     r"|acompa[ñn]ante|cuidador[a]?(?:[ \t]+principal)?|familiar(?:[ \t]+responsable)?", "NAME"),
]
_LABEL_RE = re.compile(
    # «**Domicilio:** …», «**Domicilio**: …»: la negrita de Markdown no esconde el valor
    # «paciente - valentina vasquez»: el guion con espacios también separa (fuzz con #27 integrado)
    r"(?im)(?:^|(?<=[\s|*]))(?P<label>" + "|".join(f"(?:{p})" for p, _ in _LABELS)
    + r")(?:\*\*|__)?(?:[ \t]*[:=#]|[ \t]+[-–](?=[ \t]))"
    r"(?:\*\*|__)?[ \t]*"
    r"(?P<value>[^\n|]{1,120})")
# Campo siguiente en la misma línea: una etiqueta conocida («Fecha de nacimiento:») o la palabra justo
# antes de «:» («Comuna:»). Antes se cortaba en hasta cuatro palabras y «Los Aromos 1234 Comuna:»
# quedaba en «Los» (revisión de Claude sobre f4e6f21).
_NEXT_FIELD_RE = re.compile(
    r"(?i)(?<=[ \t])(?:" + "|".join(f"(?:{p})" for p, _ in _LABELS) + r"|[\w.]{2,25})[ \t]*:")
_LABEL_CATS = [(re.compile(rf"^(?:{p})$", re.IGNORECASE), c) for p, c in _LABELS]
_EMPTY_VALUE_RE = re.compile(
    r"^(?:[-–—_.*/\s]*|no[ \t]+(?:aplica|informad[oa]|registra|refiere|tiene)|sin[ \t]+datos?|n/?a|ninguno"
    r"|desconocid[oa]|no|s/i|s\.i\.)[\s.,;]*$", re.IGNORECASE)

_EMAIL_RE = re.compile(r"(?<![\w.+-])[\w.+-]+@[\w-]+(?:\.[\w-]+)+")
_EMAIL_OCR_RE = re.compile(
    r"(?<![\w.])[a-z0-9][\w.]*[ \t]?(?:@|\(at\)|\[at\])[ \t]?[\w-]+(?:[ \t]?\.[ \t]?[a-z]{2,6})+", re.IGNORECASE)
_DIGITS_RE = re.compile(r"(?<![\w.,/(])(?:\+|\()?\d[\d \t.\-()]{5,22}[\dkK](?![\w])")
_RANGE_RE = re.compile(r"\d{1,3}(?:[.,]\d{1,3})*[ \t]*[-–][ \t]*\d{1,3}(?:[.,]\d{1,3})*")
_DATE_RE = re.compile(r"(?<!\d)(?:\d{1,2}[/.\-]\d{1,2}[/.\-](?:19|20)\d{2}|(?:19|20)\d{2}-\d{2}-\d{2})(?!\d)")
_UNIT_RE = re.compile(r"^[ \t]*(?:%|x[ \t]*10|/|mg|g\b|kg|ml|l\b|ug|mcg|ui|u/|mm|cm|meq|mmol|lpm|rpm|copias|años)",
                      re.IGNORECASE)
_CAP_SEQ_RE = re.compile(rf"(?<![\w\[])[{_UP}][{_LO}'’\-]+(?:[ \t]+(?:de|del|la|los|las|y|van|von)?[ \t]*"
                         rf"[{_UP}][{_LO}'’\-]+){{1,3}}")
_PRO_BEFORE_RE = re.compile(r"(?i)(?:dr|dra|doctor|doctora|enfermer[oa]|matr[oó]n[a]?|kinesi[oó]log[oa]|tm|"
                            r"m[ée]dico(?:[ \t]+tratante)?|residente|interno|tecn[oó]log[oa])\.?[ \t:]*$")


_PRO_NAME_RE = re.compile(rf"(?i:dr|dra|doctor|doctora|enfermer[oa]|matr[oó]n[a]?|kinesi[oó]log[oa]|m[ée]dico"
                          rf"(?:[ \t]+tratante)?|residente|tecn[oó]log[oa])\.?[ \t:]+(?:[{_UP}]\.[ \t]*)?"
                          rf"[{_UP}][{_LO}'’\-]+(?:[ \t]+(?:de[ \t]+|del[ \t]+)?[{_UP}][{_LO}'’\-]+){{0,3}}")


def _ndigits(s: str) -> int:
    """Dígitos ASCII (igual en Rust; `str.isdigit` acepta además «²» y otros)."""
    return sum("0" <= ch <= "9" for ch in s)


def _rut_ok(digits: str) -> bool:
    body, dv = digits[:-1], digits[-1].upper()
    if not body or _ndigits(body) != len(body) or not 6 <= len(body) <= 8 or body[0] == "0":
        return False
    total, factor = 0, 2
    for d in reversed(body):
        total += int(d) * factor
        factor = 2 if factor == 7 else factor + 1
    r = 11 - total % 11
    return dv == {11: "0", 10: "K"}.get(r, str(r))


def _page_of(text: str, pos: int) -> int | None:
    page = None
    for m in _PAGE_RE.finditer(text, 0, pos + 1):
        page = int(m.group(1))
    return page


class _Collector:
    def __init__(self, text: str) -> None:
        self.text = text
        self.findings: list[Finding] = []
        self.taken: list[tuple[int, int]] = []

    def add(self, category: str, rule: str, severity: str, start: int, end: int) -> None:
        if any(a <= start < b or a < end <= b for a, b in self.taken):
            return
        self.taken.append((start, end))
        self.findings.append(Finding(category, rule, severity, start, end, _page_of(self.text, start)))


def _labeled(c: _Collector, text: str) -> None:
    for m in _LABEL_RE.finditer(text):
        if text[m.end("label"):m.start("value")].strip(" \t*_") in ("-", "–") \
                and text[text.rfind("\n", 0, m.start()) + 1:m.start()].strip(" \t*#>-•"):
            continue  # con guion, sólo una etiqueta al comienzo de la línea («epicrisis paciente - …» no)
        label = " ".join(m.group("label").split())
        value = m.group("value")
        # se recorta en el siguiente campo ("Nombre: X   RUT: Y", "Paciente: X · RUT: Y")
        value = re.split(r"[ \t]{3,}|\t|[ \t]+[·•;*:|][ \t]+|[ \t]+-[ \t]+(?=[\w ]{1,30}:)|\*\*", value)[0]
        if PLACEHOLDER_RE.match(value.lstrip()):
            if any(rx.match(label) for rx, cat in _LABEL_CATS if cat == "NAME"):
                _name_below(c, text, m.start("value"), label)  # «Nombre: [X]» + «Rojas, Diego»
            if any(rx.match(label) for rx, cat in _LABEL_CATS if cat == "ADDRESS"):
                # «[DIRECCION_1]    Interior=403»: el resto de la misma línea (revisión de Codex 8bb6657)
                _address_same_line(c, text, m.start("value"), label)
                if not _ndigits(PLACEHOLDER_RE.sub("", value)):
                    _address_continuation(c, text, m.end("value"), label)  # «[DIRECCION_1]» + resto abajo
            continue  # el valor ya está oculto; lo que sigue es otro campo o ruido del OCR
        nxt = _NEXT_FIELD_RE.search(value)
        if nxt:
            value = value[:nxt.start()]
        stripped = PLACEHOLDER_RE.sub("", value)
        if _EMPTY_VALUE_RE.match(stripped) or not re.search(r"[\w]", stripped):
            continue
        category = next((cat for rx, cat in _LABEL_CATS if rx.match(label)), "LABELED")
        words = [w for w in _WORD_RE.findall(stripped)]
        digits = _ndigits(stripped)
        if category == "NAME":
            meaningful = [w for w in words if _plain(w) not in _COMMON and len(w) > 1]
            if not meaningful or _plain(words[0]) in _COMMON:
                continue  # «Paciente: ingresa por …»: una frase, no un nombre
        elif category in ("ID", "PHONE", "RECORD"):
            if digits < 4:
                continue
        elif category == "BIRTHDATE":
            if not (_DATE_RE.search(stripped) or digits >= 4):
                continue
        elif category == "EMAIL":
            if "@" not in stripped and "." not in stripped:
                continue
        elif category == "ADDRESS":
            if not digits:  # sin número: el resto puede seguir abajo («Av. Pedro» + «de Valdivia 2552»)
                _address_continuation(c, text, m.end("value"), label)
            if words and all(_plain(w) in _STREET_PREFIXES for w in words) and not digits:
                continue
            if not (digits or len(words) >= 2):
                continue
        start = m.start("value") + (len(value) - len(value.lstrip()))
        c.add(category, f"label:{_plain(label)}", CRITICAL, start, start + len(stripped.rstrip()))


# «Domicilio: Av.» y la dirección en la línea siguiente, aunque la salida haya puesto un encabezado,
# una viñeta o una línea en blanco entre ambas («## PEDRO DE VALDIVIA 2552»).
_STREET_PREFIXES = frozenset(
    "av avda avenida calle pasaje psje pje camino pob poblacion villa jiron jr calzada diagonal carrera cra "
    "street st road rd avenue ave".split())
_CONTINUATION_RE = re.compile(
    r"(?:[ \t]*\n){1,3}[ \t]*(?:#{1,6}[ \t]+|[-*•][ \t]+|>[ \t]*)?(?:\*\*|__)?(?P<value>[^\n]+)")


_CONT_LABEL_RE = re.compile(r"^[^\W\d_][\w .()/]{0,30}:")
# Un número con unidad («92 mg/dL», «20 mg», «3 días») o una fracción («120/80»): un valor clínico.
_CONT_UNIT_RE = re.compile(
    r"\d[ \t]*(?:mg|mcg|ug|g|kg|ml|dl|l|mmhg|mm|cm|ui|u|meq|mmol|lpm|rpm|%|x|hrs?|horas?|d[ií]as?|semanas?"
    r"|meses|años?)(?![^\W\d_])", re.IGNORECASE)
_CONT_FRACTION_RE = re.compile(r"\d[ \t]*/[ \t]*\d")
# Señales fuertes de dirección aunque la calle tenga nombre clínico o común (revisión de Codex
# 1cbe184): «Colón 1234-B», «Brasil 1234/5», «21 de Mayo 987», «Depto 503, Providencia».
_MONTHS = "enero|febrero|marzo|abril|mayo|junio|julio|agosto|septiembre|setiembre|octubre|noviembre|diciembre"
_CALENDAR_STREET_RE = re.compile(rf"^\d{{1,2}}[ \t]+de[ \t]+(?:{_MONTHS})[ \t]+(?P<n>\d{{1,5}})(?!\d)", re.IGNORECASE)
_HOUSE_SUFFIX_RE = re.compile(r"(?<!\d)\d{1,5}[ \t]?-[ \t]?[A-Za-z](?![^\W\d_])|(?<!\d)\d{1,5}[A-Z](?![^\W\d_])")
_BIG_FRACTION_RE = re.compile(r"(?<!\d)\d{4,5}[ \t]*/[ \t]*\d{1,4}(?!\d)")
_UNIT_LINE_RE = re.compile(
    r"^(?:depto|dpto|departamento|block|blk|torre|casa|piso|of|oficina|local|parcela|lote|sitio|condominio)"
    r"\.?[ \t]*(?:n[°º]\.?[ \t]*)?\d", re.IGNORECASE)
# Tras una calle sin número, una línea que empieza con numeración es parte del domicilio salvo que sea
# una medida («38,5 °C», «120/80», «8 horas») o una dosis en minúscula («2 comprimidos»). Criterio propio
# del verificador, más amplio que el de la primera capa (revisión de Codex d36c9be).
_HOUSE_START_RE = re.compile(
    r"^(?:(?:n[°º]|nro|n[úu]m|#)\.?[ \t]*)?\d{1,5}(?!\d)(?![.,]\d)(?P<after>.*)$", re.IGNORECASE)
_DOSE_WORD_RE = re.compile(r"^[ \t]*[a-záéíóúñü]")
_CONT_PARTICLES = frozenset({"de", "del", "la", "las", "los", "el", "y"})


def _address_signal(v: str) -> bool:
    cal = _CALENDAR_STREET_RE.match(v)
    if cal and not 1900 <= int(cal.group("n")) <= 2100:
        return True
    return bool(_HOUSE_SUFFIX_RE.search(v) or _BIG_FRACTION_RE.search(v) or _UNIT_LINE_RE.match(v))


def _address_continuation(c: _Collector, text: str, pos: int, label: str) -> None:
    """Resto de una dirección en la línea siguiente (revisión de Codex 9291a09 y 1cbe184): con número,
    crítico; sólo palabras, a revisar. Nunca otro campo («Diagnóstico: …») ni un valor con unidad
    («92 mg/dL»). Una calle con nombre clínico o común y número sin más señales («Colón 1234») queda
    a revisar: puede ser un valor sin unidad."""
    m = _CONTINUATION_RE.match(text, pos)
    if not m:
        return
    value = m.group("value").rstrip(" *_")
    if _LABEL_RE.match(value) or _CONT_LABEL_RE.match(value):
        return
    if PLACEHOLDER_RE.match(value):
        # «[DIRECCION_1]» + «Depto 503» o «2345, Providencia» abajo
        _address_unit_line(c, text, m.end("value"), label, house=not _ndigits(PLACEHOLDER_RE.sub("", value)))
        return
    if _CONT_UNIT_RE.search(value):
        return
    strong = _address_signal(value)
    if not strong and _CONT_FRACTION_RE.search(value):
        return
    stripped = PLACEHOLDER_RE.sub("", value)
    words = _WORD_RE.findall(stripped)
    head = next((_plain(w) for w in words if _plain(w) not in _CONT_PARTICLES), "")
    digits = _ndigits(stripped)
    if strong:
        severity = CRITICAL
    elif not head:
        return
    elif head in _COMMON or head in _CLINICAL:
        if not digits:
            return
        severity = REVIEW
    elif digits:
        severity = CRITICAL
    elif len(words) >= 2:
        severity = REVIEW
    else:
        return
    c.add("ADDRESS", f"label:{_plain(label)}", severity, m.start("value"), m.start("value") + len(value))
    _address_unit_line(c, text, m.end("value"), label, house=not digits)


# Partes de la vivienda en la misma línea, después del domicilio ya oculto y de un separador (hueco,
# tabulación, «|», «;», «,», « - »). Criterio propio del verificador: unidad con número o letra y código
# postal, críticos; palabras con mayúscula (la comuna), a revisar. Se detiene en el primer tramo que no
# lo sea («PA 120/80», «Hb=13.2», otro campo).
_SAME_LINE_SEP_RE = re.compile(r"[ \t]*(?:[|;,·][ \t]*|[-–][ \t]+)?")
_SAME_LINE_UNIT_RE = re.compile(
    r"(?:depto|dpto|departamento|dep|block|blk|bl|torre|casa|piso|of|oficina|local|interior|int|unidad|parcela"
    r"|lote|sitio|condominio|manzana|mz)\.?(?![^\W\d_])[ \t]*[=:#°º]?[ \t]*(?:n[°º]\.?[ \t]*)?"
    r"(?:[a-z]?\d{1,6}[a-z]?|[a-z](?![\w]))"
    r"|(?:c\.?[ \t]?p\.?|c[oó]d(?:igo)?\.?[ \t]+postal|zip)(?![^\W\d_])[ \t]*[=:#]?[ \t]*\d{3,8}(?!\d)",
    re.IGNORECASE)
_SAME_LINE_WORDS_RE = re.compile(rf"[{_UP}][{_L}]+(?:[ \t]+(?:de|del|la|las|los|el|y|[{_UP}][{_L}]+)){{0,3}}")


# Una línea que es entera un nombre («Rojas, Diego», «Pérez Soto»): propia del verificador.
_NAME_LINE_RE = re.compile(rf"(?m)^[ \t]*(?P<n>[{_UP}][{_LO}'’\-]+(?:,?[ \t]+(?:(?:de|del|la|los|las|y)[ \t]+){{0,2}}"
                           rf"[{_UP}][{_LO}'’\-]+){{1,3}})[ \t.]*$")


def _name_below(c: _Collector, text: str, pos: int, label: str) -> None:
    """«Nombre: [PACIENTE_1]» y el resto del nombre en la línea de abajo (revisión de Codex aa02ac8)."""
    end = text.find("\n", pos)
    if end < 0:
        return
    line_end = text.find("\n", end + 1)
    line_end = len(text) if line_end < 0 else line_end
    m = _NAME_LINE_RE.match(text, end + 1, line_end)
    if not m or m.group("n").count(",") > 1:
        return
    words = [_plain(w) for w in _WORD_RE.findall(m.group("n"))]
    if any(w in _COMMON or w in _CLINICAL for w in words if w not in _CONT_PARTICLES):
        return
    c.add("NAME", f"label:{_plain(label)}", REVIEW, m.start("n"), m.end("n"))


# Tras un marcador de dirección, el resto de la calle con su número: «[DIRECCION_1] de Julio 4532»
# (revisión de Codex aa02ac8). Nunca una dosis («[DIRECCION_1] 5U de insulina»).
_ADDRESS_TAIL_RE = re.compile(
    rf"\[(?:DIRECCI[OÓ]N|ADDRESS)(?:_\d+)?\][ \t]+(?P<tail>(?:de|del)[ \t]+(?:(?i:{_MONTHS})|[{_UP}][{_L}]+)"
    rf"(?:[ \t]+[{_UP}][{_L}]+){{0,2}}[ \t]+\d{{1,5}}(?![\d.,]|[ \t]*(?i:mg|ml|g|u|ui|kg|l|%|mmhg|lpm)(?![{_L}])))")


def _address_tail(c: _Collector, text: str) -> None:
    for m in _ADDRESS_TAIL_RE.finditer(text):
        c.add("ADDRESS", "address_tail", CRITICAL, m.start("tail"), m.end("tail"))


def _address_same_line(c: _Collector, text: str, pos: int, label: str) -> None:
    end = text.find("\n", pos)
    end = len(text) if end < 0 else end
    p = PLACEHOLDER_RE.match(text, pos + len(text[pos:end]) - len(text[pos:end].lstrip()))
    if not p:
        return
    pos = p.end()
    while pos < end:
        sep = _SAME_LINE_SEP_RE.match(text, pos, end)
        start = sep.end() if sep else pos
        if start == pos and pos < end and not text[pos].isspace() or start >= end:
            return
        unit = _SAME_LINE_UNIT_RE.match(text, start, end)
        if unit:
            c.add("ADDRESS", f"label:{_plain(label)}", CRITICAL, start, unit.end())
            pos = unit.end()
            continue
        words = _SAME_LINE_WORDS_RE.match(text, start, end)
        after = text[words.end():end] if words else ""
        plain = [_plain(w) for w in _WORD_RE.findall(words.group(0))] if words else []
        # la comuna termina el tramo: fin de línea u otro separador; nunca «PA 120/80» ni «Comuna:»
        if not words or not re.match(r"[ \t]*$|[ \t]*[|;,·]|[ \t]+[-–][ \t]|[ \t]{2}|\t", after) \
                or any(w in _COMMON or w in _CLINICAL for w in plain if w not in _CONT_PARTICLES) \
                or len(plain) == 1 and len(words.group(0)) <= 4 and words.group(0).isupper():  # sigla: «HTA»
            return
        c.add("ADDRESS", f"label:{_plain(label)}", REVIEW, start, words.end())
        pos = words.end()


def _house_start(value: str) -> bool:
    m = _HOUSE_START_RE.match(value.strip())
    if not m:
        return False
    after = m.group("after")
    return not (_CONT_UNIT_RE.search(value) or _CONT_FRACTION_RE.search(value) or _DOSE_WORD_RE.match(after))


def _address_unit_line(c: _Collector, text: str, pos: int, label: str, house: bool = False) -> None:
    """«Depto 503, Providencia» en la línea que sigue a una dirección; tras una calle sin número,
    también la numeración sola («2345, Providencia») (revisión de Codex f0619f3)."""
    m = _CONTINUATION_RE.match(text, pos)
    if m and (_UNIT_LINE_RE.match(m.group("value")) or house and _house_start(m.group("value"))):
        value = m.group("value").rstrip(" *_")
        c.add("ADDRESS", f"label:{_plain(label)}", CRITICAL, m.start("value"), m.start("value") + len(value))


def _context_names(c: _Collector, text: str) -> None:
    for m in _PERSON_CONTEXT_RE.finditer(text):
        rest = text[m.end():m.end() + 80].split("\n", 1)[0]
        words = []
        pos = m.end()
        for w in re.finditer(r"\S+", rest):
            core = w.group(0).strip(".,;:()«»\"'")
            if PLACEHOLDER_RE.fullmatch(core) or not _WORD_RE.fullmatch(core) or _plain(core) in _COMMON:
                break
            words.append((pos + w.start(), pos + w.start() + len(core)))
            if w.group(0) != core or len(words) == 4:
                break
        if len(words) >= 2:
            c.add("NAME", "context", CRITICAL, words[0][0], words[-1][1])


# Entrega de turno, por registro: en cada «Cama N» (también «- Cama 1:», «**Cama 1:**», «| Cama 1 |»,
# con salto de línea tras los dos puntos) el primer campo es el paciente, con o sin mayúsculas y con o
# sin RUT después. El campo termina en un signo («,», «;», «·», «|», «.»…), un fin de línea o un campo
# clínico («Dg:»). «Cama», «RUT», «Dg»… nunca son parte del nombre: así no se unen camas ni campos.
# Una fila sin nombre («Cama 3: Neumonía…», «Cama 4: libre») no alerta: su primer campo empieza con
# un término clínico o común.
_BED_KEY = r"(?:cama|box|pieza|camilla|bed)"
_BED_STOP = (r"(?:rut|run|ci|dni|ficha|cama|box|pieza|camilla|bed|dg|dx|diag|diagn[oó]sticos?|motivo|plan|"
             r"edad|sexo|alergias?|obs|observaciones|indicaciones|evoluci[oó]n|estado|tto|tratamiento|"
             r"ingreso|antecedentes)")
_BED_L = f"{_UP}{_LO}"
_BED_WORD = rf"(?!{_BED_STOP}(?![{_BED_L}]))[{_BED_L}][{_BED_L}'’\-]*"
_BED_RE = re.compile(
    rf"(?im)^[ \t]*(?:\|[ \t]*)?(?:(?:[-*•·>+]|\d{{1,3}}[.)])[ \t]+)*(?:\*\*|__)?{_BED_KEY}[ \t]*"
    rf"(?:n[°º.]?[ \t]*)?\d{{1,3}}[a-z]?(?![{_BED_L}\d])(?:\*\*|__)?[ \t]*(?:[:=\-–.|·][ \t]*)?(?:\*\*|__)?"
    rf"(?:[ \t]*\n){{0,2}}[ \t]*(?:[-*•][ \t]+)?(?:\*\*|__)?"
    rf"(?P<name>{_BED_WORD}(?:(?:[ \t]+|[ \t]*\n[ \t]*){_BED_WORD}){{1,5}})"
    rf"(?=[ \t]*(?:[,;·|/\-–:.()\[]|\n|$|{_BED_STOP}(?![{_BED_L}])))")
_BED_STATES = frozenset("libre libres disponible ocupada estable estables pendiente pendientes cambios "
                        "novedad novedades aislamiento bloqueada vacia reservada limpieza entrega turno "
                        "resumen sala servicio unidad".split())


def _clinical_words() -> frozenset[str]:
    """Léxico clínico de las reglas (data/clinical_terms.txt) sin los epónimos, que son apellidos."""
    path = Path(__file__).resolve().parent / "data" / "clinical_terms.txt"
    words: set[str] = set()
    skip = False
    for line in path.read_text(encoding="utf-8").splitlines():
        if line.startswith("# ---"):
            skip = "ep" in line and "nimos" in line
        if not skip:
            words.update(_plain(w) for w in line.split("#", 1)[0].split())
    return frozenset(words)


_CLINICAL = _clinical_words()
_BED_REJECT = _COMMON | _BED_STATES | _CLINICAL


def _bed_lines(c: _Collector, text: str) -> None:
    for m in _BED_RE.finditer(text):
        words = [_plain(w) for w in m.group("name").split()]
        if words[0] in _BED_REJECT or all(w in _BED_REJECT for w in words):
            continue  # fila sin nombre: diagnóstico o estado de la cama
        c.add("NAME", "bed_line", CRITICAL, m.start("name"), m.end("name"))


# Registros de pacientes, por estructura (revisión de Codex b725596): no depende de un separador
# concreto. Cada fila se corta en campos por cualquier signo (ASCII o Unicode), tabulador, dos o más
# espacios o una palabra de campo («RUT», «Dg»…). El primer campo de palabras es el nombre si la fila:
#   a) empieza con una clave de registro y un número («Cama 1», «Hab. 204», «Cubículo 3»,
#      «Paciente 2:», también con OCR: «Carna l»), aunque esté a mitad de línea tras «.», «;» o «|»;
#   b) tiene un identificador (RUT/RUN, un número con dígito verificador o su marcador);
#   c) sin ninguna de las dos, forma una lista: dos o más filas seguidas «nombre — diagnóstico»
#      (alerta a revisar, no crítica).
# El campo se descarta si empieza con una palabra común, un estado de la cama o un término clínico.
_REC_STRONG = frozenset({"cama", "box", "pieza", "camilla", "bed", "hab", "habitacion", "cubiculo", "cub", "cupo"})
_REC_WEAK = frozenset({"paciente", "pac", "pcte", "pte", "usuario", "usuaria", "sala"})
_REC_LABELS = frozenset({"nombre", "paciente", "pcte", "pte", "usuario", "usuaria", "nombres"})
_REC_HEAD_RE = re.compile(rf"(?<!\w)(?P<key>[{_BED_L}]{{2,11}})\.?[ \t\u00a0]*(?:n[°º.]?[ \t\u00a0]*)?"
                          rf"(?P<num>[\dlIoO]{{1,4}})[a-z]?(?!\w)(?P<sep>[^\w\n]*)", re.I)
_REC_FIELD_SEP_RE = re.compile(rf"[^\w\s'’\-]+|(?<!\w)-(?!\w)|\t|\s{{2,}}|(?<!\w){_BED_STOP}(?!\w)", re.I)
_REC_WORD_RE = re.compile(rf"[{_BED_L}][{_BED_L}'’\-]*")
_REC_ID_RE = re.compile(r"(?<!\w)(?:rut|run|ci|dni)(?!\w)|\d{1,2}\.?\d{3}\.?\d{3}\s*-\s*[\dkK](?!\w)"
                        r"|\[(?:RUN|RUT|DNI|CI|ID|PASAPORTE|FICHA|NHC)\w*\]", re.I)
_REC_PREFIX_RE = re.compile(r"[^\w\n]*(?:\d{1,3}[.)][^\w\n]*)?")
# Campos de edad y sexo antes del nombre («54 años», «F 54 años», «Mujer, 54a»): se saltan.
_REC_DEMOGRAPHIC = frozenset("anos ano a m meses mes dias dia d f fem femenino femenina masc masculino masculina "
                             "mujer hombre varon sexo edad aprox".split())


def _rec_key_ok(key: str, num: str, sep: str) -> bool:
    k = _plain(key)
    strong = k in _REC_STRONG or (len(k) >= 4 and _edit1(k, "cama"))
    if not (strong or k in _REC_WEAK):
        return False
    if not any(ch.isdigit() for ch in num) and not (strong and any(ch in sep for ch in ":-–—|·;=")):
        return False  # «l» u «O» por 1 y 0 sólo tras una clave clara y con signo de campo («Carna l:»)
    return strong or any(ch in sep for ch in ":-–—|·;=")


_REC_BEFORE_KEY = frozenset("|—–-·•;,")


def _rec_demographic(w: str) -> bool:
    return (w.isdigit() or _plain(w) in _REC_DEMOGRAPHIC
            or (w[:-1].isdigit() and _plain(w[-1]) in _REC_DEMOGRAPHIC))


_REC_TITLES = frozenset("dr dra doctor doctora enf eu tens kine klgo nut mat matrona prof sr sra srta don dona".split())


def _rec_candidate(text: str, start: int, end: int, *, skip_clinical: bool = False) -> tuple[int, int, int] | None:
    """(inicio, fin, índice del campo) del primer campo de palabras entre start y end, o None.

    `skip_clinical`: en un registro de cama, salta los campos que no son un nombre (todo el registro)."""
    pos, index, skipped = start, 0, 0
    bounds = [(m.start(), m.end()) for m in _REC_FIELD_SEP_RE.finditer(text, start, end)] + [(end, end)]
    for a, b in bounds:
        raw = text[pos:a]
        lead = len(raw) - len(raw.lstrip())
        field = raw.strip()
        fs = pos + lead
        pos = b
        if not field or not any(ch.isalpha() for ch in field):
            continue
        words = field.split()
        if _plain(words[-1]) in _REC_LABELS and len(words) <= 3:
            index += 1  # «Nombre», «epicrisis pcte», «datos del paciente»: es la etiqueta del campo siguiente
            continue
        lead_words = 0
        while lead_words < len(words) and _rec_demographic(words[lead_words]):
            lead_words += 1
        if lead_words == len(words):
            index += 1  # edad o sexo: el nombre puede venir en el campo siguiente
            continue
        if lead_words:  # «54 años nombre», «M 54a nombre»: el nombre empieza tras la edad
            cut = [m.start() for m in re.finditer(r"\S+", field)][lead_words]
            fs, field, words = fs + cut, field[cut:], words[lead_words:]
        if len(words) == 1 and _plain(words[0]) in _REC_TITLES:
            return None  # «Dr. …», «Sra. …»: lo revisan las reglas de profesionales y tratamientos
        plain = [_plain(w) for w in words]
        rejected = (
            (skip_clinical and plain[0] in _CLINICAL)  # «Cama 1 | Colecistitis aguda | nombre»
            or not 2 <= len(words) <= 6 or not all(_REC_WORD_RE.fullmatch(w) for w in words)
            or plain[0] in _BED_REJECT or all(w in _BED_REJECT for w in plain)
            or (skipped and any(w in _BED_REJECT for w in plain))  # tras saltar, más estricto
            or any(w in _REC_STRONG or w in _REC_WEAK for w in plain))
        if rejected:
            if skip_clinical:
                # en un registro de cama se revisan todos sus campos (diagnósticos escritos o codificados,
                # «J18.9 | I10 | E11.9», marcadores, números…): el segmento termina en la cama siguiente
                skipped += 1
                index += 1
                continue
            return None
        return fs, fs + len(field), index
    return None


def _rec_heads(text: str, line_start: int, line_end: int) -> list[re.Match[str]]:
    heads = []
    for m in _REC_HEAD_RE.finditer(text, line_start, line_end):
        if not _rec_key_ok(m.group("key"), m.group("num"), m.group("sep")):
            continue
        before = text[line_start:m.start()]
        if _REC_PREFIX_RE.fullmatch(before) or before.rstrip()[-1:] in (".", ";", "|", "·", "•"):
            heads.append(m)
    return heads


def _records(c: _Collector, text: str) -> None:
    lines = []
    pos = 0
    for line in text.split("\n"):
        lines.append((pos, pos + len(line)))
        pos += len(line) + 1
    listing: list[tuple[int, int] | None] = []
    for i, (ls, le) in enumerate(lines):
        heads = _rec_heads(text, ls, le)
        found = False
        if heads:
            # «nombre | Cama 1 | Dg»: el nombre antes de la clave, separado por un signo (no por «.»)
            before = text[ls:heads[0].start()]
            if not _REC_PREFIX_RE.fullmatch(before) and before.rstrip()[-1:] in _REC_BEFORE_KEY:
                cand = _rec_candidate(text, ls, heads[0].start(), skip_clinical=True)
                if cand:
                    c.add("NAME", "record_name", CRITICAL, cand[0], cand[1])
        for h, head in enumerate(heads):
            seg_end = heads[h + 1].start() if h + 1 < len(heads) else le
            seg_start = head.end()
            alone = _REC_PREFIX_RE.fullmatch(text[ls:head.start()]) and "." not in head.group("sep")
            if alone and not text[seg_start:seg_end].strip(" \t\u00a0*_:-–—|·•"):
                # «Cama 1:» sola en su línea: el registro sigue en la siguiente línea con texto
                for ns, ne in lines[i + 1:i + 4]:
                    if text[ns:ne].strip(" \t\u00a0*_-•"):
                        if not _rec_heads(text, ns, ne):
                            seg_start, seg_end = ns, ne
                        break
            cand = _rec_candidate(text, seg_start, seg_end, skip_clinical=True)
            if cand:
                c.add("NAME", "record_name", CRITICAL, cand[0], cand[1])
            found = True
        if found:
            listing.append(None)
            continue
        cand = _rec_candidate(text, ls, le)
        if cand and _REC_ID_RE.search(text, ls, le):
            c.add("NAME", "record_name", CRITICAL, cand[0], cand[1])
            listing.append(None)
            continue
        listed = None
        if cand and cand[2] == 0:
            rest = _REC_FIELD_SEP_RE.split(text[cand[1]:le])
            if any(f.split() and _plain(f.split()[0]) in _CLINICAL for f in rest):
                listed = (cand[0], cand[1])
        listing.append(listed)
    for i, item in enumerate(listing):
        near = [listing[j] for j in (i - 1, i + 1) if 0 <= j < len(listing)]
        if item and any(near):
            c.add("NAME", "record_list", REVIEW, item[0], item[1])
    _inline_list(c, text, lines)


_INLINE_SEP_RE = re.compile(r"\s(?:—|–|-|·|•|\||;)\s")


def _inline_list(c: _Collector, text: str, lines: list[tuple[int, int]]) -> None:
    """La misma lista unida en un párrafo: «… nombre — Dg … nombre — Dg …». Con tres o más
    separadores iguales seguidos de un término clínico, las 2 a 4 palabras previas a cada uno que no
    son comunes ni clínicas son un nombre a revisar."""
    for ls, le in lines:
        seps = list(_INLINE_SEP_RE.finditer(text, ls, le))
        for sep in sorted({m.group().strip() for m in seps}):
            hits = []
            for m in (x for x in seps if x.group().strip() == sep):
                after = _REC_WORD_RE.match(text, m.end())
                if not after or _plain(after.group()) not in _CLINICAL:
                    continue
                words = list(_REC_WORD_RE.finditer(text, ls, m.start()))
                run: list[re.Match[str]] = []
                for w in reversed(words[-4:]):
                    gap_end = run[-1].start() if run else m.start()
                    if _plain(w.group()) in _BED_REJECT or text[w.end():gap_end].strip():
                        break
                    run.append(w)
                if len(run) >= 2:
                    hits.append((run[-1].start(), run[0].end()))
            if len(hits) >= 3:
                for a, b in hits:
                    c.add("NAME", "record_list", REVIEW, a, b)


_HONORIFIC_RE = re.compile(rf"(?<![\w])(?:Sr|Sra|Srta|Don|Doña|Mr|Mrs|Ms)\.?[ \t]+(?P<name>[{_UP}][{_LO}'’\-]+"
                           rf"(?:[ \t]+[{_UP}][{_LO}'’\-]+){{0,3}})")


# Palabras de contexto que el OCR suele deformar en una letra («detivo a», «acompanada»).
_CONTEXT_OCR = ("derivo", "deriva", "derivado", "derivada", "acompañado", "acompañada", "acompañante",
                "identificado", "identificada", "llamado", "llamada", "apoderado", "apoderada", "cuidador",
                "cuidadora", "representante", "familiar", "contacto")
_CONTEXT_OCR_PLAIN = tuple(_plain(w) for w in _CONTEXT_OCR)
_AFTER_CONTEXT_RE = re.compile(rf"^[ \t]*(?:a|al|por|de|del|con|como|:)?[ \t]*:?[ \t]*(?P<name>[{_UP}][{_LO}'’\-]+"
                               rf"(?:[ \t]+(?:de|del|la|y)?[ \t]*[{_UP}][{_LO}'’\-]+){{1,3}})")


def _edit1(a: str, b: str) -> bool:
    """Distancia de edición exactamente 1 (sustitución, inserción u omisión)."""
    if a == b or abs(len(a) - len(b)) > 1:
        return False
    if len(a) == len(b):
        return sum(x != y for x, y in zip(a, b, strict=True)) == 1
    if len(a) > len(b):
        a, b = b, a
    return any(a == b[:i] + b[i + 1:] for i in range(len(b)))


def _context_ocr(c: _Collector, text: str) -> None:
    for m in _WORD_RE.finditer(text):
        word = _plain(m.group(0))
        if len(word) < 6 or not any(_edit1(word, w) for w in _CONTEXT_OCR_PLAIN):
            continue
        # sobre el resto del texto: «^» con `match(text, pos)` no ancla en `pos`
        after = _AFTER_CONTEXT_RE.match(text[m.end():])
        if after and sum(_plain(w) not in _COMMON for w in after.group("name").split()) >= 2:
            c.add("NAME", "context_ocr", CRITICAL, m.end() + after.start("name"), m.end() + after.end("name"))


# Palabras con mayúscula entre un marcador de persona y un identificador («[PACIENTE_1] Núñez· RUT …»):
# el resto de un nombre que la detección cortó (el OCR pegó un signo al apellido).
_MARKER_RESIDUE_RE = re.compile(
    rf"\[(?:PACIENTE|PERSONA|PROFESIONAL|PATIENT|PERSON|PROVIDER)_\d+\][ \t]*"
    rf"(?P<name>[{_UP}][{_LO}'’\-]+(?:[ \t]+[{_UP}][{_LO}'’\-]+){{0,2}})[ \t]*[·•|,;:.\-–—]*[ \t]*"
    rf"(?=(?:R\.?U\.?[TN]|C\.?I|C[ée]dula|DNI|Ficha|\[(?:RUN|RUT|ID|DNI|CI|FICHA|NHC))(?![{_LO}]))")


def _marker_residue(c: _Collector, text: str) -> None:
    for m in _MARKER_RESIDUE_RE.finditer(text):
        if any(_plain(w) not in _COMMON and _plain(w) not in _CLINICAL for w in m.group("name").split()):
            c.add("NAME", "marker_residue", CRITICAL, m.start("name"), m.end("name"))


# «derivo a [PERSONA_1], Yerko, contactar …»: tras un marcador de persona, coma y una o dos palabras con
# mayúscula que cierran la frase: el nombre de pila de «Apellido Apellido, Nombre» que quedó fuera.
_MARKER_GIVEN_RE = re.compile(
    rf"(?m)\[(?:PACIENTE|PERSONA|PATIENT|PERSON)_\d+\][ \t]*,[ \t]*"
    rf"(?P<name>[{_UP}][{_LO}'’\-]+(?:[ \t]+[{_UP}][{_LO}'’\-]+)?)[ \t]*(?=[,.;:)]|$)")


def _marker_given(c: _Collector, text: str) -> None:
    for m in _MARKER_GIVEN_RE.finditer(text):
        if all(_plain(w) not in _COMMON and _plain(w) not in _CLINICAL for w in m.group("name").split()):
            c.add("NAME", "marker_given", REVIEW, m.start("name"), m.end("name"))


# Lo que la detección dejó pegado a un marcador (sin espacio): el resto de un dato que se cortó
# («[ID_1]45.678-5», «12.3[RUN_CL_1]», «[PACIENTE_1]ez», «juan[EMAIL_1]»).
_GLUED_RE = re.compile(
    r"(?P<before>[\w.\-]*)(?P<marker>\[(?P<kind>[A-ZÁÉÍÓÚÑ_]+?)(?:_\d+)?\])(?P<after>[\w.\-]*)")


_PERSON_MARKERS = frozenset({"PACIENTE", "PERSONA", "PROFESIONAL", "NOMBRE", "PATIENT", "PERSON", "PROVIDER"})


def _placeholder_residue(c: _Collector, text: str) -> None:
    for m in _GLUED_RE.finditer(text):
        for side in ("before", "after"):
            piece = m.group(side).strip(".-_")
            if not piece:
                continue
            digits = _ndigits(piece)
            letters = sum(ch.isalpha() for ch in piece)
            kind = m.group("kind")
            if digits >= 4 or (letters >= 2 and (kind in _PERSON_MARKERS and side == "after"
                                                 or kind in ("EMAIL", "CORREO"))):
                severity = CRITICAL
            elif digits >= 2:
                severity = REVIEW  # «[TELEFONO_1]-877l»: pocos dígitos, a menudo ruido del OCR
            else:
                continue
            start = m.start(side) + m.group(side).index(piece)
            c.add("LABELED", "placeholder_residue", severity, start, start + len(piece))


def _honorifics(c: _Collector, text: str) -> None:
    for m in _HONORIFIC_RE.finditer(text):
        if any(_plain(w) not in _COMMON for w in m.group("name").split()):
            c.add("NAME", "honorific", CRITICAL, m.start("name"), m.end("name"))


def _emails(c: _Collector, text: str) -> None:
    for rx, rule in ((_EMAIL_RE, "email"), (_EMAIL_OCR_RE, "email_ocr")):
        for m in rx.finditer(text):
            c.add("EMAIL", rule, CRITICAL, m.start(), m.end())


# Móvil chileno con letras del OCR («9 68B4 8449», «56 9 14l45470», «+S6-9-5B32-1366»): 9 y ocho
# caracteres, con al menos seis dígitos y una letra que el OCR confunde con un dígito. Sólo dígitos: `_numbers`.
_PHONE_OCR_RE = re.compile(
    r"(?<![\w+])(?:\+?[5S][6G][ \t.\-]*)?9[ \t.\-]*(?P<body>(?:[0-9OolIBSZ][ \t.\-]?){7}[0-9OolIBSZ])(?![\w])")


def _phones_ocr(c: _Collector, text: str) -> None:
    for m in _PHONE_OCR_RE.finditer(text):
        body = m.group("body")
        if sum(ch.isdigit() for ch in body) >= 6 and any(ch in "OolIBSZ" for ch in body):
            c.add("PHONE", "phone_ocr", CRITICAL, m.start(), m.end())


def _numbers(c: _Collector, text: str) -> None:
    for m in _DIGITS_RE.finditer(text):
        raw = m.group(0)
        clean = re.sub(r"[^0-9kK]", "", raw)
        bare = raw.strip(" \t()")
        rut_like = re.fullmatch(r"\d{1,2}\.?\d{3}\.?\d{3}[ \t]?-?[ \t]?[\dkK]", bare) is not None
        if _DATE_RE.fullmatch(bare) or (_RANGE_RE.fullmatch(bare) and not (rut_like and _rut_ok(clean))):
            continue  # fechas y rangos de referencia («4.500 - 11.000»): valores clínicos
        after = text[m.end():m.end() + 8]
        before = text[max(0, m.start() - 24):m.start()].lower()
        rut = 8 <= len(clean) <= 9 and _rut_ok(clean)
        if rut and ("-" in raw or raw.count(".") >= 2 or re.search(r"r\W?u\W?[tn]|c[ée]dula|run|aut|rol", before)):
            c.add("ID", "rut", CRITICAL, m.start(), m.end())
            continue
        digits = _ndigits(raw)
        phone_shape = raw.startswith(("+", "(")) or re.match(r"\(?\d{1,3}\)?[ \t.\-]\d", raw) is not None
        clinical = _UNIT_RE.match(after) is not None or "/" in raw
        if 8 <= digits <= 13 and not clinical and (
                phone_shape or re.search(r"tel|fono|cel|m[oó]vil|phone|whatsapp|contact", before)):
            c.add("PHONE", "phone", CRITICAL, m.start(), m.end())
        elif rut and not clinical:
            c.add("ID", "rut_bare", REVIEW, m.start(), m.end())
        elif digits >= 9 and not clinical and not re.search(r"[.,]\d{1,2}$", raw):
            c.add("ID", "long_number", REVIEW, m.start(), m.end())


# Primera palabra de un término clínico o de una institución («Síndrome de Guillain Barré»,
# «Hospital Padre Hurtado», «Bloqueo de Rama Derecha»): la secuencia no es una persona.
_TERM_HEADS = frozenset(_plain(w) for w in """
hospital clínica centro servicio cesfam cecosf sapu consultorio policlínico universidad unidad
departamento instituto fundación síndrome enfermedad signo maniobra escala test prueba bloqueo
reflejo fenómeno ley técnica método criterios clasificación índice score puntaje tumor linfoma
""".split())

_ID_AFTER_RE = re.compile(
    r"^[ \t]*[,.(\-–]?[ \t]*(?:r\.?[ \t]?u\.?[ \t]?[tn]\b|c[ée]dula|c\.i\.|dni|\d{1,2}\.?\d{3}\.?\d{3}-?[\dkK])",
    re.IGNORECASE)
# «Sr.» y el nombre en la línea siguiente también cuenta; «\\Z» y no «$», que en Python acepta un salto
# final y en Rust no (misma regla en `guard.rs`).
_PATIENT_BEFORE_RE = re.compile(
    r"(?i)(?:\b(?:la|el|al|del)[ \t]+paciente|\bsr\.?|\bsra\.?|\bdon|\bdoña)(?:[ \t]+|[ \t]*\n[ \t]*)\Z")


def _capitalized_names(c: _Collector, text: str) -> None:
    for m in _CAP_SEQ_RE.finditer(text):
        words = [w for w in m.group(0).split() if w.lower() not in ("de", "del", "la", "los", "las", "y", "van", "von")]
        if sum(_plain(w) not in _COMMON for w in words) < 2 or _plain(words[0]) in _TERM_HEADS:
            continue
        if sum(_plain(w) not in _COMMON and _plain(w) not in _CLINICAL for w in words) < 2 \
                and not _ID_AFTER_RE.match(text[m.end():m.end() + 24]):
            continue  # «Signos Vitales», «Plan Terapéutico»: títulos clínicos, no nombres
        before = text[max(0, m.start() - 24):m.start()]
        if _PRO_BEFORE_RE.search(before):
            continue  # profesional: se conserva por defecto
        # junto a un documento de identidad o tras «la paciente» / «Sr.»: casi seguro una persona
        strong = _ID_AFTER_RE.match(text[m.end():m.end() + 24]) or _PATIENT_BEFORE_RE.search(before)
        c.add("NAME", "name_near_id" if strong else "capitalized_sequence", CRITICAL if strong else REVIEW,
              m.start(), m.end())


def _source_names(c: _Collector, text: str, source: str) -> None:
    """Palabras del nombre del paciente/familiar del ORIGINAL (por etiqueta o contexto) que siguen
    en la salida, aunque sea una sola y en otro lugar del texto."""
    probe = _Collector(source)
    _labeled(probe, source)
    _context_names(probe, source)
    # Registros de entrega de turno del ORIGINAL (revisión de Codex 22b61a4): la salida puede unir
    # las filas en un párrafo y perder la estructura; sus nombres se buscan igual en la salida.
    _bed_lines(probe, source)
    _records(probe, source)
    tokens: dict[str, str] = {}
    for f in probe.findings:
        if f.category != "NAME":
            continue
        severity = REVIEW if f.rule == "record_list" else CRITICAL
        for w in _WORD_RE.findall(source[f.start:f.end]):
            # también apellidos cortos («Paz», «Gil», «Rey»): revisión de Claude sobre f4e6f21
            if len(w) >= 3 and _plain(w) not in _COMMON and _plain(w) not in _CLINICAL:
                if tokens.get(_plain(w)) != CRITICAL:
                    tokens[_plain(w)] = severity
    if not tokens:
        return
    pros = [m.span() for m in _PRO_NAME_RE.finditer(text)]
    for m in _WORD_RE.finditer(text):
        found = tokens.get(_plain(m.group(0)))
        if found:
            # dentro del nombre de un profesional (comparte apellido con el paciente): a revisión
            inside = any(a <= m.start() < b for a, b in pros)
            c.add("NAME", "source_name", REVIEW if inside else found, m.start(), m.end())


_EDGE = " \t\n.,;:()[]{}\"'«»*_-"
# Un identificador: dígitos con separadores y, al final, quizá el dígito verificador K.
_IDENTIFIER_RE = re.compile(r"[\d\s.\-/()+]*\d[\d\s.\-/()+]*k?")


def _fold(text: str) -> str:
    """Minúsculas y sin tildes, carácter por carácter: conserva las posiciones del texto."""
    out = []
    for ch in text:
        p = _plain(ch)
        out.append(p if len(p) == 1 else ch.lower())
    return "".join(out)


def _exception_spans(text: str, whitelist: list[str]) -> list[tuple[int, int]]:
    """Dónde aparece en el texto cada valor que el usuario decidió conservar, completo.

    Un identificador (sólo dígitos, separadores y quizá una K final) se compara por su secuencia exacta
    de dígitos, admitiendo otros separadores. Cualquier otro valor («REF137755130», un correo) se
    compara completo, letras incluidas, palabra por palabra. Nunca una parte de otro número o de otra
    palabra."""
    folded = _fold(text)
    spans: list[tuple[int, int]] = []
    for value in whitelist:
        v = _fold(value).strip(_EDGE)
        if _IDENTIFIER_RE.fullmatch(v):
            chars = [ch for ch in v if ch.isascii() and (ch.isdigit() or ch == "k")]
            if len(chars) < 3:
                continue
            pattern = r"(?<![\dk])" + r"[\s.\-]*".join(re.escape(c) for c in chars) + r"(?![\dk])"
        else:
            words = v.split()
            if not words:
                continue
            pattern = r"(?<!\w)" + r"\s+".join(re.escape(w) for w in words) + r"(?!\w)"
        spans.extend(m.span() for m in re.finditer(pattern, folded))
    return spans


def _allowed(text: str, start: int, end: int, spans: list[tuple[int, int]]) -> bool:
    """Se conserva sólo si el hallazgo cae entero dentro de una aparición de un valor conservado:
    una parte de un valor, o un valor que contiene a otro, no autoriza nada."""
    frag = text[start:end]
    start += len(frag) - len(frag.lstrip(_EDGE))
    end -= len(frag) - len(frag.rstrip(_EDGE))
    return end > start and any(a <= start and end <= b for a, b in spans)


# Lo que ve quien lee (propio del verificador, sin depender del detector): sin invisibles (guion
# suave, ancho cero, bidi, BOM, selectores de variante), ancho completo en ASCII y tildes
# compuestas. Igual en `rust/core/src/guard.rs` (`visible`).
_INVISIBLE = frozenset(
    "\u00ad\u034f\u061c\u115f\u1160\u17b4\u17b5\u3164\ufeff\uffa0"
    + "".join(chr(c) for lo, hi in ((0x180B, 0x180F), (0x200B, 0x200F), (0x202A, 0x202E), (0x2060, 0x2064),
                                     (0x2066, 0x206F), (0xFE00, 0xFE0F)) for c in range(lo, hi + 1)))
_FOLD = {chr(c): chr(c - 0xFEE0) for c in range(0xFF01, 0xFF5F)} | {"\u3000": " ", "\u2028": " ", "\u2029": " "}


def _visible(text: str) -> tuple[str, list[int] | None]:
    """(texto visible, posición en `text` de cada carácter) o (text, None) si ya lo es."""
    if text.isascii() or (not any(ch in _INVISIBLE or ch in _FOLD for ch in text)
                          and unicodedata.is_normalized("NFC", text)):
        return text, None
    out: list[str] = []
    index: list[int] = []
    i, n = 0, len(text)
    while i < n:
        if text[i] in _INVISIBLE:
            i += 1
            continue
        group, j = _FOLD.get(text[i], text[i]), i + 1
        while j < n and (text[j] in _INVISIBLE or unicodedata.combining(text[j])):
            group += "" if text[j] in _INVISIBLE else text[j]
            j += 1
        for piece in unicodedata.normalize("NFC", group) if len(group) > 1 else group:
            out.append(piece)
            index.append(i)
        i = j
    return "".join(out), index


def scan(text: str, source: str | None = None, *, where: str = "text",
         whitelist: list[str] | None = None) -> list[Finding]:
    """Hallazgos en `text` (el resultado). `source`: el original, para cruzar nombres.
    `whitelist`: términos que el usuario pidió conservar, uno por uno (no es un «aceptar todo»).

    Se revisa el texto tal como se ve: un espacio de ancho cero dentro de un nombre no lo esconde.
    Las posiciones de los hallazgos se refieren a `text`."""
    try:
        view, index = _visible(text)
        found = _scan(view, _visible(source)[0] if source else source, where,
                      [_visible(w)[0] for w in whitelist] if whitelist else whitelist)
        if index is None:
            return found
        back = index + [len(text)]
        return [replace(f, start=back[f.start], end=back[f.end]) for f in found]
    except Exception:  # noqa: BLE001 — ante cualquier error, bloquear (sin detalles del contenido)
        return [Finding("ERROR", "guard_error", CRITICAL, 0, 0, None, where)]


def _scan(text: str, source: str | None, where: str, whitelist: list[str] | None) -> list[Finding]:
    try:
        spans = _exception_spans(text, [w for w in (whitelist or []) if len(w.strip()) >= 3])
        c = _Collector(text)
        _labeled(c, text)
        _address_tail(c, text)
        _emails(c, text)
        _context_names(c, text)
        _context_ocr(c, text)
        _honorifics(c, text)
        _marker_residue(c, text)
        _marker_given(c, text)
        _placeholder_residue(c, text)
        _bed_lines(c, text)
        if source:
            # antes de las listas a revisar: un nombre crítico del original no queda tapado por una
            # alerta «a revisar» sobre el mismo texto unido en un párrafo
            _source_names(c, text, source)
        _records(c, text)
        _numbers(c, text)
        _phones_ocr(c, text)
        _capitalized_names(c, text)
        out = sorted((f for f in c.findings if not (spans and _allowed(text, f.start, f.end, spans))),
                     key=lambda f: f.start)
        if where != "text":
            out = [Finding(f.category, f.rule, f.severity, f.start, f.end, f.page, where) for f in out]
        return out
    except Exception:  # noqa: BLE001 — ante cualquier error, bloquear (sin detalles del contenido)
        return [Finding("ERROR", "guard_error", CRITICAL, 0, 0, None, where)]


def verdict(findings: list[Finding]) -> str:
    """«block» (algún crítico), «review» (sólo ambiguos) o «pass»."""
    if any(f.severity == CRITICAL for f in findings):
        return "block"
    return "review" if findings else "pass"


def summary(findings: list[Finding]) -> dict[str, object]:
    """Resumen sin valores: cuántos por severidad y categoría, y páginas afectadas."""
    out: dict[str, object] = {"verdict": verdict(findings), "critical": 0, "review": 0, "by_category": {},
                              "pages": sorted({f.page for f in findings if f.page is not None})}
    cats: dict[str, int] = {}
    for f in findings:
        out[f.severity] = int(out[f.severity]) + 1  # type: ignore[call-overload]
        cats[f.category] = cats.get(f.category, 0) + 1
    out["by_category"] = cats
    return out


def scan_filename(name: str) -> list[Finding]:
    """El nombre del archivo de salida no debe llevar datos personales (sólo genéricos)."""
    # una fecha («informe_2027-01-15») no es un identificador (revisión de Claude sobre f4e6f21)
    stem = _FILENAME_DATE_RE.sub(" ", Path(name).stem).replace("_", " ").replace("-", " ")
    found = [Finding(f.category, f.rule, CRITICAL, 0, 0, None, "filename")
             for f in scan(stem) if f.category != "NAME" or f.rule != "capitalized_sequence"]
    words = [w for w in _WORD_RE.findall(stem) if _plain(w) not in _COMMON and _plain(w) not in _GENERIC_NAME_WORDS
             and _plain(w) not in _CLINICAL and _plain(w) not in _BED_STATES]
    if len(words) >= 2:  # dos palabras que no son genéricas («juan_perez.pdf»)
        found.append(Finding("NAME", "filename_words", CRITICAL, 0, 0, None, "filename"))
    if _ndigits(stem) >= 7:
        found.append(Finding("ID", "filename_number", CRITICAL, 0, 0, None, "filename"))
    return found


_GENERIC_NAME_WORDS = frozenset("""
documento documentos anonimizado anonimizada anonimo todo junto agrupado copia final nuevo nueva
resultado resultados informe archivo export exportado salida pdf txt md json docx version
noche dia tarde manana lab results report notes receta borrador revisado
""".split())
_FILENAME_DATE_RE = re.compile(
    r"(?<!\d)(?:(?:19|20)\d{2}[-_.]\d{1,2}[-_.]\d{1,2}|\d{1,2}[-_.]\d{1,2}[-_.](?:19|20)\d{2})(?!\d)")
