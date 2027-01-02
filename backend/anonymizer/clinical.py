"""Reconocedores clínicos estructurados (fase 2a de docs/arquitectura-deteccion-v2.md).

Encuentran intervalos de información clínica: resultados de laboratorio, electrolitos y gases,
signos vitales, dosis y frecuencias, fármacos con dosis o tras «Rp:», diagnósticos tras su
etiqueta o por frase conocida, códigos CIE-10 en contexto, epónimos tras un disparador y
procedimientos por su sufijo. Idea de los mapas de inclusión de Philter UCSF (BSD-3,
`get_exclude_include_maps`), con implementación propia para el español: las letras latinas se
tratan como letras, no como puntuación.

No es una lista blanca absoluta: un intervalo clínico no protege evidencia fuerte de identidad
(eso lo decidirá la fase 3). En esta fase todavía no lo usa el detector. El verificador
(`guard.py`) no debe importar este módulo. Equivalente en `rust/core/src/clinical.rs`.
"""

from __future__ import annotations

import re
import unicodedata
from dataclasses import dataclass

from . import rules

# Nombres de resultados (normalizados: sin «°», «º», «+», «⁺»; subíndices como dígitos; minúsculas).
LAB_NAMES = frozenset("""
hb hgb hemoglobina hto hct hcto hematocrito gb gr leuc leucocitos plaq plaquetas vcm hcm chcm rdw pcr vhs
na sodio k potasio cl cloro ca calcio mg magnesio p fosforo fósforo glu glic glicemia glucosa hgt bun urea crea
creat creatinina ph pco2 po2 pao2 paco2 hco3 be eb lactato lact sat sato2 spo2 sao2 fio2 etco2 fc fr pa pas pad
pam t temp tax peso talla imc inr tp ttpa tsh t3 t4 t4l ldl hdl tg col ct hba1c alb albumina albúmina bt bd got
gpt ast alt ggt fa ldh ck cpk trop tnt tni eva gcs glasgow diuresis ferritina vfg tfg
""".split())
UNITS = (r"uui/ml|µui/ml|mui/ml|miu/ml|mui/l"
         r"|mg/dl|mg/l|g/dl|g/l|mmol/l|meq/l|ui/l|u/l|ng/ml|pg/ml|mcg/dl|ug/dl|µg/dl|ml/min|mm/h|mmhg|mm\s?hg"
         r"|x10\^?\d+/?[µu]?l|/mm3|/ul|/µl|%|mg|mcg|µg|ug|g|kg|ml|l|ui|u|meq|mmol|lpm|rpm|cm|mm|°c|ºc|kg/m2")
_LETTER_AFTER = r"(?![^\W\d_])"
_NUM = r"[-+<>]?\d+(?:[.,]\d+)?"
_RESULT_RE = re.compile(
    rf"(?<![\w°º⁺₀-₉])(?P<name>[A-Za-zÁÉÍÓÚáéíóúñÑ][A-Za-z0-9°º⁺+₀-₉áéíóúñÑ]{{0,14}})[ \t]*(?P<sep>[=:]|[ \t])[ \t]*"
    rf"{_NUM}(?:[ \t]*(?:{UNITS}){_LETTER_AFTER})?", re.IGNORECASE)
_RANGE_RE = re.compile(
    r"(?<![\w.,])\d{1,3}(?:[.,]\d+)*[ \t]*-[ \t]*\d{1,3}(?:[.,]\d+)*(?![\w\-]|[.,]\d)")
_RANGE_CONTEXT_RE = re.compile(
    r"(?i)(?<![\w])(?:rango|referencia|vr|valor(?:es)?[ \t]+normal(?:es)?)(?![\w])")
_VITAL_RES = (
    ("pa", re.compile(rf"(?<![\w])(?:p/?a|presi[oó]n(?:[ \t]+arterial)?)[ \t:=]*\d{{2,3}}[ \t]*/[ \t]*\d{{2,3}}"
                      rf"(?:[ \t]*mm[ \t]?hg)?{_LETTER_AFTER}", re.IGNORECASE)),
    ("bp_unit", re.compile(rf"(?<![\d/])\d{{2,3}}[ \t]*/[ \t]*\d{{2,3}}[ \t]*mm[ \t]?hg{_LETTER_AFTER}",
                           re.IGNORECASE)),
    ("temp", re.compile(rf"(?<![\w])(?:t[°º]?|temp(?:eratura)?|t\.?[ \t]?ax(?:ilar)?)[ \t:=]*\d{{2}}[.,]\d"
                        rf"(?:[ \t]*[°º][ \t]?c)?{_LETTER_AFTER}", re.IGNORECASE)),
    ("temp_unit", re.compile(rf"(?<![\d.,])\d{{2}}(?:[.,]\d)?[ \t]*[°º][ \t]?c{_LETTER_AFTER}", re.IGNORECASE)),
    ("sat", re.compile(r"(?<![\w])(?:sat(?:o2|o₂)?|spo2|spo₂|sao2)[ \t:=]*\d{2,3}[ \t]*%", re.IGNORECASE)),
)
_DOSE_RE = re.compile(
    rf"(?<![\w.,])\d+(?:[.,]\d+)?[ \t]*(?:mg|mcg|µg|ug|g|ml|ui|u|meq|gotas|gts|comp(?:rimidos?)?|c[aá]psulas?"
    rf"|amp(?:ollas?)?|puff|inh|sobres?|tabletas?|tab){_LETTER_AFTER}"
    rf"(?:[ \t]*(?:cada|c/)[ \t]*\d+[ \t]*(?:h|hrs?|horas){_LETTER_AFTER})?"
    rf"(?:[ \t]*por[ \t]*\d+[ \t]*(?:d[ií]as?|semanas?){_LETTER_AFTER})?", re.IGNORECASE)
_FREQ_RE = re.compile(rf"(?<![\w])(?:cada|c/)[ \t]*\d+[ \t]*(?:h|hrs?|horas|d[ií]as?){_LETTER_AFTER}", re.IGNORECASE)
# Principios activos frecuentes (lista propia, breve). Sólo cuentan con una dosis cerca o tras «Rp:».
DRUGS = frozenset("""
paracetamol ibuprofeno ketorolaco diclofenaco naproxeno metamizol tramadol morfina fentanilo codeína
amoxicilina ampicilina cefazolina ceftriaxona cefadroxilo cloxacilina clindamicina azitromicina claritromicina
ciprofloxacino levofloxacino metronidazol nitrofurantoína cotrimoxazol vancomicina gentamicina
metformina glibenclamida insulina sitagliptina empagliflozina dapagliflozina
losartán losartan enalapril captopril amlodipino nifedipino atenolol carvedilol propranolol bisoprolol
hidroclorotiazida furosemida espironolactona atorvastatina simvastatina rosuvastatina aspirina ácido clopidogrel
warfarina acenocumarol heparina enoxaparina omeprazol pantoprazol ranitidina famotidina ondansetrón metoclopramida
domperidona salbutamol budesonida fluticasona prednisona prednisolona hidrocortisona dexametasona betametasona
levotiroxina sertralina fluoxetina escitalopram paroxetina clonazepam alprazolam diazepam lorazepam quetiapina
risperidona haloperidol olanzapina litio ácido valproico carbamazepina levetiracetam fenitoína pregabalina
gabapentina loratadina cetirizina clorfenamina hierro sulfato ácido fólico vitamina calcio alopurinol colchicina
""".split())
_DRUG_RE = re.compile(r"(?<![A-Za-zÀ-ÖØ-öø-ÿ0-9_])[A-Za-zÀ-ÖØ-öø-ÿ]{2,}(?![A-Za-zÀ-ÖØ-öø-ÿ0-9_])")
_RP_RE = re.compile(r"(?i)(?<![\w])(?:rp|receta|indicaci[oó]n(?:es)?|tratamiento|medicamentos?)[ \t]*[.:][ \t]*")
_DX_LABEL_RE = re.compile(r"(?i)(?<![\w])(?:diagn[oó]sticos?|dg|dx|hip[oó]tesis(?:[ \t]+diagn[oó]stica)?)"
                          r"[ \t]*(?:\d[ \t]*)?[.:][ \t]*")
_DX_PHRASES = re.compile(
    r"(?i)(?<![\w])(?:diabetes[ \t]+mellitus(?:[ \t]+tipo[ \t]+(?:1|2|i|ii))?|hipertensi[oó]n[ \t]+arterial"
    r"(?:[ \t]+cr[oó]nica)?|insuficiencia[ \t]+(?:card[ií]aca|renal|respiratoria)(?:[ \t]+(?:aguda|cr[oó]nica))?"
    r"|enfermedad[ \t]+renal[ \t]+cr[oó]nica|neumon[ií]a(?:[ \t]+adquirida[ \t]+en[ \t]+la[ \t]+comunidad)?"
    r"|asma(?:[ \t]+bronquial)?|epoc|fibrilaci[oó]n[ \t]+auricular|infarto[ \t]+agudo[ \t]+(?:al|de)[ \t]+miocardio"
    r"|accidente[ \t]+cerebrovascular|hipotiroidismo|hipertiroidismo|dislipidemia|obesidad|anemia"
    r"|infecci[oó]n[ \t]+(?:urinaria|del[ \t]+tracto[ \t]+urinario)|sepsis|fractura[ \t]+de[ \t]+cadera"
    r"|depresi[oó]n|trastorno[ \t]+de[ \t]+ansiedad|c[aá]ncer[ \t]+de[ \t]+[a-záéíóúñ]+|covid-?19)(?![\w])")
_ICD10_RE = re.compile(r"(?<![\w.])[A-TV-Z]\d{2}(?:\.\d{1,2})?(?![\w])")
_ICD10_CONTEXT_RE = re.compile(r"(?i)cie|diagn|dg\b|dx\b|c[oó]digo")
_EPONYM_RE = re.compile(
    r"(?<![\w])(?:[Ss][ií]ndrome|[Ee]nfermedad|[Ss]igno|[Rr]eflejo|[Mm]aniobra|[Tt]est|[Pp]rueba|[Ee]scala"
    r"|[Ff]en[oó]meno|[Tt]r[ií]ada|[Cc]riterios|[Cc]lasificaci[oó]n)[ \t]+de[ \t]+[A-ZÀ-ÖØ-Þ][A-Za-zÀ-ÖØ-öø-ÿ'’]*"
    r"(?:[ \t]*(?:-|y|[ \t])[ \t]*[A-ZÀ-ÖØ-Þ][A-Za-zÀ-ÖØ-öø-ÿ'’]*)?"
    r"(?:[ \t]+(?:positiv[oa]|negativ[oa]|descartad[oa]|en[ \t]+remisi[oó]n|\d{1,3}(?![\w.,])))?")
_PROCEDURE_RE = re.compile(
    r"(?i)(?<![\w])[^\W\d_]{3,}(?:ectom[ií]a|scop[ií]a|graf[ií]a|plast[ií]a|otom[ií]a|ostom[ií]a|centesis|rrafia)"
    r"(?![\w])")


@dataclass(frozen=True)
class ClinicalSpan:
    start: int
    end: int
    kind: str  # lab | vital | dose | drug | dx | icd10 | eponym | procedure
    rule: str


def lab_name(name: str) -> str:
    """«Tº» -> «t», «SpO₂» -> «spo2», «Na+» -> «na»."""
    return unicodedata.normalize("NFKC", "".join(c for c in name if c not in "°º+⁺")).lower()


def _line_end(text: str, pos: int) -> int:
    nl = text.find("\n", pos)
    return len(text) if nl < 0 else nl


def find_clinical(text: str) -> list[ClinicalSpan]:
    """Intervalos clínicos, ordenados por posición (pueden superponerse)."""
    out: list[ClinicalSpan] = []
    for m in _RESULT_RE.finditer(text):
        name = m.group("name")
        key = lab_name(name)
        # un nombre de una letra («T», «K», «P») sólo con «=»/«:» o con su signo («T°», «K+»)
        if key in LAB_NAMES and (len(key) > 1 or m.group("sep").strip() or key != name.lower()):
            out.append(ClinicalSpan(m.start(), m.end(), "lab", "lab_result"))
    # rango de referencia («4.500 - 11.000») sólo en una línea con un resultado o tras «rango», «VR»...
    lab_lines = {text.rfind("\n", 0, s.start) for s in out}
    out.extend(ClinicalSpan(m.start(), m.end(), "lab", "reference_range") for m in _RANGE_RE.finditer(text)
               if text.rfind("\n", 0, m.start()) in lab_lines
               or _RANGE_CONTEXT_RE.search(text, text.rfind("\n", 0, m.start()) + 1, m.start()))
    for rule, rx in _VITAL_RES:
        out.extend(ClinicalSpan(m.start(), m.end(), "vital", rule) for m in rx.finditer(text))
    out.extend(ClinicalSpan(m.start(), m.end(), "dose", "dose") for m in _DOSE_RE.finditer(text))
    out.extend(ClinicalSpan(m.start(), m.end(), "dose", "frequency") for m in _FREQ_RE.finditer(text))
    doses = [(s.start, s.end) for s in out if s.kind == "dose"]
    rp_ends = [m.end() for m in _RP_RE.finditer(text)]
    for m in _DRUG_RE.finditer(text):
        word = m.group(0).lower()
        if word not in DRUGS:
            continue
        near_dose = any(0 <= a - m.end() <= 24 and "\n" not in text[m.end():a] for a, _ in doses)
        after_rp = any(0 <= m.start() - e <= 3 for e in rp_ends)
        if near_dose:
            # el fármaco y su dosis forman un solo intervalo («Losartán 50 mg cada 12 horas»)
            end = min(b for a, b in doses if 0 <= a - m.end() <= 24 and "\n" not in text[m.end():a])
            out.append(ClinicalSpan(m.start(), end, "drug", "drug_dose"))
        elif after_rp:
            out.append(ClinicalSpan(m.start(), m.end(), "drug", "drug_rp"))
    for m in _DX_LABEL_RE.finditer(text):
        end = _line_end(text, m.end())
        rest = text[m.end():end]
        stop = rules.VALUE_STOP_RE.search(rest)
        cut = stop.start() if stop else len(rest)
        # «Diagnóstico: Neumonía Paciente= Jorge Rivera»: otra etiqueta con «=» también termina el diagnóstico
        # (revisión de Codex aa02ac8); «=» por «:» no cambia las posiciones.
        nxt = rules.NEXT_LABEL_RE.search(rest[:cut].replace("=", ":"))
        if nxt and nxt.start() > 0:
            cut = nxt.start()
        value_end = m.end() + cut
        while value_end > m.end() and text[value_end - 1] in " \t*_":
            value_end -= 1
        if value_end > m.end():
            out.append(ClinicalSpan(m.end(), value_end, "dx", "dx_label"))
    out.extend(ClinicalSpan(m.start(), m.end(), "dx", "dx_phrase") for m in _DX_PHRASES.finditer(text))
    for m in _ICD10_RE.finditer(text):
        ls = text.rfind("\n", 0, m.start()) + 1
        line = text[ls:_line_end(text, m.start())]
        if _ICD10_CONTEXT_RE.search(line) or len(_ICD10_RE.findall(line)) >= 2:
            out.append(ClinicalSpan(m.start(), m.end(), "icd10", "icd10"))
    out.extend(ClinicalSpan(m.start(), m.end(), "eponym", "eponym") for m in _EPONYM_RE.finditer(text))
    out.extend(ClinicalSpan(m.start(), m.end(), "procedure", "procedure_suffix") for m in _PROCEDURE_RE.finditer(text))
    out.sort(key=lambda s: (s.start, -s.end, s.kind, s.rule))
    return out


def protected_intervals(text: str) -> list[tuple[int, int]]:
    """Unión de los intervalos clínicos."""
    merged: list[tuple[int, int]] = []
    for s in find_clinical(text):
        if merged and s.start <= merged[-1][1]:
            merged[-1] = (merged[-1][0], max(merged[-1][1], s.end))
        else:
            merged.append((s.start, s.end))
    return merged
