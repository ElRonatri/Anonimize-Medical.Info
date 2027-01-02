//! Reconocedores clínicos estructurados (fase 2a de docs/arquitectura-deteccion-v2.md).
//! Equivalente a `backend/anonymizer/clinical.py`; ver allí la explicación. No es una lista blanca
//! absoluta y todavía no lo usa el detector. El verificador (`guard.rs`) no debe importar este módulo.

use crate::rules;
use crate::rx::fancy;
use fancy_regex::Regex;
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

/// Nombres de resultados normalizados (ver `lab_name`). Ordenados para búsqueda binaria.
pub const LAB_NAMES: &[&str] = &[
    "alb", "albumina", "albúmina", "alt", "ast", "bd", "be", "bt", "bun", "ca", "calcio", "chcm", "ck", "cl",
    "cloro", "col", "cpk", "crea", "creat", "creatinina", "ct", "diuresis", "eb", "etco2", "eva", "fa", "fc",
    "ferritina", "fio2", "fosforo", "fr", "fósforo", "gb", "gcs", "ggt", "glasgow", "glic", "glicemia", "glu",
    "glucosa", "got", "gpt", "gr", "hb", "hba1c", "hcm", "hco3", "hct", "hcto", "hdl", "hematocrito",
    "hemoglobina", "hgb", "hgt", "hto", "imc", "inr", "k", "lact", "lactato", "ldh", "ldl", "leuc",
    "leucocitos", "magnesio", "mg", "na", "p", "pa", "paco2", "pad", "pam", "pao2", "pas", "pco2", "pcr",
    "peso", "ph", "plaq", "plaquetas", "po2", "potasio", "rdw", "sao2", "sat", "sato2", "sodio", "spo2", "t",
    "t3", "t4", "t4l", "talla", "tax", "temp", "tfg", "tg", "tni", "tnt", "tp", "trop", "tsh", "ttpa", "urea",
    "vcm", "vfg", "vhs",
];
/// Principios activos frecuentes. Sólo cuentan con una dosis cerca o tras «Rp:».
pub const DRUGS: &[&str] = &[
    "acenocumarol", "alopurinol", "alprazolam", "amlodipino", "amoxicilina", "ampicilina", "aspirina",
    "atenolol", "atorvastatina", "azitromicina", "betametasona", "bisoprolol", "budesonida", "calcio",
    "captopril", "carbamazepina", "carvedilol", "cefadroxilo", "cefazolina", "ceftriaxona", "cetirizina",
    "ciprofloxacino", "claritromicina", "clindamicina", "clonazepam", "clopidogrel", "clorfenamina",
    "cloxacilina", "codeína", "colchicina", "cotrimoxazol", "dapagliflozina", "dexametasona", "diazepam",
    "diclofenaco", "domperidona", "empagliflozina", "enalapril", "enoxaparina", "escitalopram",
    "espironolactona", "famotidina", "fenitoína", "fentanilo", "fluoxetina", "fluticasona", "furosemida",
    "fólico", "gabapentina", "gentamicina", "glibenclamida", "haloperidol", "heparina", "hidroclorotiazida",
    "hidrocortisona", "hierro", "ibuprofeno", "insulina", "ketorolaco", "levetiracetam", "levofloxacino",
    "levotiroxina", "litio", "loratadina", "lorazepam", "losartan", "losartán", "metamizol", "metformina",
    "metoclopramida", "metronidazol", "morfina", "naproxeno", "nifedipino", "nitrofurantoína", "olanzapina",
    "omeprazol", "ondansetrón", "pantoprazol", "paracetamol", "paroxetina", "prednisolona", "prednisona",
    "pregabalina", "propranolol", "quetiapina", "ranitidina", "risperidona", "rosuvastatina", "salbutamol",
    "sertralina", "simvastatina", "sitagliptina", "sulfato", "tramadol", "valproico", "vancomicina",
    "vitamina", "warfarina", "ácido",
];

const UNITS: &str = concat!(
    r"uui/ml|µui/ml|mui/ml|miu/ml|mui/l",
    r"|mg/dl|mg/l|g/dl|g/l|mmol/l|meq/l|ui/l|u/l|ng/ml|pg/ml|mcg/dl|ug/dl|µg/dl|ml/min|mm/h|mmhg|mm\s?hg",
    r"|x10\^?\d+/?[µu]?l|/mm3|/ul|/µl|%|mg|mcg|µg|ug|g|kg|ml|l|ui|u|meq|mmol|lpm|rpm|cm|mm|°c|ºc|kg/m2"
);
const LETTER_AFTER: &str = r"(?![^\W\d_])";
const NUM: &str = r"[-+<>]?\d+(?:[.,]\d+)?";

fn rx(p: &str) -> Regex {
    fancy(p).expect("regex")
}

static RESULT_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(&format!(
        r"(?i)(?<![\w°º⁺₀-₉])(?P<name>[A-Za-zÁÉÍÓÚáéíóúñÑ][A-Za-z0-9°º⁺+₀-₉áéíóúñÑ]{{0,14}})[ \t]*(?P<sep>[=:]|[ \t])[ \t]*{NUM}(?:[ \t]*(?:{UNITS}){LETTER_AFTER})?"
    ))
});
static RANGE_RE: LazyLock<Regex> =
    LazyLock::new(|| rx(r"(?<![\w.,])\d{1,3}(?:[.,]\d+)*[ \t]*-[ \t]*\d{1,3}(?:[.,]\d+)*(?![\w\-]|[.,]\d)"));
static RANGE_CONTEXT_RE: LazyLock<Regex> =
    LazyLock::new(|| rx(r"(?i)(?<![\w])(?:rango|referencia|vr|valor(?:es)?[ \t]+normal(?:es)?)(?![\w])"));
static VITAL_RES: LazyLock<Vec<(&'static str, Regex)>> = LazyLock::new(|| {
    vec![
        ("pa", rx(&format!(r"(?i)(?<![\w])(?:p/?a|presi[oó]n(?:[ \t]+arterial)?)[ \t:=]*\d{{2,3}}[ \t]*/[ \t]*\d{{2,3}}(?:[ \t]*mm[ \t]?hg)?{LETTER_AFTER}"))),
        ("bp_unit", rx(&format!(r"(?i)(?<![\d/])\d{{2,3}}[ \t]*/[ \t]*\d{{2,3}}[ \t]*mm[ \t]?hg{LETTER_AFTER}"))),
        ("temp", rx(&format!(r"(?i)(?<![\w])(?:t[°º]?|temp(?:eratura)?|t\.?[ \t]?ax(?:ilar)?)[ \t:=]*\d{{2}}[.,]\d(?:[ \t]*[°º][ \t]?c)?{LETTER_AFTER}"))),
        ("temp_unit", rx(&format!(r"(?i)(?<![\d.,])\d{{2}}(?:[.,]\d)?[ \t]*[°º][ \t]?c{LETTER_AFTER}"))),
        ("sat", rx(r"(?i)(?<![\w])(?:sat(?:o2|o₂)?|spo2|spo₂|sao2)[ \t:=]*\d{2,3}[ \t]*%")),
    ]
});
static DOSE_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(&format!(
        r"(?i)(?<![\w.,])\d+(?:[.,]\d+)?[ \t]*(?:mg|mcg|µg|ug|g|ml|ui|u|meq|gotas|gts|comp(?:rimidos?)?|c[aá]psulas?|amp(?:ollas?)?|puff|inh|sobres?|tabletas?|tab){LETTER_AFTER}(?:[ \t]*(?:cada|c/)[ \t]*\d+[ \t]*(?:h|hrs?|horas){LETTER_AFTER})?(?:[ \t]*por[ \t]*\d+[ \t]*(?:d[ií]as?|semanas?){LETTER_AFTER})?"
    ))
});
static FREQ_RE: LazyLock<Regex> =
    LazyLock::new(|| rx(&format!(r"(?i)(?<![\w])(?:cada|c/)[ \t]*\d+[ \t]*(?:h|hrs?|horas|d[ií]as?){LETTER_AFTER}")));
static DRUG_RE: LazyLock<Regex> = LazyLock::new(|| rx(r"(?<![A-Za-zÀ-ÖØ-öø-ÿ0-9_])[A-Za-zÀ-ÖØ-öø-ÿ]{2,}(?![A-Za-zÀ-ÖØ-öø-ÿ0-9_])"));
static RP_RE: LazyLock<Regex> =
    LazyLock::new(|| rx(r"(?i)(?<![\w])(?:rp|receta|indicaci[oó]n(?:es)?|tratamiento|medicamentos?)[ \t]*[.:][ \t]*"));
static DX_LABEL_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(r"(?i)(?<![\w])(?:diagn[oó]sticos?|dg|dx|hip[oó]tesis(?:[ \t]+diagn[oó]stica)?)[ \t]*(?:\d[ \t]*)?[.:][ \t]*")
});
static DX_PHRASES: LazyLock<Regex> = LazyLock::new(|| {
    rx(concat!(
        r"(?i)(?<![\w])(?:diabetes[ \t]+mellitus(?:[ \t]+tipo[ \t]+(?:1|2|i|ii))?|hipertensi[oó]n[ \t]+arterial",
        r"(?:[ \t]+cr[oó]nica)?|insuficiencia[ \t]+(?:card[ií]aca|renal|respiratoria)(?:[ \t]+(?:aguda|cr[oó]nica))?",
        r"|enfermedad[ \t]+renal[ \t]+cr[oó]nica|neumon[ií]a(?:[ \t]+adquirida[ \t]+en[ \t]+la[ \t]+comunidad)?",
        r"|asma(?:[ \t]+bronquial)?|epoc|fibrilaci[oó]n[ \t]+auricular|infarto[ \t]+agudo[ \t]+(?:al|de)[ \t]+miocardio",
        r"|accidente[ \t]+cerebrovascular|hipotiroidismo|hipertiroidismo|dislipidemia|obesidad|anemia",
        r"|infecci[oó]n[ \t]+(?:urinaria|del[ \t]+tracto[ \t]+urinario)|sepsis|fractura[ \t]+de[ \t]+cadera",
        r"|depresi[oó]n|trastorno[ \t]+de[ \t]+ansiedad|c[aá]ncer[ \t]+de[ \t]+[a-záéíóúñ]+|covid-?19)(?![\w])"
    ))
});
static ICD10_RE: LazyLock<Regex> = LazyLock::new(|| rx(r"(?<![\w.])[A-TV-Z]\d{2}(?:\.\d{1,2})?(?![\w])"));
static ICD10_CONTEXT_RE: LazyLock<Regex> = LazyLock::new(|| rx(r"(?i)cie|diagn|dg\b|dx\b|c[oó]digo"));
static EPONYM_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(concat!(
        r"(?<![\w])(?:[Ss][ií]ndrome|[Ee]nfermedad|[Ss]igno|[Rr]eflejo|[Mm]aniobra|[Tt]est|[Pp]rueba|[Ee]scala",
        r"|[Ff]en[oó]meno|[Tt]r[ií]ada|[Cc]riterios|[Cc]lasificaci[oó]n)[ \t]+de[ \t]+[A-ZÀ-ÖØ-Þ][A-Za-zÀ-ÖØ-öø-ÿ'’]*",
        r"(?:[ \t]*(?:-|y|[ \t])[ \t]*[A-ZÀ-ÖØ-Þ][A-Za-zÀ-ÖØ-öø-ÿ'’]*)?",
        r"(?:[ \t]+(?:positiv[oa]|negativ[oa]|descartad[oa]|en[ \t]+remisi[oó]n|\d{1,3}(?![\w.,])))?"
    ))
});
static PROCEDURE_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(r"(?i)(?<![\w])[^\W\d_]{3,}(?:ectom[ií]a|scop[ií]a|graf[ií]a|plast[ií]a|otom[ií]a|ostom[ií]a|centesis|rrafia)(?![\w])")
});

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClinicalSpan {
    pub start: usize,
    pub end: usize,
    pub kind: &'static str,
    pub rule: &'static str,
}

/// «Tº» -> «t», «SpO₂» -> «spo2», «Na+» -> «na».
pub fn lab_name(name: &str) -> String {
    name.chars().filter(|c| !"°º+⁺".contains(*c)).nfkc().collect::<String>().to_lowercase()
}

fn line_start(text: &str, pos: usize) -> usize {
    text[..pos].rfind('\n').map_or(0, |i| i + 1)
}

fn line_end(text: &str, pos: usize) -> usize {
    text[pos..].find('\n').map_or(text.len(), |i| pos + i)
}

fn chars_between(text: &str, a: usize, b: usize) -> usize {
    text[a..b].chars().count()
}

fn all(re: &Regex, text: &str) -> Vec<(usize, usize)> {
    re.find_iter(text).map_while(Result::ok).map(|m| (m.start(), m.end())).collect()
}

fn span(start: usize, end: usize, kind: &'static str, rule: &'static str) -> ClinicalSpan {
    ClinicalSpan { start, end, kind, rule }
}

/// Intervalos clínicos (bytes), ordenados por posición (pueden superponerse).
pub fn find_clinical(text: &str) -> Vec<ClinicalSpan> {
    let mut out = vec![];
    for caps in RESULT_RE.captures_iter(text).map_while(Result::ok) {
        let m = caps.get(0).expect("match");
        let name = caps.name("name").expect("name").as_str();
        let key = lab_name(name);
        let sep = !caps.name("sep").expect("sep").as_str().trim().is_empty();
        if LAB_NAMES.binary_search(&key.as_str()).is_ok()
            && (key.chars().count() > 1 || sep || key != name.to_lowercase())
        {
            out.push(span(m.start(), m.end(), "lab", "lab_result"));
        }
    }
    // rango de referencia sólo en una línea con un resultado o tras «rango», «VR»...
    let lab_lines: Vec<usize> = out.iter().map(|s| line_start(text, s.start)).collect();
    for (a, b) in all(&RANGE_RE, text) {
        let ls = line_start(text, a);
        if lab_lines.contains(&ls) || RANGE_CONTEXT_RE.is_match(&text[ls..a]).unwrap_or(false) {
            out.push(span(a, b, "lab", "reference_range"));
        }
    }
    for (rule, re) in VITAL_RES.iter() {
        out.extend(all(re, text).into_iter().map(|(a, b)| span(a, b, "vital", rule)));
    }
    out.extend(all(&DOSE_RE, text).into_iter().map(|(a, b)| span(a, b, "dose", "dose")));
    out.extend(all(&FREQ_RE, text).into_iter().map(|(a, b)| span(a, b, "dose", "frequency")));
    let doses: Vec<(usize, usize)> = out.iter().filter(|s| s.kind == "dose").map(|s| (s.start, s.end)).collect();
    let rp_ends: Vec<usize> = all(&RP_RE, text).into_iter().map(|(_, b)| b).collect();
    for (a, b) in all(&DRUG_RE, text) {
        let word = text[a..b].to_lowercase();
        if DRUGS.binary_search(&word.as_str()).is_err() {
            continue;
        }
        let near = |&&(da, _): &&(usize, usize)| da >= b && chars_between(text, b, da) <= 24 && !text[b..da].contains('\n');
        if let Some(end) = doses.iter().filter(near).map(|&(_, de)| de).min() {
            out.push(span(a, end, "drug", "drug_dose"));
        } else if rp_ends.iter().any(|&e| a >= e && chars_between(text, e, a) <= 3) {
            out.push(span(a, b, "drug", "drug_rp"));
        }
    }
    for (_, me) in all(&DX_LABEL_RE, text) {
        let end = line_end(text, me);
        let rest = &text[me..end];
        let mut cut = rules::VALUE_STOP_RE.find(rest).ok().flatten().map_or(rest.len(), |m| m.start());
        // «Diagnóstico: Neumonía Paciente= Jorge Rivera»: otra etiqueta con «=» también termina el diagnóstico
        // (revisión de Codex aa02ac8); «=» por «:» no cambia las posiciones.
        let head = rest[..cut].replace('=', ":");
        if let Some(n) = rules::NEXT_LABEL_RE.find(&head).ok().flatten() {
            if n.start() > 0 {
                cut = n.start();
            }
        }
        let mut value_end = me + cut;
        while value_end > me && matches!(text.as_bytes()[value_end - 1], b' ' | b'\t' | b'*' | b'_') {
            value_end -= 1;
        }
        if value_end > me {
            out.push(span(me, value_end, "dx", "dx_label"));
        }
    }
    out.extend(all(&DX_PHRASES, text).into_iter().map(|(a, b)| span(a, b, "dx", "dx_phrase")));
    for (a, b) in all(&ICD10_RE, text) {
        let line = &text[line_start(text, a)..line_end(text, a)];
        if ICD10_CONTEXT_RE.is_match(line).unwrap_or(false) || all(&ICD10_RE, line).len() >= 2 {
            out.push(span(a, b, "icd10", "icd10"));
        }
    }
    out.extend(all(&EPONYM_RE, text).into_iter().map(|(a, b)| span(a, b, "eponym", "eponym")));
    out.extend(all(&PROCEDURE_RE, text).into_iter().map(|(a, b)| span(a, b, "procedure", "procedure_suffix")));
    out.sort_by(|x, y| (x.start, std::cmp::Reverse(x.end), x.kind, x.rule).cmp(&(y.start, std::cmp::Reverse(y.end), y.kind, y.rule)));
    out
}

/// Unión de los intervalos clínicos.
pub fn protected_intervals(text: &str) -> Vec<(usize, usize)> {
    let mut merged: Vec<(usize, usize)> = vec![];
    for s in find_clinical(text) {
        match merged.last_mut() {
            Some(last) if s.start <= last.1 => last.1 = last.1.max(s.end),
            _ => merged.push((s.start, s.end)),
        }
    }
    merged
}
