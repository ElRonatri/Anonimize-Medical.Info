//! Reglas de detección: etiquetas (ES/EN) y patrones de identificadores (port de `rules.py`).
//!
//! Las expresiones se copian tal cual de Python. `fancy_regex` soporta lookbehind, lookahead y
//! `(?P<name>...)` con la misma semántica (Python sólo admite lookbehind de ancho fijo).

use fancy_regex::Regex;
use std::sync::LazyLock;

// --------------------------------------------------------------------------- utilidades

pub const UPPER: &str = "A-ZÁÉÍÓÚÑÜÀÈÌÒÙÂÊÎÔÛÄËÏÖÇ";
pub const LOWER: &str = "a-záéíóúñüàèìòùâêîôûäëïöç";

pub fn letter() -> String {
    format!("{UPPER}{LOWER}")
}

pub const PARTICLES: &[&str] = &[
    "de", "del", "la", "las", "los", "y", "e", "da", "das", "do", "dos", "di", "van", "von", "der",
    "den", "mc", "mac", "san", "st",
];

pub const TITLES: &[&str] = &[
    "dr", "dra", "dres", "drs", "sr", "sra", "srta", "sres", "don", "doña", "dña", "mr", "mrs", "ms",
    "miss", "mx", "prof", "lic", "enf", "eu", "klgo", "klga", "tm", "ing", "mg", "ps", "nut",
    "doctor", "doctora", "señor", "señora", "tens", "qf", "dr(a)",
];

pub const NON_NAME_WORDS: &[&str] = &[
    "edad", "sexo", "género", "genero", "masculino", "femenino", "hombre", "mujer", "varón",
    "varon", "rut", "run", "dni", "nie", "ci", "cc", "fecha", "hora", "años", "año", "meses",
    "días", "historia", "ficha", "clínica", "clinica", "diagnóstico", "diagnostico", "servicio",
    "cama", "sala", "previsión", "prevision", "fonasa", "isapre", "teléfono", "telefono",
    "dirección", "direccion", "domicilio", "n", "nº", "n°", "no", "nro", "número", "numero",
    "paciente", "nombre", "nombres", "apellido", "apellidos", "médico", "medico", "tratante",
    "firma", "timbre", "edad:", "peso", "talla", "estado", "civil", "soltero", "soltera", "casado",
    "casada", "viudo", "viuda", "divorciado", "divorciada", "ocupación", "nacionalidad", "chilena",
    "chileno", "examen", "exámenes", "resultado", "resultados", "informe", "epicrisis", "ingreso",
    "egreso", "alta", "unidad", "hospital", "clínico", "desconocido", "ninguno", "ninguna", "sin",
    "anónimo", "anonimo", "n/a", "na", "s/i", "si", "sí",
    // descriptores clínicos que pueden ir con mayúscula tras «Paciente» ("Paciente Diabético Tipo 2")
    "diabético", "diabética", "hipertenso", "hipertensa", "tipo", "crónico", "crónica", "portador",
    "portadora", "usuario", "usuaria", "postrado", "postrada", "adulto", "adulta", "pediátrico",
    "pediátrica", "obeso", "obesa", "embarazada", "oncológico", "oncológica", "hospitalizado",
    "hospitalizada", "ambulatorio", "ambulatoria", "grave", "estable", "conocido", "conocida",
    // inglés
    "age", "sex", "gender", "male", "female", "man", "woman", "date", "time", "dob", "mrn", "id",
    "ssn", "record", "number", "chart", "patient", "name", "physician", "provider", "unit", "room",
    "bed", "service", "diagnosis", "report", "results", "result", "single", "married", "widowed",
    "divorced", "unknown", "none", "years", "old", "yo", "y/o", "admission", "discharge", "phone",
    "address", "insurance", "page", "página", "pagina", "of", "de", "the", "and",
];

fn re(pattern: &str) -> Regex {
    crate::rx::fancy(pattern).unwrap_or_else(|e| panic!("regex inválida: {e}\n{pattern}"))
}

pub static NAME_TOKEN_RE: LazyLock<Regex> =
    LazyLock::new(|| re(&format!("^[{UPPER}][{}'’\\-]*$", letter())));
pub static INITIAL_RE: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"^[{UPPER}]\.$")));

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LabelRule {
    pub category: &'static str, // PATIENT, PERSON, PROFESSIONAL, ID, ...
    pub kind: &'static str,     // name | id | date | phone | address | email
    pub labels: &'static [&'static str],
    pub colon_required: bool,
}

// --------------------------------------------------------------------------- etiquetas

pub const PATIENT_LABELS: &[&str] = &[
    r"nombre\s+del\s+paciente", r"nombre\s+de\s+la\s+paciente", r"nombre\s+paciente",
    r"nombre\s+completo", r"nombres?\s+y\s+apellidos?", r"apellidos?\s+y\s+nombres?",
    r"nombre\s*\(s\)", r"nombres?", r"apellidos?", r"primer\s+apellido",
    r"segundo\s+apellido", r"apellido\s+paterno", r"apellido\s+materno", r"paciente",
    r"pcte\.?", r"pac\.", r"usuario\s*\(a\)", r"usuari[oa]", r"beneficiari[oa]",
    r"afiliad[oa]", r"titular", r"sr\s*\(a\)\.?", r"paciente\s+de\s+nombre",
    // inglés
    r"patient\s+name", r"patient's\s+name", r"pt\.?\s+name", r"full\s+name",
    r"first\s+name", r"given\s+name", r"middle\s+name", r"last\s+name", r"surname",
    r"family\s+name", r"name", r"patient", r"member\s+name", r"insured\s+name",
    r"beneficiary",
];

pub const PROFESSIONAL_LABELS: &[&str] = &[
    r"nombre\s+del\s+m[ée]dico", r"m[ée]dico\s+tratante", r"m[ée]dico\s+solicitante",
    r"m[ée]dico\s+responsable", r"m[ée]dico\s+de\s+turno", r"m[ée]dico\s+residente",
    r"m[ée]dico\s+informante", r"m[ée]dico", r"profesional(?:\s+responsable)?",
    r"tratante", r"doctora?", r"firmado\s+por", r"firma\s+m[ée]dico", r"solicitado\s+por",
    r"solicitante", r"informado\s+por", r"validado\s+por", r"revisado\s+por",
    r"realizado\s+por", r"atendido\s+por", r"enfermer[oa](?:\s+responsable)?",
    r"matr[oó]na", r"kinesi[oó]log[oa]", r"tecn[oó]log[oa]\s+m[ée]dic[oa]",
    r"residente", r"cirujan[oa]", r"anestesi[oó]log[oa]", r"anestesista",
    r"ayudante", r"especialista", r"interconsultor", r"evaluado\s+por", r"visado\s+por",
    r"aprobado\s+por", r"elaborado\s+por", r"indicado\s+por", r"derivado\s+por", r"tens",
    r"t[ée]cnico\s+param[ée]dico", r"t[ée]cnico\s+en\s+enfermer[ií]a", r"nutricionista",
    r"psic[oó]log[oa]", r"fonoaudi[oó]log[oa]", r"terapeuta(?:\s+ocupacional)?",
    r"odont[oó]log[oa]", r"cirujano\s+dentista", r"qu[ií]mico\s+farmac[ée]utico",
    r"intern[oa]", r"becad[oa]", r"e\.\s?u\.?", r"matr[oó]n",
    // inglés
    r"attending(?:\s+physician)?", r"physician", r"provider", r"referring\s+(?:physician|provider|doctor)",
    r"ordering\s+(?:physician|provider)", r"primary\s+care\s+(?:physician|provider)", r"pcp",
    r"(?:electronically\s+)?signed\s+by", r"reviewed\s+by", r"verified\s+by",
    r"reported\s+by", r"dictated\s+by", r"performed\s+by", r"nurse", r"surgeon",
    r"anesthesiologist", r"consultant",
];

pub const PERSON_LABELS: &[&str] = &[
    r"madre", r"padre", r"tutor(?:a)?(?:\s+legal)?", r"apoderad[oa]", r"acompañante",
    r"familiar(?:\s+responsable)?", r"contacto(?:\s+de\s+emergencia)?",
    r"en\s+caso\s+de\s+emergencia(?:\s+avisar\s+a)?", r"c[oó]nyuge", r"espos[oa]",
    r"hij[oa]", r"herman[oa]", r"pareja", r"cuidador(?:a)?", r"informante",
    r"representante\s+legal",
    // inglés
    r"mother", r"father", r"parent", r"guardian", r"next\s+of\s+kin",
    r"emergency\s+contact(?:\s+name)?", r"contact\s+person", r"spouse", r"caregiver",
    r"informant", r"legal\s+representative",
];

pub const RECORD_LABELS: &[&str] = &[
    r"n[°ºo]?\.?\s*(?:de\s+)?(?:historia|ficha)\s+cl[ií]nica", r"historia\s+cl[ií]nica",
    r"ficha(?:\s+cl[ií]nica)?", r"n\.?\s*h\.?\s*c\.?", r"h\.\s*c\.", r"hc",
    r"expediente(?:\s+cl[ií]nico)?", r"n[°ºo]?\.?\s*(?:de\s+)?expediente",
    r"episodio", r"n[°ºo]?\.?\s*(?:de\s+)?episodio", r"n[°ºo]?\.?\s*(?:de\s+)?admisi[oó]n",
    r"admisi[oó]n", r"n[°ºo]?\.?\s*(?:de\s+)?cuenta", r"n[°ºo]?\.?\s*(?:de\s+)?ingreso",
    r"n[°ºo]?\.?\s*(?:de\s+)?orden", r"n[°ºo]?\.?\s*(?:de\s+)?muestra", r"folio",
    r"id\s+(?:del\s+)?paciente", r"c[oó]digo\s+(?:del\s+)?paciente", r"registro",
    // inglés
    r"mrn", r"m\.r\.n\.", r"mr\s*#", r"medical\s+record(?:\s+(?:number|no\.?|#))?",
    r"chart(?:\s+(?:number|no\.?|#))?", r"account(?:\s+(?:number|no\.?|#))?",
    r"encounter(?:\s+(?:id|number|no\.?|#))?", r"visit(?:\s+(?:id|number|no\.?|#))?",
    r"accession(?:\s+(?:number|no\.?|#))?", r"case(?:\s+(?:number|no\.?|#))",
    r"patient\s+id", r"specimen\s+(?:id|number|no\.?)", r"order\s+(?:number|no\.?|#)",
];

pub const ID_LABELS_STRONG: &[&str] = &[
    r"r\.?u\.?t\.?", r"r\.u\.n\.?", r"d\.?n\.?i\.?", r"n\.?i\.?e\.?", r"n\.?i\.?f\.?",
    r"c[ée]dula(?:\s+de\s+(?:identidad|ciudadan[ií]a))?", r"cuil", r"cuit", r"curp",
    r"rfc", r"nss", r"nass", r"nuss",
    r"n[°ºo]?\.?\s*(?:de\s+)?afiliaci[oó]n", r"n[°ºo]?\.?\s*(?:de\s+)?seguridad\s+social", r"pasaporte",
    r"documento(?:\s+de\s+identidad)?", r"identificaci[oó]n", r"tarjeta\s+sanitaria",
    r"n[°ºo]?\.?\s*(?:de\s+)?afiliad[oa]", r"n[°ºo]?\.?\s*(?:de\s+)?p[oó]liza", r"p[oó]liza",
    // inglés
    r"ssn", r"social\s+security(?:\s+(?:number|no\.?|#))?", r"passport(?:\s+(?:number|no\.?))?",
    r"driver'?s\s+licen[cs]e(?:\s+(?:number|no\.?))?", r"insurance\s+(?:id|number|no\.?|#)",
    r"member\s+(?:id|number|no\.?|#)", r"subscriber\s+id", r"policy\s+(?:number|no\.?|#)",
    r"medicare(?:\s+(?:id|number|no\.?))?", r"medicaid(?:\s+(?:id|number|no\.?))?",
    r"nhs\s+(?:number|no\.?)", r"health\s+card(?:\s+(?:number|no\.?))?",
];

pub const ID_LABELS_WEAK: &[&str] = &[r"run", r"c\.?\s?i\.?", r"c\.?\s?c\.?", r"id", r"doc\.?", r"dni\s*/\s*nie"];

pub const BIRTH_LABELS: &[&str] = &[
    r"fecha\s*de\s*nac[ií]miento", r"f(?:ec(?:ha)?)?\.?\s*(?:de\s*)?nac(?:[ií]miento|\.)?",
    r"nac[ií]miento", r"f\.\s*n\.", r"nacid[oa]\s+el", r"date\s+of\s+birth", r"birth\s*date",
    r"d\.?o\.?b\.?", r"born(?:\s+on)?",
];

pub const PHONE_LABELS: &[&str] = &[
    r"tel[ée]fonos?(?:\s+(?:de\s+)?contacto)?", r"tel[ée]f\.?", r"tel\.?", r"tfno\.?",
    r"fonos?", r"celular", r"cel\.?", r"m[oó]vil", r"whatsapp", r"fax",
    r"(?:home|work|cell|mobile|contact)\s+phone", r"phone(?:\s+(?:number|no\.?|#))?",
    r"telephone", r"cell", r"mobile", r"contact\s+number",
];

pub const ADDRESS_LABELS: &[&str] = &[
    r"direcci[oó]n(?:\s+particular)?", r"domicilio", r"residencia", r"dir\.", r"calle",
    r"comuna", r"localidad", r"barrio", r"colonia", r"vereda", r"municipio",
    r"c[oó]digo\s+postal", r"c\.?\s?p\.", r"ciudad",
    // inglés
    r"(?:home\s+|street\s+|mailing\s+)?address", r"street", r"city", r"zip(?:\s+code)?",
    r"postal\s+code", r"town",
];

pub const EMAIL_LABELS: &[&str] = &[r"e-?mail", r"correo(?:\s+electr[oó]nico)?", r"email\s+address"];

pub const STOP_LABELS: &[&str] = &[
    r"edad", r"sexo", r"g[ée]nero", r"fecha", r"hora", r"servicio", r"cama", r"sala",
    r"previsi[oó]n", r"isapre", r"seguro", r"diagn[oó]stico", r"peso", r"talla",
    r"procedencia", r"estado\s+civil", r"ocupaci[oó]n", r"religi[oó]n",
    r"nacionalidad", r"especialidad", r"unidad", r"motivo", r"grupo\s+sangu[ií]neo",
    r"age", r"sex", r"gender", r"date", r"time", r"service", r"bed", r"room", r"ward",
    r"diagnosis", r"weight", r"height", r"marital\s+status", r"occupation", r"race",
    r"ethnicity", r"language", r"religion", r"unit", r"department", r"specialty",
    r"blood\s+type", r"insurance", r"payer",
];

pub const LABEL_RULES: &[LabelRule] = &[
    LabelRule { category: "BIRTHDATE", kind: "date", labels: BIRTH_LABELS, colon_required: false },
    LabelRule { category: "RECORD", kind: "id", labels: RECORD_LABELS, colon_required: false },
    LabelRule { category: "ID", kind: "id", labels: ID_LABELS_STRONG, colon_required: false },
    LabelRule { category: "ID", kind: "id", labels: ID_LABELS_WEAK, colon_required: true },
    LabelRule { category: "PHONE", kind: "phone", labels: PHONE_LABELS, colon_required: false },
    LabelRule { category: "EMAIL", kind: "email", labels: EMAIL_LABELS, colon_required: true },
    LabelRule { category: "ADDRESS", kind: "address", labels: ADDRESS_LABELS, colon_required: true },
    LabelRule { category: "PROFESSIONAL", kind: "name", labels: PROFESSIONAL_LABELS, colon_required: true },
    LabelRule { category: "PERSON", kind: "name", labels: PERSON_LABELS, colon_required: true },
    LabelRule { category: "PATIENT", kind: "name", labels: PATIENT_LABELS, colon_required: true },
];

pub const NUMBER_MARK: &str = r"(?:\s*(?:n[°º]|no\.|nro\.?|núm\.?|num\.?|#))?";

pub fn sep_required() -> String {
    // « - » también separa si la etiqueta abre la línea (como Python; ver `extract_labeled`)
    format!(r"{NUMBER_MARK}\s*(?:[:：=](?:\s*\|)?|\||(?<=[ \t])[-–](?=[ \t]))\s*")
}

pub fn sep_optional() -> String {
    format!(r"{NUMBER_MARK}\s*(?:[:：=#,](?:\s*\|)?|\||-\s|\s)\s*") // ",": OCR de ":"
}

/// Alternativas ordenadas de la más larga a la más corta (orden estable, como `sorted` de Python).
pub fn alternation(labels: &[&str]) -> String {
    let mut sorted: Vec<&str> = labels.to_vec();
    sorted.sort_by_key(|l| std::cmp::Reverse(l.chars().count()));
    sorted.join("|")
}

pub fn single_line(pattern: &str) -> String {
    pattern.replace(r"\s", r"[ \t]")
}

/// Minúsculas sin cambiar la longitud en bytes (para usar las posiciones sobre el original).
pub fn lower_same_length(text: &str) -> String {
    text.chars()
        .map(|c| {
            let mut lower = c.to_lowercase();
            match (lower.next(), lower.next()) {
                (Some(l), None) if l.len_utf8() == c.len_utf8() => l,
                _ => c,
            }
        })
        .collect()
}

/// Todas las reglas activas en una expresión: grupo `r{i}` por regla (prioridad por orden).
pub fn combined_rules(professionals: bool, addresses: bool) -> (Regex, Vec<LabelRule>) {
    let active: Vec<LabelRule> = LABEL_RULES
        .iter()
        .copied()
        .filter(|r| (professionals || r.category != "PROFESSIONAL") && (addresses || r.category != "ADDRESS"))
        .collect();
    let branches: Vec<String> = active
        .iter()
        .enumerate()
        .map(|(i, rule)| {
            let sep = if rule.colon_required { sep_required() } else { sep_optional() };
            format!(r"(?P<r{i}>(?:{})(?![\w]){sep})", alternation(rule.labels))
        })
        .collect();
    let pattern = format!(r"(?=[a-zà-þ])(?<![\w])(?:{})", branches.join("|"));
    (re(&single_line(&pattern)), active)
}

fn all_labels() -> Vec<&'static str> {
    [PATIENT_LABELS, PROFESSIONAL_LABELS, PERSON_LABELS, RECORD_LABELS, ID_LABELS_STRONG,
     ID_LABELS_WEAK, BIRTH_LABELS, PHONE_LABELS, ADDRESS_LABELS, EMAIL_LABELS, STOP_LABELS]
        .concat()
}

/// Corta el valor al comenzar otra etiqueta "Etiqueta:" o "Etiqueta=" en la misma línea.
pub static NEXT_LABEL_RE: LazyLock<Regex> = LazyLock::new(|| {
    re(&format!(r"(?i)(?<![\w])(?:{})(?![\w]){NUMBER_MARK}\s*[:：=]", alternation(&all_labels())))
});
pub static VALUE_STOP_RE: LazyLock<Regex> = LazyLock::new(|| re(r"\s{3,}|\t|\||;|\s+-\s+"));
/// Un resultado clínico tras el valor de un campo («… 2345 Na+=139», «Hb= 13.2», «SpO₂=98%», «Cl-=103»):
/// otro campo. UNA sola regla (revisión de Codex 2bd1f9e): nombre, «=» o «:» y número; el nombre está en
/// la lista clínica o lleva carga o subíndice. «Depto=503» o «CP=7500000» siguen en el domicilio (como Python).
pub static RESULT_RE: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?<![\w°º⁺₀-₉])(?P<name>[A-Za-z][A-Za-z0-9°º⁺+₀-₉⁰-⁹]{0,11}[\-−⁻]?)[ \t]*[=:][ \t]*[-+<>−]?\d")
});
static CHARGED_RE: LazyLock<Regex> = LazyLock::new(|| re(r"^[A-Za-z]{1,4}[0-9₀-₉]{0,2}(?:[+\-−⁺⁻]{1,2}|[₀-₉])$"));
pub const RESULT_NAMES: &[&str] = &[
    "hb", "hgb", "hto", "hct", "hcto", "gb", "gr", "leuc", "leucocitos", "plaq", "plaquetas", "vcm", "hcm",
    "chcm", "rdw", "pcr", "vhs", "na", "k", "cl", "ca", "mg", "p", "glu", "glic", "glicemia", "glucosa",
    "hgt", "bun", "urea", "cr", "crea", "creat", "creatinina", "ph", "pco2", "po2", "pao2", "paco2", "hco3",
    "be", "eb", "lactato", "lact", "sat", "sato2", "spo2", "sao2", "fio2", "etco2", "fc", "fr", "pa",
    "pas", "pad", "pam", "t", "temp", "tax", "peso", "talla", "imc", "inr", "tp", "ttpa", "tsh", "t3",
    "t4", "t4l", "ldl", "hdl", "tg", "col", "ct", "hba1c", "alb", "bt", "bd", "got", "gpt", "ast", "alt",
    "ggt", "fa", "ldh", "ck", "cpk", "trop", "tnt", "tni", "eva", "gcs", "glasgow", "diuresis",
];

/// «Tº» -> «t», «SpO₂» -> «spo2», «Na+» -> «na» (como Python).
pub fn result_name(name: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    name.chars()
        .filter(|c| !matches!(c, '°' | 'º' | '+' | '⁺' | '-' | '−' | '⁻'))
        .collect::<String>()
        .nfkd()
        .collect::<String>()
        .to_lowercase()
}

/// Comienzo del primer resultado clínico en `text` (como Python `clinical_result_start`).
pub fn clinical_result_start(text: &str) -> Option<usize> {
    let mut pos = 0;
    while let Some(caps) = RESULT_RE.captures_from_pos(text, pos).ok().flatten() {
        let m = caps.get(0).expect("match");
        let name = caps.name("name").expect("name").as_str();
        if RESULT_NAMES.contains(&result_name(name).as_str()) || CHARGED_RE.is_match(name).unwrap_or(false) {
            return Some(m.start());
        }
        pos = m.start() + text[m.start()..].chars().next().map_or(1, char::len_utf8);
    }
    None
}

// --------------------------------------------------------------------------- patrones

pub static ID_CANDIDATE_RE: LazyLock<Regex> =
    LazyLock::new(|| re(r"\d(?:[.\- /]?\d){5}|[A-Za-z]{3}\d{2}|\d[A-Za-z][A-Za-z0-9]\d|<"));
pub static IP_HINT_RE: LazyLock<Regex> = LazyLock::new(|| re(r"\d\.\d{1,3}\.\d"));

const MONTHS_ES: &str = "enero|febrero|marzo|abril|mayo|junio|julio|agosto|septiembre|setiembre|octubre|noviembre|diciembre";
const MONTHS_EN: &str = "january|february|march|april|may|june|july|august|september|october|november|december";
const MONTHS_ABBR: &str = "ene|feb|mar|abr|may|jun|jul|ago|sep|sept|set|oct|nov|dic|jan|apr|aug|dec";

pub static DATE_PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    vec![
        re(r"(?<![\d/.\-])\d{1,2}[/.\-]\d{1,2}[/.\-](?:\d{4}|\d{2})(?![\d/\-]|\.\d)"),
        re(r"(?<![\d/.\-])\d{4}[/\-]\d{1,2}[/\-]\d{1,2}(?![\d/\-])"),
        re(&format!(r"(?i)\b\d{{1,2}}\s+de\s+(?:{MONTHS_ES})(?:\s+(?:de|del)\s+\d{{4}})?\b")),
        re(&format!(r"(?i)\b(?:{MONTHS_ES})\s+(?:de|del)\s+\d{{4}}\b")),
        re(&format!(r"(?i)\b(?:{MONTHS_EN}|{MONTHS_ABBR})\.?\s+\d{{1,2}}(?:st|nd|rd|th)?,?\s+\d{{4}}\b")),
        re(&format!(
            r"(?i)\b\d{{1,2}}(?:st|nd|rd|th)?[\s\-/](?:{MONTHS_EN}|{MONTHS_ES}|{MONTHS_ABBR})\.?[\s\-/,]+\d{{2,4}}\b"
        )),
    ]
});

pub static EMAIL_RE: LazyLock<Regex> = LazyLock::new(|| re(r"(?<![\w.+-])[\w.+-]+@[\w-]+(?:\.[\w-]+)+"));
pub static URL_RE: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\b(?:https?://|www\.)[^\s<>\]\)\|]+"));
pub static IP_RE: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?<![\d.])(?:(?:25[0-5]|2[0-4]\d|1?\d?\d)\.){3}(?:25[0-5]|2[0-4]\d|1?\d?\d)(?!\d|\.\d)")
});

pub static ID_PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    vec![
        re(r"(?<![\w.])\d{1,2}\.\d{3}\.\d{3}\s?[-‐‑]\s?[\dkK](?![\w])"),
        re(r"(?<![\w.\-])\d{7,8}[-‐‑][\dkK](?![\w\-])"),
        re(r"(?<![\w-])\d{3}-\d{2}-\d{4}(?![\w-])"),
        re(r"(?<![\w])\d{8}-?[A-HJ-NP-TV-Z](?![\w])"),
        re(r"(?<![\w])[XYZ]-?\d{7}-?[A-Z](?![\w])"),
        re(r"(?<![\w])[A-Z][AEIOUX][A-Z]{2}\d{6}[HM][A-Z]{5}[A-Z\d]\d(?![\w])"),
    ]
});

// Celular chileno sin +, con el número local en un solo bloque.
pub static MOBILE_CL_RE: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?<![\w+.,-])56[ \t]+9[ \t]+[0-9]{8}(?!\w|[.,-]\d)"));

pub static PHONE_PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    vec![
        re(r"(?<![\w+])\+\d{1,3}[\s.\-]?(?:\(?\d{1,4}\)?[\s.\-]?){2,5}\d{2,4}(?![\w])"),
        re(r"(?<![\w])\(\d{3}\)\s?\d{3}[\-.\s]\d{4}(?![\w])"),
        // Fijo con código de área entre paréntesis y celular chileno sin prefijo (con espacios).
        re(r"(?<![\w])\(\d{1,3}\)[ \t]?\d{3,5}[\-. \t]\d{4}(?![\w])"),
        re(r"(?<![\w.,])9[ \t]\d{4}[ \t]\d{4}(?![\w.,])"),
        re(r"(?<![\w.\-])\d{3}[\-.]\d{3}[\-.]\d{4}(?![\w.\-])"),
    ]
});

// Tipo de vía (como Python `_STREET_ES`): los de siempre en cualquier caja salvo partícula + número; los
// agregados por MEDDOCAN train piden mayúscula o número.
const STREET_PARTICLE: &str = r"(?:de|del|la|las|los|el|y|do|da|dos|das)";
const STREET_OLD: &str = concat!(
    r"calle|c/\.?|avenida|av\.|avda\.?|pasaje|psje\.?|pje\.|carrera|cra\.?|",
    r"jir[oó]n|jr\.|diagonal|camino|paseo|transversal|villa|poblaci[oó]n"
);
const STREET_NEW: &str = r"carrer|avinguda|passeig|plaza|pza\.|carretera|ctra\.|glorieta|traves[ií]a|r[úu]a|rambla";

/// Fecha como nombre de calle («Calle de 9 de Julio 4532»), como Python `_STREET_DATE`.
macro_rules! street_month {
    () => {
        r"(?:enero|febrero|marzo|abril|mayo|junio|julio|agosto|septiembre|setiembre|octubre|noviembre|diciembre)(?![\w])"
    };
}
const STREET_DATE: &str = concat!(r"\d{1,2}\s+de\s+", street_month!());

fn street_es() -> String {
    format!(
        r"(?:{STREET_OLD})(?=\s+(?!(?:{STREET_PARTICLE}\s+)+(?!{STREET_DATE})\d))|(?:{STREET_NEW})(?=\s+(?:\d|(?:{STREET_PARTICLE}\s+)*(?-i:[{UPPER}]|d[´'’])))"
    )
}

// Numeración, piso y puerta (como Python `_HOUSE_NUMBER` y `_FLOOR_DOOR`).
const HOUSE_NUMBER: &str = concat!(r"(?:\d{1,5}(?![0-9])(?!\s+de\s+", street_month!(), r")(?:\s*-\s*(?:\d{1,5}|[A-Za-z]))?|s/n)");
const FLOOR_DOOR: &str = concat!(
    r"(?:(?:,\s*|\s+)\d{1,2}\s*[ºª°]?\s*(?:(?-i:[A-Z])(?![\w])(?![ \t]+(?:de|del|por|cada|x)(?![\w]))",
    r"|(?:izq(?:da|uierda)?\.?|dcha\.?|der(?:echa)?\.?)(?![\w]))",
    r"|(?<=\d)(?-i:[A-Z])(?![\w])(?![ \t]+(?:de|del|por|cada|x)(?![\w]))",
    r"|\s*[-,]?\s*(?:depto\.?|dpto\.?|apto\.?|of\.?|casa)\s*\w+)"
);

pub static ADDRESS_PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    let l = letter();
    let street = street_es();
    vec![
        re(&format!(
            r"(?i)(?<![\w])(?:{street})\s+[{l}0-9][{l}0-9.'’´\- ]{{1,45}}?\s*,?\s*(?:n[°º]\.?\s*|#\s*|no\.?\s*)?{HOUSE_NUMBER}(?:{FLOOR_DOOR})?(?![\w])"
        )),
        re(&format!(
            r"(?<![\w])\d{{1,5}}\s+(?:[{UPPER}][{LOWER}]+\s+){{1,3}}(?:Street|St\.|Avenue|Ave\.?|Road|Rd\.|Boulevard|Blvd\.?|Lane|Ln\.|Drive|Court|Ct\.|Way|Place|Pl\.)(?:,?\s+(?:Apt|Suite|Unit)\.?\s*#?\w+)?"
        )),
    ]
});

fn name_piece() -> String {
    format!("[{UPPER}][{}'’\\-]+", letter())
}
const PARTICLE: &str = "(?:de|del|la|las|los|van|von|da|di)";

pub fn name_seq() -> String {
    let p = name_piece();
    format!(r"{p}(?:[ \t]+(?:{PARTICLE}[ \t]+)?(?:{p}|[{UPPER}]\.)){{0,4}}")
}

fn pro_name() -> String {
    format!(r"(?:[{UPPER}]\.[ \t]*){{0,2}}{}", name_seq())
}

fn name_seq_2() -> String {
    let p = name_piece();
    format!(r"{p}(?:[ \t]+(?:{PARTICLE}[ \t]+)?(?:{p}|[{UPPER}]\.)){{1,4}}")
}

/// Primera letra en mayúscula o minúscula: "enfermera" -> "[Ee]nfermera".
fn cap(word: &str) -> String {
    let mut chars = word.chars();
    let first = chars.next().unwrap();
    format!("[{}{first}]{}", first.to_uppercase(), chars.as_str())
}

fn roles() -> String {
    [
        cap(r"enfermer[oa]") + r"(?:[ \t]+[Uu]niversitari[oa])?",
        cap(r"kinesi[oó]log[oa]"),
        cap("nutricionista"),
        cap(r"matr[oó]na?"),
        cap(r"psic[oó]log[oa]"),
        cap(r"fonoaudi[oó]log[oa]"),
        cap("terapeuta") + r"(?:[ \t]+[Oo]cupacional)?",
        cap(r"tecn[oó]log[oa]") + r"[ \t]+[Mm][ée]dic[oa]",
        cap(r"intern[oa]"),
        cap(r"becad[oa]"),
        cap("residente"),
        cap(r"odont[oó]log[oa]"),
        cap(r"anestesi[oó]log[oa]"),
        cap(r"cirujan[oa]") + r"(?:[ \t]+[Dd]entista)?",
        cap("nurse"),
        r"[Mm][ée]dic[oa](?:[ \t]+(?:[Tt]ratante|[Cc]irujan[oa]|[Rr]esidente|[Ii]nternista|[Dd]e[ \t]+[Tt]urno))?".to_string(),
    ]
    .join("|")
}

pub static PROFESSIONAL_PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    let pro = pro_name();
    vec![
        re(&format!(
            r"(?<![\w])(?:Dr\(a\)|Dr|Dra|DR|DRA|Dres|Prof|PROF|Lic|Enf|Klgo|Klga|E\.U|T\.M|Q\.F|Mg|Ps|Nut)\.[ \t]*(?P<name>{pro})"
        )),
        re(&format!(
            r"(?<![\w])(?:Doctora?|DOCTORA?|Dr|Dra|DR|DRA|EU|TENS|TM|QF|Klgo|Klga|Enf|Nut)[ \t]+(?P<name>{pro})"
        )),
        re(&format!(
            r"(?P<name>{}),?[ \t]+(?:MD|M\.D\.|DO|D\.O\.|RN|NP|PA-C|PhD|DDS|FACP|FACS)(?![\w])",
            name_seq()
        )),
        re(&format!(r"(?<![\w])(?:{})[ \t]+(?P<name>{})", roles(), name_seq_2())),
    ]
});

const ROLE_WORDS: &str = r"m[ée]dic[oa]|enfermer[oa]|kinesi[oó]log[oa]|nutricionista|matr[oó]na?|psic[oó]log[oa]|fonoaudi[oó]log[oa]|terapeuta|tecn[oó]log[oa]|intern[oa]|becad[oa]|residente|odont[oó]log[oa]|cirujan[oa]|anestesi[oó]log[oa]|tens|t[ée]cnico|qu[ií]mic[oa]|nurse|physician|surgeon";

pub static PROFESSION_LINE_RE: LazyLock<Regex> = LazyLock::new(|| {
    re(&format!(
        r"^[ \t]*(?i:{ROLE_WORDS})(?:[ \t]*[-–,/]?[ \t]+(?:[{UPPER}][{}.]*|de|en|y|del|la)){{0,5}}[ \t.]*$",
        letter()
    ))
});

fn context_words() -> String {
    [
        cap("paciente"), cap("patient"), cap(r"deriv(?:o|a|amos)[ \t]+a"),
        cap(r"hij[oa]"), cap(r"espos[oa]"), cap("madre"), cap("padre"), cap(r"herman[oa]"),
        cap("pareja"), cap(r"c[óo]nyuge"), cap(r"niet[oa]"), cap(r"sobrin[oa]"), cap(r"tutora?"),
        cap(r"apoderad[oa]"), cap(r"cuidador(?:a)?"), cap("daughter"), cap("wife"), cap("husband"),
        cap("mother"), cap("father"), cap("sister"), cap("brother"),
    ]
    .join("|")
}

const ID_WORDS: &str = r"R[Uu][TtNn]|R\.U\.T\.?|R\.U\.N\.?|DNI|CURP|NIE|SSN|C\.I\.|C[ée]dula";

/// Contexto fuerte de una persona que no es el profesional (`PERSON_CONTEXT_RE` de Python): tras
/// él, el detector toma el nombre aunque esté en minúscula o no sea conocido.
/// Listado de camas («Cama 1: Diaz Cortes, Sebastian | J18.9»): como Python `BED_ROSTER_RE`.
pub static BED_ROSTER_RE: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?im)^[ \t]*(?:[-*•][ \t]*)?(?:cama|box|camilla)[ \t]*(?:n[°º]?\.?[ \t]*)?\d{1,3}[a-z]?[ \t]*[:.)\-–][ \t]*")
});
/// Fin del campo de un listado de camas: el documento («, RUT …») o una frase nueva («. Dg:»).
pub static BED_FIELD_END_RE: LazyLock<Regex> =
    LazyLock::new(|| re(&format!(r"[ \t]*[,.(\-–]?[ \t]*(?:{ID_WORDS})(?![\w])|\.[ \t]+\S")));

pub static PERSON_CONTEXT_RE: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r"(?<![\w])(?i:",
        r"hij[oa]s?|espos[oa]|madre|padre|herman[oa]|pareja|c[óo]nyuge|niet[oa]|sobrin[oa]|abuel[oa]",
        r"|t[íi][oa]|prim[oa]|suegr[oa]|yerno|nuera|tutor(?:a)?(?:[ \t]+legal)?|apoderad[oa]",
        r"|cuidador(?:a)?(?:[ \t]+principal)?|familiar(?:[ \t]+responsable)?",
        r"|acompa[ñn]ad[oa][ \t]+(?:por|de)|en[ \t]+compa[ñn][íi]a[ \t]+de|se[ \t]+informa[ \t]+a",
        r"|se[ \t]+conversa[ \t]+con|se[ \t]+explica[ \t]+a|responsable(?:[ \t]+(?:del?|de[ \t]+la)[ \t]+paciente|[ \t]+legal)?",
        r"|contacto[ \t]+de[ \t]+emergencia|representante(?:[ \t]+legal)?|identificad[oa][ \t]+como",
        r"|derivad[oa][ \t]+por|a[ \t]+cargo[ \t]+de",
        r")(?![\w])"
    ))
});

/// Palabras entre el contexto y el nombre (las mismas de `rules.py`; lo comprueba un test).
pub const PERSON_CONTEXT_LEAD: &str = "su sus el la los las al a un una mi del de como por con sr sra srta don dona senor senora hijo hija hijos hijas esposo esposa madre padre hermano hermana pareja conyuge nieto nieta sobrino sobrina abuelo abuela tio tia primo prima suegro suegra yerno nuera tutor tutora legal apoderado apoderada cuidador cuidadora principal familiar responsable paciente representante contacto emergencia";

/// Fin del nombre tras un contexto de persona (las mismas de `rules.py`).
pub const PERSON_CONTEXT_STOP: &str = "a al con de del el en es esta este fue ha la las le lo los para pero por que quien quienes se sin su sus un una y o e u ni sobre durante desde hasta segun tras ante bajo hacia mediante porque cuando donde como cual ya no si tambien mas muy bien mal hoy ayer manana luego antes despues refiere refieren refirio presenta presento acude acudio acompana acompano trae indica senala comenta relata viene llega consulta informa solicita firma autoriza niega tiene tuvo estuvo esta estan era son murio fallecio fallecido fallecida fallece vivo viva vive sano sana sanos sanas menor mayor adulto adulta joven edad anos meses dias telefono telefonico fono celular numero correo domicilio direccion personal equipo turno ambos ambas otro otra otros otras mismo misma actual actualmente previo previa conocido conocida materno materna paterno paterna informado informada notificado notificada contactado contactada presente ausente disponible acompanante quien cuyo cuya algun alguna ningun ninguna todo toda todos todas cada varios varias";

pub static PERSON_PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    let seq = name_seq();
    vec![
        re(&format!(r"(?<![\w])(?:Sr|Sra|Srta|Sres|Mr|Mrs|Ms|Mx)\.?[ \t]+(?P<name>{seq})")),
        re(&format!(r"(?<![\w])(?:Don|Doña|Miss|Señora?)[ \t]+(?P<name>{seq})")),
        re(&format!(
            r"(?<![\w])(?:[Pp]aciente\s+de\s+nombre|[Pp]atient\s+named|[Ss]e\s+llama|[Ll]lamad[oa])[ \t]+(?P<name>{seq})"
        )),
    ]
});

/// Sujeto de la oración con un verbo clínico (como Python): el detector descarta la coincidencia si alguna
/// palabra es clínica.
/// Dígito que el OCR confunde con letra dentro de un nombre (como Python `OCR_DIGIT_RE`).
pub static OCR_DIGIT_RE: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"(?<=[{}])[0158](?![0-9])", letter())));

fn ocr_name_seq_2() -> String {
    let l = letter();
    let p = format!(r"[{UPPER}](?:[{l}'’\-]|(?<=[{l}])[0158](?![0-9]))+");
    format!(r"{p}(?:[ \t]+(?:{PARTICLE}[ \t]+)?(?:{p}|[{UPPER}]\.)){{1,4}}")
}

pub static SUBJECT_PERSON_RE: LazyLock<Regex> = LazyLock::new(|| {
    re(&format!(
        concat!(
            r"(?m)(?:^|(?<=[.!?:;])[ \t]+)(?P<name>{})[ \t]+(?:no[ \t]+)?",
            r"(?:presenta|refiere|niega|acude|consulta|ingresa|evoluciona|cursa|relata|tolera|mantiene|requiere|recibe",
            r"|permanece|se[ \t]+encuentra|se[ \t]+mantiene)(?![\w])"
        ),
        ocr_name_seq_2()
    ))
});

pub static CONTEXT_PERSON_PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    let seq2 = name_seq_2();
    vec![
        // Sin etiqueta: tras «paciente», una derivación o un parentesco, o antes de un RUT/DNI.
        re(&format!(r"(?<![\w])(?:{})(?:[ \t]+|[ \t]*\n[ \t]*)(?P<name>{seq2})", context_words())),
        re(&format!(r"(?<![\w])(?P<name>{seq2})[ \t]*[,.(\-–]?[ \t]*(?:{ID_WORDS})(?![\w])")),
    ]
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_patterns_compile() {
        LazyLock::force(&NAME_TOKEN_RE);
        LazyLock::force(&NEXT_LABEL_RE);
        LazyLock::force(&DATE_PATTERNS);
        LazyLock::force(&ID_PATTERNS);
        LazyLock::force(&PHONE_PATTERNS);
        LazyLock::force(&ADDRESS_PATTERNS);
        LazyLock::force(&PROFESSIONAL_PATTERNS);
        LazyLock::force(&PROFESSION_LINE_RE);
        LazyLock::force(&PERSON_PATTERNS);
        LazyLock::force(&CONTEXT_PERSON_PATTERNS);
        LazyLock::force(&SUBJECT_PERSON_RE);
        LazyLock::force(&OCR_DIGIT_RE);
        LazyLock::force(&PERSON_CONTEXT_RE);
        LazyLock::force(&RESULT_RE);
        LazyLock::force(&EMAIL_RE);
        LazyLock::force(&URL_RE);
        LazyLock::force(&IP_RE);
        for p in [true, false] {
            for a in [true, false] {
                combined_rules(p, a);
            }
        }
    }

    #[test]
    fn same_length_lowering() {
        let s = "RUT: ÁÉÍ Ñandú İstanbul";
        assert_eq!(lower_same_length(s).len(), s.len());
        assert!(lower_same_length(s).starts_with("rut: áéí ñandú"));
    }

    #[test]
    fn next_label_and_dates() {
        let text = "Nombre: Ana Pérez RUT: 1-9";
        let found: Vec<usize> = NEXT_LABEL_RE.find_iter(text).map(|m| m.unwrap().start()).collect();
        assert_eq!(found, vec![0, 19]); // bytes: "é" ocupa 2
        let eq_text = "Nombre= Ana Pérez Edad= 40";
        let eq_found: Vec<usize> = NEXT_LABEL_RE.find_iter(eq_text).map(|m| m.unwrap().start()).collect();
        assert_eq!(eq_found, vec![0, 19]);
        let (re_eq, _) = combined_rules(false, true);
        assert!(re_eq.is_match("fecha de nacimiento= 21/08/1985").unwrap());
        assert!(re_eq.is_match("nombre = paula").unwrap());
        assert!(!re_eq.is_match("ph = 7.35").unwrap());
        assert!(DATE_PATTERNS[0].is_match("nació el 01/02/1970.").unwrap());
        assert!(DATE_PATTERNS[2].is_match("12 de Marzo de 2020").unwrap());
    }
}
