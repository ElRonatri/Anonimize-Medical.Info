//! Segundo detector de privacidad, independiente del motor principal (port de
//! `backend/anonymizer/guard.py`; misma lógica, mismas reglas y mismas posiciones).
//!
//! No usa las entidades, diccionarios ni regex del detector: revisa el resultado (y, si se le da,
//! el original) con reglas propias. Un hallazgo nunca lleva el valor; sus posiciones son en
//! caracteres (como Python) para resaltar localmente. Ante un error, `scan` devuelve un hallazgo
//! crítico `guard_error`: ante la duda, bloquear.

use crate::normalize::strip_accents;
use crate::rx::fancy;
use fancy_regex::Regex;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::LazyLock;

pub const CRITICAL: &str = "critical";
pub const REVIEW: &str = "review";

const UP: &str = "A-ZÁÉÍÓÚÑÜÀÈÌÒÙÂÊÎÔÛÄËÏÖÇÃÅÆÐÕØÝÞĀĂĄĆĈĊČĎĐĒĔĖĘĚĜĞĠĢĤĦĨĪĬĮİĲĴĶĹĻĽĿŁŃŅŇŊŌŎŐŒŔŖŘŚŜŞŠŢŤŦŨŪŬŮŰŲŴŶŸŹŻŽƠƯȘȚẠẢẤẦẨẪẬẮẰẲẴẶẸẺẼẾỀỂỄỆỈỊỌỎỐỒỔỖỘỚỜỞỠỢỤỦỨỪỬỮỰỲỴỶỸ";
const LO: &str = "a-záéíóúñüàèìòùâêîôûäëïöçßãåæðõøýþÿāăąćĉċčďđēĕėęěĝğġģĥħĩīĭįıĳĵķĸĺļľŀłńņňŉŋōŏőœŕŗřśŝşšţťŧũūŭůűųŵŷźżžſơưșțạảấầẩẫậắằẳẵặẹẻẽếềểễệỉịọỏốồổỗộớờởỡợụủứừửữựỳỵỷỹ";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub category: &'static str,
    pub rule: String,
    pub severity: &'static str,
    /// Posición en caracteres en el texto revisado (nunca se registra).
    pub start: usize,
    pub end: usize,
    pub page: Option<u32>,
    pub r#where: String,
}

impl Finding {
    pub fn public(&self) -> Value {
        json!({"category": self.category, "rule": self.rule, "severity": self.severity, "start": self.start,
               "end": self.end, "page": self.page, "where": self.r#where})
    }
}

fn plain(s: &str) -> String {
    strip_accents(s).to_lowercase()
}

fn ndigits(s: &str) -> usize {
    s.chars().filter(char::is_ascii_digit).count()
}

fn rx(p: &str) -> Regex {
    fancy(p).expect("regex del verificador")
}

static COMMON: LazyLock<HashSet<String>> = LazyLock::new(|| {
    "a al ante bajo con contra de del desde durante en entre hacia hasta mediante para por segun sin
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
recibe queda permanece describe encuentra presento refirio consulto"
        .split_whitespace()
        .map(plain)
        .collect()
});

/// Primera palabra de un término clínico o de una institución: la secuencia no es una persona.
static TERM_HEADS: LazyLock<HashSet<String>> = LazyLock::new(|| {
    "hospital clínica centro servicio cesfam cecosf sapu consultorio policlínico universidad unidad
departamento instituto fundación síndrome enfermedad signo maniobra escala test prueba bloqueo
reflejo fenómeno ley técnica método criterios clasificación índice score puntaje tumor linfoma"
        .split_whitespace()
        .map(plain)
        .collect()
});

static GENERIC_NAME_WORDS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    "documento documentos anonimizado anonimizada anonimo todo junto agrupado copia final nuevo nueva
resultado resultados informe archivo export exportado salida pdf txt md json docx version
noche dia tarde manana lab results report notes receta borrador revisado"
        .split_whitespace()
        .collect()
});

static PLACEHOLDER_RE: LazyLock<Regex> = LazyLock::new(|| rx(r"\[[A-ZÁÉÍÓÚÑ_]+(?:_\d+)?\]|█+"));
static PLACEHOLDER_FULL_RE: LazyLock<Regex> =
    LazyLock::new(|| rx(r"^(?:\[[A-ZÁÉÍÓÚÑ_]+(?:_\d+)?\]|█+)$"));
static PAGE_RE: LazyLock<Regex> =
    LazyLock::new(|| rx(r"(?im)^(?:-{3}\s*)?[*=\s]*(?:P[áa]gina|Page)\s+(\d+)\b"));

static PERSON_CONTEXT_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(concat!(
        r"(?<![\w])(?i:su[ \t]+)?(?i:madre|padre|hij[oa]|espos[oa]|herman[oa]|abuel[oa]|t[ií][oa]|niet[oa]",
        r"|sobrin[oa]|pareja|c[oó]nyuge|tutor[a]?|apoderad[oa]|cuidador[a]?|familiar|acompa[ñn]ante",
        r"|acompa[ñn]ad[oa][ \t]+por|contacto[ \t]+de[ \t]+emergencia|representante[ \t]+legal",
        r"|identificad[oa][ \t]+como|derivad[oa][ \t]+por|deriv[oa][ \t]+a|se[ \t]+llama|llamad[oa]",
        r"|nombre[ \t]+del[ \t]+paciente)(?![\w])[ \t]*[:,]?[ \t]*"
    ))
});
static WORD_RE: LazyLock<Regex> = LazyLock::new(|| rx(&format!(r"[{UP}{LO}][{UP}{LO}'’\-]*")));
static WORD_FULL_RE: LazyLock<Regex> =
    LazyLock::new(|| rx(&format!(r"^[{UP}{LO}][{UP}{LO}'’\-]*$")));

const LABELS: &[(&str, &str)] = &[
    (
        r"nombre(?:s)?(?:[ \t]+(?:del[ \t]+)?paciente|[ \t]+completo)?|paciente|apellidos?|patient(?:[ \t]+name)?|name",
        "NAME",
    ),
    (
        r"r\.?[ \t]?u\.?[ \t]?[tn]\.?|c[ée]dula|c\.?[ \t]?i\.?|dni|documento(?:[ \t]+de[ \t]+identidad)?|pasaporte|passport|ssn|id(?:entificaci[oó]n)?",
        "ID",
    ),
    (r"direcci[oó]n|domicilio|address|calle", "ADDRESS"),
    (
        r"tel[ée]fono|tel\.?|fono|celular|m[oó]vil|phone|contacto[ \t]+telef[oó]nico",
        "PHONE",
    ),
    (r"correo(?:[ \t]+electr[oó]nico)?|e-?mail|mail", "EMAIL"),
    (
        r"fecha[ \t]+de[ \t]+nacimiento|f\.?[ \t]?nac\.?|nacimiento|date[ \t]+of[ \t]+birth|dob|nacid[oa][ \t]+el",
        "BIRTHDATE",
    ),
    (
        r"ficha(?:[ \t]+cl[ií]nica)?|historia[ \t]+cl[ií]nica|n[°º]?[ \t]*(?:de[ \t]+)?(?:ficha|historia)|h\.?c\.?|mrn|n[°º][ \t]*(?:de[ \t]+)?paciente|registro|episodio|n[°º][ \t]*(?:de[ \t]+)?atenci[oó]n|folio",
        "RECORD",
    ),
    (
        r"contacto(?:[ \t]+de[ \t]+emergencia)?|madre|padre|tutor[a]?|apoderad[oa]|representante(?:[ \t]+legal)?|acompa[ñn]ante|cuidador[a]?(?:[ \t]+principal)?|familiar(?:[ \t]+responsable)?",
        "NAME",
    ),
];

static LABEL_RE: LazyLock<Regex> = LazyLock::new(|| {
    let alts: Vec<String> = LABELS.iter().map(|(p, _)| format!("(?:{p})")).collect();
    rx(&format!(
        // «paciente - valentina vasquez»: el guion con espacios también separa (como Python)
        r"(?im)(?:^|(?<=[\s|*]))(?P<label>{})(?:\*\*|__)?(?:[ \t]*[:=#]|[ \t]+[-–](?=[ \t]))(?:\*\*|__)?[ \t]*(?P<value>[^\n|]{{1,120}})",
        alts.join("|")
    ))
});
static LABEL_CATS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    LABELS
        .iter()
        .map(|(p, c)| (rx(&format!(r"(?i)^(?:{p})$")), *c))
        .collect()
});
static VALUE_SPLIT_RE: LazyLock<Regex> =
    LazyLock::new(|| rx(r"[ \t]{3,}|\t|[ \t]+[·•;*:|][ \t]+|[ \t]+-[ \t]+(?=[\w ]{1,30}:)|\*\*"));
static PLACEHOLDER_START_RE: LazyLock<Regex> =
    LazyLock::new(|| rx(r"^(?:\[[A-ZÁÉÍÓÚÑ_]+(?:_\d+)?\]|█+)"));
/// Campo siguiente: una etiqueta conocida o la palabra justo antes de «:» (como Python).
static NEXT_FIELD_RE: LazyLock<Regex> = LazyLock::new(|| {
    let alts: Vec<String> = LABELS.iter().map(|(p, _)| format!("(?:{p})")).collect();
    rx(&format!(r"(?i)(?<=[ \t])(?:{}|[\w.]{{2,25}})[ \t]*:", alts.join("|")))
});
static WORDCHAR_RE: LazyLock<Regex> = LazyLock::new(|| rx(r"[\w]"));
static EMPTY_VALUE_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(concat!(
        r"(?i)^(?:[-–—_.*/\s]*|no[ \t]+(?:aplica|informad[oa]|registra|refiere|tiene)|sin[ \t]+datos?|n/?a|ninguno",
        r"|desconocid[oa]|no|s/i|s\.i\.)[\s.,;]*$"
    ))
});

static EMAIL_RE: LazyLock<Regex> =
    LazyLock::new(|| rx(r"(?<![\w.+-])[\w.+-]+@[\w-]+(?:\.[\w-]+)+"));
static EMAIL_OCR_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(
        r"(?i)(?<![\w.])[a-z0-9][\w.]*[ \t]?(?:@|\(at\)|\[at\])[ \t]?[\w-]+(?:[ \t]?\.[ \t]?[a-z]{2,6})+",
    )
});
static DIGITS_RE: LazyLock<Regex> =
    LazyLock::new(|| rx(r"(?<![\w.,/(])(?:\+|\()?\d[\d \t.\-()]{5,22}[\dkK](?![\w])"));
static RANGE_FULL_RE: LazyLock<Regex> =
    LazyLock::new(|| rx(r"^\d{1,3}(?:[.,]\d{1,3})*[ \t]*[-–][ \t]*\d{1,3}(?:[.,]\d{1,3})*$"));
const DATE: &str =
    r"(?<!\d)(?:\d{1,2}[/.\-]\d{1,2}[/.\-](?:19|20)\d{2}|(?:19|20)\d{2}-\d{2}-\d{2})(?!\d)";
static DATE_RE: LazyLock<Regex> = LazyLock::new(|| rx(DATE));
static DATE_FULL_RE: LazyLock<Regex> = LazyLock::new(|| rx(&format!("^(?:{DATE})$")));
static RUT_LIKE_RE: LazyLock<Regex> =
    LazyLock::new(|| rx(r"^\d{1,2}\.?\d{3}\.?\d{3}[ \t]?-?[ \t]?[\dkK]$"));
static RUT_LABEL_BEFORE_RE: LazyLock<Regex> =
    LazyLock::new(|| rx(r"r\W?u\W?[tn]|c[ée]dula|run|aut|rol"));
static PHONE_SHAPE_RE: LazyLock<Regex> = LazyLock::new(|| rx(r"^\(?\d{1,3}\)?[ \t.\-]\d"));
static PHONE_BEFORE_RE: LazyLock<Regex> =
    LazyLock::new(|| rx(r"tel|fono|cel|m[oó]vil|phone|whatsapp|contact"));
static DECIMAL_END_RE: LazyLock<Regex> = LazyLock::new(|| rx(r"[.,]\d{1,2}$"));
static UNIT_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(
        r"(?i)^[ \t]*(?:%|x[ \t]*10|/|mg|g\b|kg|ml|l\b|ug|mcg|ui|u/|mm|cm|meq|mmol|lpm|rpm|copias|años)",
    )
});
static CAP_SEQ_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(&format!(
        r"(?<![\w\[])[{UP}][{LO}'’\-]+(?:[ \t]+(?:de|del|la|los|las|y|van|von)?[ \t]*[{UP}][{LO}'’\-]+){{1,3}}"
    ))
});
static PRO_BEFORE_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(
        r"(?i)(?:dr|dra|doctor|doctora|enfermer[oa]|matr[oó]n[a]?|kinesi[oó]log[oa]|tm|m[ée]dico(?:[ \t]+tratante)?|residente|interno|tecn[oó]log[oa])\.?[ \t:]*$",
    )
});
static PRO_NAME_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(&format!(
        r"(?i:dr|dra|doctor|doctora|enfermer[oa]|matr[oó]n[a]?|kinesi[oó]log[oa]|m[ée]dico(?:[ \t]+tratante)?|residente|tecn[oó]log[oa])\.?[ \t:]+(?:[{UP}]\.[ \t]*)?[{UP}][{LO}'’\-]+(?:[ \t]+(?:de[ \t]+|del[ \t]+)?[{UP}][{LO}'’\-]+){{0,3}}"
    ))
});
static HONORIFIC_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(&format!(
        r"(?<![\w])(?:Sr|Sra|Srta|Don|Doña|Mr|Mrs|Ms)\.?[ \t]+(?P<name>[{UP}][{LO}'’\-]+(?:[ \t]+[{UP}][{LO}'’\-]+){{0,3}})"
    ))
});
/// Resto de un nombre entre un marcador de persona y un identificador (como Python).
static MARKER_RESIDUE_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(&format!(
        r"\[(?:PACIENTE|PERSONA|PROFESIONAL|PATIENT|PERSON|PROVIDER)_\d+\][ \t]*(?P<name>[{UP}][{LO}'’\-]+(?:[ \t]+[{UP}][{LO}'’\-]+){{0,2}})[ \t]*[·•|,;:.\-–—]*[ \t]*(?=(?:R\.?U\.?[TN]|C\.?I|C[ée]dula|DNI|Ficha|\[(?:RUN|RUT|ID|DNI|CI|FICHA|NHC))(?![{LO}]))"
    ))
});
static ID_AFTER_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(
        r"(?i)^[ \t]*[,.(\-–]?[ \t]*(?:r\.?[ \t]?u\.?[ \t]?[tn]\b|c[ée]dula|c\.i\.|dni|\d{1,2}\.?\d{3}\.?\d{3}-?[\dkK])",
    )
});
static PATIENT_BEFORE_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(r"(?i)(?:\b(?:la|el|al|del)[ \t]+paciente|\bsr\.?|\bsra\.?|\bdon|\bdoña)(?:[ \t]+|[ \t]*\n[ \t]*)\z")
});

// Revisión de Claude sobre f4e6f21: un error de una regla (p. ej., límite de retrocesos) no puede
// contar como «sin coincidencia». Se convierte en un pánico que `scan` captura y entrega como
// `guard_error` crítico: ante la duda, bloquear (Python no tiene ese límite). El mensaje no lleva texto.
const REGEX_FAILED: &str = "guard: regla no evaluada";

fn ok<T>(r: Result<T, fancy_regex::Error>) -> T {
    r.unwrap_or_else(|_| panic!("{REGEX_FAILED}"))
}

fn is_match(re: &Regex, s: &str) -> bool {
    ok(re.is_match(s))
}

fn find_all<'r, 't>(re: &'r Regex, s: &'t str) -> impl Iterator<Item = fancy_regex::Match<'t>> + use<'r, 't> {
    re.find_iter(s).map(ok)
}

fn captures_all<'r, 't>(re: &'r Regex, s: &'t str) -> impl Iterator<Item = fancy_regex::Captures<'t>> + use<'r, 't> {
    re.captures_iter(s).map(ok)
}

fn rut_ok(digits: &str) -> bool {
    let chars: Vec<char> = digits.chars().collect();
    let Some((&dv, body)) = chars.split_last() else {
        return false;
    };
    if body.is_empty()
        || !body.iter().all(char::is_ascii_digit)
        || !(6..=8).contains(&body.len())
        || body[0] == '0'
    {
        return false;
    }
    let (mut total, mut factor) = (0u32, 2u32);
    for d in body.iter().rev() {
        total += d.to_digit(10).unwrap_or(0) * factor;
        factor = if factor == 7 { 2 } else { factor + 1 };
    }
    let expected = match 11 - total % 11 {
        11 => '0',
        10 => 'K',
        r => char::from_digit(r, 10).unwrap_or('?'),
    };
    dv.to_ascii_uppercase() == expected
}

/// Índices de byte ↔ carácter de un texto.
struct Text<'a> {
    s: &'a str,
    /// byte de inicio de cada carácter, más `len` al final.
    bytes: Vec<usize>,
}

impl<'a> Text<'a> {
    fn new(s: &'a str) -> Self {
        let mut bytes: Vec<usize> = s.char_indices().map(|(i, _)| i).collect();
        bytes.push(s.len());
        Text { s, bytes }
    }
    fn ch(&self, byte: usize) -> usize {
        self.bytes.partition_point(|&b| b < byte)
    }
    fn byte(&self, ch: usize) -> usize {
        self.bytes[ch.min(self.bytes.len() - 1)]
    }
    /// `s[a:b]` en caracteres, como Python.
    fn slice(&self, a: usize, b: usize) -> &'a str {
        &self.s[self.byte(a)..self.byte(b.max(a))]
    }
}

struct Collector<'a> {
    t: &'a Text<'a>,
    findings: Vec<Finding>,
    taken: Vec<(usize, usize)>,
}

impl<'a> Collector<'a> {
    fn new(t: &'a Text<'a>) -> Self {
        Collector {
            t,
            findings: vec![],
            taken: vec![],
        }
    }

    /// `start`/`end` en caracteres.
    fn add(
        &mut self,
        category: &'static str,
        rule: &str,
        severity: &'static str,
        start: usize,
        end: usize,
    ) {
        if self
            .taken
            .iter()
            .any(|&(a, b)| (a <= start && start < b) || (a < end && end <= b))
        {
            return;
        }
        self.taken.push((start, end));
        let page = page_of(self.t, start);
        self.findings.push(Finding {
            category,
            rule: rule.into(),
            severity,
            start,
            end,
            page,
            r#where: "text".into(),
        });
    }
}

fn page_of(t: &Text, pos: usize) -> Option<u32> {
    let head = t.slice(0, pos + 1);
    captures_all(&PAGE_RE, head)
        .filter_map(|c| c.get(1).and_then(|m| m.as_str().parse().ok()))
        .last()
}

fn labeled(c: &mut Collector, t: &Text) {
    for caps in captures_all(&LABEL_RE, t.s) {
        let (Some(lm), Some(vm)) = (caps.name("label"), caps.name("value")) else {
            continue;
        };
        let sep = t.s[lm.end()..vm.start()].trim_matches(|c| matches!(c, ' ' | '\t' | '*' | '_'));
        let line_start = t.s[..caps.get(0).unwrap().start()].rfind('\n').map_or(0, |i| i + 1);
        let before = t.s[line_start..caps.get(0).unwrap().start()]
            .trim_matches(|c| matches!(c, ' ' | '\t' | '*' | '#' | '>' | '-' | '•'));
        if matches!(sep, "-" | "–") && !before.is_empty() {
            continue; // con guion, sólo una etiqueta al comienzo de la línea (como Python)
        }
        let label = lm.as_str().split_whitespace().collect::<Vec<_>>().join(" ");
        let mut value = vm.as_str();
        if let Some(m) = ok(VALUE_SPLIT_RE.find(value)) {
            value = &value[..m.start()];
        }
        if is_match(&PLACEHOLDER_START_RE, value.trim_start()) {
            if LABEL_CATS.iter().any(|(re, cat)| *cat == "NAME" && is_match(re, &label)) {
                name_below(c, t, vm.start(), &label); // «Nombre: [X]» + «Rojas, Diego»
            }
            let address = LABEL_CATS.iter().any(|(re, cat)| *cat == "ADDRESS" && is_match(re, &label));
            if address {
                // «[DIRECCION_1]    Interior=403»: el resto de la misma línea (revisión de Codex 8bb6657)
                address_same_line(c, t, vm.start(), &label);
            }
            if address && ndigits(&PLACEHOLDER_RE.replace_all(value, "")) == 0 {
                address_continuation(c, t, vm.end(), &label); // «[DIRECCION_1]» + resto abajo
            }
            continue; // el valor ya está oculto; lo que sigue es otro campo o ruido del OCR
        }
        if let Some(m) = ok(NEXT_FIELD_RE.find(value)) {
            value = &value[..m.start()];
        }
        let stripped = PLACEHOLDER_RE.replace_all(value, "").into_owned();
        if is_match(&EMPTY_VALUE_RE, &stripped) || !is_match(&WORDCHAR_RE, &stripped) {
            continue;
        }
        let category = LABEL_CATS
            .iter()
            .find(|(re, _)| is_match(re, &label))
            .map_or("LABELED", |(_, cat)| *cat);
        let words: Vec<&str> = find_all(&WORD_RE, &stripped).map(|m| m.as_str()).collect();
        let digits = ndigits(&stripped);
        if category == "ADDRESS" && digits == 0 {
            address_continuation(c, t, vm.end(), &label); // «Av. Pedro» + «de Valdivia 2552» (como Python)
            if !words.is_empty() && words.iter().all(|w| STREET_PREFIXES.contains(&plain(w).as_str())) {
                continue;
            }
        }
        let keep = match category {
            // «Paciente: ingresa por …»: una frase, no un nombre
            "NAME" => {
                words
                    .iter()
                    .any(|w| !COMMON.contains(&plain(w)) && w.chars().count() > 1)
                    && !words.first().is_some_and(|w| COMMON.contains(&plain(w)))
            }
            "ID" | "PHONE" | "RECORD" => digits >= 4,
            "BIRTHDATE" => is_match(&DATE_RE, &stripped) || digits >= 4,
            "EMAIL" => stripped.contains('@') || stripped.contains('.'),
            "ADDRESS" => digits > 0 || words.len() >= 2,
            _ => true,
        };
        if !keep {
            continue;
        }
        let lead = value.chars().count() - value.trim_start().chars().count();
        let start = t.ch(vm.start()) + lead;
        let rule = format!("label:{}", plain(&label));
        c.add(
            category,
            &rule,
            CRITICAL,
            start,
            start + stripped.trim_end().chars().count(),
        );
    }
}

/// «Domicilio: Av.» y la dirección en la línea siguiente, aunque haya un encabezado, una viñeta o una
/// línea en blanco entre ambas (como Python).
const STREET_PREFIXES: &[&str] = &[
    "av", "avda", "avenida", "calle", "pasaje", "psje", "pje", "camino", "pob", "poblacion", "villa", "jiron", "jr",
    "calzada", "diagonal", "carrera", "cra", "street", "st", "road", "rd", "avenue", "ave",
];
static CONTINUATION_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(r"^(?:[ \t]*\n){1,3}[ \t]*(?:#{1,6}[ \t]+|[-*•][ \t]+|>[ \t]*)?(?:\*\*|__)?(?P<value>[^\n]+)")
});

static CONT_LABEL_RE: LazyLock<Regex> = LazyLock::new(|| rx(r"^[^\W\d_][\w .()/]{0,30}:"));
static CONT_UNIT_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(concat!(
        r"(?i)\d[ \t]*(?:mg|mcg|ug|g|kg|ml|dl|l|mmhg|mm|cm|ui|u|meq|mmol|lpm|rpm|%|x|hrs?|horas?|d[ií]as?|semanas?",
        r"|meses|años?)(?![^\W\d_])"
    ))
});
static CONT_FRACTION_RE: LazyLock<Regex> = LazyLock::new(|| rx(r"\d[ \t]*/[ \t]*\d"));
// Señales fuertes de dirección aunque la calle tenga nombre clínico o común (revisión de Codex 1cbe184):
// «Colón 1234-B», «Brasil 1234/5», «21 de Mayo 987», «Depto 503, Providencia» (como Python).
static CALENDAR_STREET_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(concat!(
        r"(?i)^\d{1,2}[ \t]+de[ \t]+(?:enero|febrero|marzo|abril|mayo|junio|julio|agosto|septiembre|setiembre",
        r"|octubre|noviembre|diciembre)[ \t]+(?P<n>\d{1,5})(?!\d)"
    ))
});
static HOUSE_SUFFIX_RE: LazyLock<Regex> =
    LazyLock::new(|| rx(r"(?<!\d)\d{1,5}[ \t]?-[ \t]?[A-Za-z](?![^\W\d_])|(?<!\d)\d{1,5}[A-Z](?![^\W\d_])"));
static BIG_FRACTION_RE: LazyLock<Regex> = LazyLock::new(|| rx(r"(?<!\d)\d{4,5}[ \t]*/[ \t]*\d{1,4}(?!\d)"));
static UNIT_LINE_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(concat!(
        r"(?i)^(?:depto|dpto|departamento|block|blk|torre|casa|piso|of|oficina|local|parcela|lote|sitio|condominio)",
        r"\.?[ \t]*(?:n[°º]\.?[ \t]*)?\d"
    ))
});
// Tras una calle sin número, una línea que empieza con numeración es parte del domicilio salvo que sea una
// medida («38,5 °C», «120/80», «8 horas») o una dosis en minúscula («2 comprimidos»). Criterio propio del
// verificador, más amplio que el de la primera capa (revisión de Codex d36c9be, como Python).
static HOUSE_START_RE: LazyLock<Regex> =
    LazyLock::new(|| rx(r"(?i)^(?:(?:n[°º]|nro|n[úu]m|#)\.?[ \t]*)?\d{1,5}(?!\d)(?![.,]\d)(?P<after>.*)$"));
static DOSE_WORD_RE: LazyLock<Regex> = LazyLock::new(|| rx(r"^[ \t]*[a-záéíóúñü]"));

fn house_start(value: &str) -> bool {
    let Some(caps) = ok(HOUSE_START_RE.captures(value.trim())) else { return false };
    let after = caps.name("after").map_or("", |m| m.as_str());
    !(is_match(&CONT_UNIT_RE, value) || is_match(&CONT_FRACTION_RE, value) || is_match(&DOSE_WORD_RE, after))
}
const CONT_PARTICLES: &[&str] = &["de", "del", "la", "las", "los", "el", "y"];

fn address_signal(v: &str) -> bool {
    if let Some(cal) = ok(CALENDAR_STREET_RE.captures(v)) {
        let n: u32 = cal.name("n").map_or(0, |m| m.as_str().parse().unwrap_or(0));
        if !(1900..=2100).contains(&n) {
            return true;
        }
    }
    is_match(&HOUSE_SUFFIX_RE, v) || is_match(&BIG_FRACTION_RE, v) || is_match(&UNIT_LINE_RE, v)
}

/// Resto de una dirección en la línea siguiente (revisión de Codex 9291a09 y 1cbe184): con número,
/// crítico; sólo palabras, a revisar. Nunca otro campo ni un valor con unidad. Una calle con nombre
/// clínico o común y número sin más señales («Colón 1234») queda a revisar (como Python).
fn address_continuation(c: &mut Collector, t: &Text, pos: usize, label: &str) {
    let Some(caps) = ok(CONTINUATION_RE.captures(&t.s[pos..])) else { return };
    let vm = caps.name("value").expect("value");
    let value = vm.as_str().trim_end_matches([' ', '*', '_']);
    if ok(LABEL_RE.find(value)).is_some_and(|m| m.start() == 0) || is_match(&CONT_LABEL_RE, value) {
        return;
    }
    if is_match(&PLACEHOLDER_START_RE, value) {
        // «[DIRECCION_1]» + «Depto 503» o «2345, Providencia» abajo
        let house = ndigits(&PLACEHOLDER_RE.replace_all(value, "")) == 0;
        address_unit_line(c, t, pos + vm.end(), label, house);
        return;
    }
    if is_match(&CONT_UNIT_RE, value) {
        return;
    }
    let strong = address_signal(value);
    if !strong && is_match(&CONT_FRACTION_RE, value) {
        return;
    }
    let stripped = PLACEHOLDER_RE.replace_all(value, "").into_owned();
    let words: Vec<&str> = find_all(&WORD_RE, &stripped).map(|m| m.as_str()).collect();
    let head = words.iter().map(|w| plain(w)).find(|w| !CONT_PARTICLES.contains(&w.as_str()));
    let digits = ndigits(&stripped) > 0;
    let severity = if strong {
        CRITICAL
    } else {
        let Some(head) = head else { return };
        if COMMON.contains(&head) || CLINICAL.contains(&head) {
            if !digits {
                return;
            }
            REVIEW
        } else if digits {
            CRITICAL
        } else if words.len() >= 2 {
            REVIEW
        } else {
            return;
        }
    };
    let start = t.ch(pos + vm.start());
    c.add("ADDRESS", &format!("label:{}", plain(label)), severity, start, start + value.chars().count());
    address_unit_line(c, t, pos + vm.end(), label, !digits);
}

// Partes de la vivienda en la misma línea, tras el domicilio oculto y un separador (como Python): unidad
// con número o letra y código postal, críticos; palabras con mayúscula (la comuna), a revisar.
static SAME_LINE_SEP_RE: LazyLock<Regex> = LazyLock::new(|| rx(r"[ \t]*(?:[|;,·][ \t]*|[-–][ \t]+)?"));
static SAME_LINE_UNIT_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(concat!(
        r"(?i)(?:depto|dpto|departamento|dep|block|blk|bl|torre|casa|piso|of|oficina|local|interior|int|unidad|parcela",
        r"|lote|sitio|condominio|manzana|mz)\.?(?![^\W\d_])[ \t]*[=:#°º]?[ \t]*(?:n[°º]\.?[ \t]*)?",
        r"(?:[a-z]?\d{1,6}[a-z]?|[a-z](?![\w]))",
        r"|(?:c\.?[ \t]?p\.?|c[oó]d(?:igo)?\.?[ \t]+postal|zip)(?![^\W\d_])[ \t]*[=:#]?[ \t]*\d{3,8}(?!\d)"
    ))
});
static SAME_LINE_WORDS_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(&format!(r"[{UP}][{UP}{LO}]+(?:[ \t]+(?:de|del|la|las|los|el|y|[{UP}][{UP}{LO}]+)){{0,3}}"))
});
static SAME_LINE_END_RE: LazyLock<Regex> =
    LazyLock::new(|| rx(r"^(?:[ \t]*$|[ \t]*[|;,·]|[ \t]+[-–][ \t]|[ \t]{2}|\t)"));

// Una línea que es entera un nombre («Rojas, Diego»), como Python `_NAME_LINE_RE`.
static NAME_LINE_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(&format!(
        r"^[ \t]*(?P<n>[{UP}][{LO}'’\-]+(?:,?[ \t]+(?:(?:de|del|la|los|las|y)[ \t]+){{0,2}}[{UP}][{LO}'’\-]+){{1,3}})[ \t.]*$"
    ))
});

/// «Nombre: [PACIENTE_1]» y el resto del nombre en la línea de abajo (revisión de Codex aa02ac8).
fn name_below(c: &mut Collector, t: &Text, pos: usize, label: &str) {
    let Some(end) = t.s[pos..].find('\n').map(|i| pos + i) else { return };
    let line_end = t.s[end + 1..].find('\n').map_or(t.s.len(), |i| end + 1 + i);
    let line = &t.s[end + 1..line_end];
    let Some(caps) = ok(NAME_LINE_RE.captures(line)) else { return };
    let n = caps.name("n").expect("n");
    if n.as_str().matches(',').count() > 1 {
        return;
    }
    let words: Vec<String> = find_all(&WORD_RE, n.as_str()).map(|w| plain(w.as_str())).collect();
    if words.iter().any(|w| !CONT_PARTICLES.contains(&w.as_str()) && (COMMON.contains(w) || CLINICAL.contains(w))) {
        return;
    }
    c.add("NAME", &format!("label:{}", plain(label)), REVIEW, t.ch(end + 1 + n.start()), t.ch(end + 1 + n.end()));
}

// Tras un marcador de dirección, el resto de la calle con su número: «[DIRECCION_1] de Julio 4532»
// (revisión de Codex aa02ac8), como Python `_ADDRESS_TAIL_RE`. Nunca una dosis.
static ADDRESS_TAIL_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(&format!(
        concat!(
            r"\[(?:DIRECCI[OÓ]N|ADDRESS)(?:_\d+)?\][ \t]+(?P<tail>(?:de|del)[ \t]+(?:(?i:enero|febrero|marzo|abril|mayo",
            r"|junio|julio|agosto|septiembre|setiembre|octubre|noviembre|diciembre)|[{up}][{up}{lo}]+)",
            r"(?:[ \t]+[{up}][{up}{lo}]+){{0,2}}[ \t]+\d{{1,5}}(?![\d.,]|[ \t]*(?i:mg|ml|g|u|ui|kg|l|%|mmhg|lpm)(?![{up}{lo}])))"
        ),
        up = UP,
        lo = LO
    ))
});

fn address_tail(c: &mut Collector, t: &Text) {
    for caps in captures_all(&ADDRESS_TAIL_RE, t.s) {
        let m = caps.name("tail").expect("tail");
        c.add("ADDRESS", "address_tail", CRITICAL, t.ch(m.start()), t.ch(m.end()));
    }
}

fn match_at(re: &Regex, s: &str, pos: usize) -> Option<usize> {
    ok(re.find_from_pos(s, pos)).filter(|m| m.start() == pos).map(|m| m.end())
}

fn address_same_line(c: &mut Collector, t: &Text, pos: usize, label: &str) {
    let end = t.s[pos..].find('\n').map_or(t.s.len(), |i| pos + i);
    let line = &t.s[..end];
    let lead = line[pos..].len() - line[pos..].trim_start().len();
    let Some(mut pos) = match_at(&PLACEHOLDER_RE, line, pos + lead) else { return };
    let rule = format!("label:{}", plain(label));
    while pos < end {
        let start = match_at(&SAME_LINE_SEP_RE, line, pos).unwrap_or(pos);
        if start == pos || start >= end {
            return;
        }
        if let Some(e) = match_at(&SAME_LINE_UNIT_RE, line, start) {
            c.add("ADDRESS", &rule, CRITICAL, t.ch(start), t.ch(e));
            pos = e;
            continue;
        }
        let Some(e) = match_at(&SAME_LINE_WORDS_RE, line, start) else { return };
        let words = &line[start..e];
        let plains: Vec<String> = find_all(&WORD_RE, words).map(|w| plain(w.as_str())).collect();
        let acronym = plains.len() == 1
            && words.chars().count() <= 4
            && words.chars().any(char::is_uppercase)
            && !words.chars().any(char::is_lowercase);
        if !is_match(&SAME_LINE_END_RE, &line[e..])
            || plains.iter().any(|w| !CONT_PARTICLES.contains(&w.as_str()) && (COMMON.contains(w) || CLINICAL.contains(w)))
            || acronym
        {
            return;
        }
        c.add("ADDRESS", &rule, REVIEW, t.ch(start), t.ch(e));
        pos = e;
    }
}

/// «Depto 503, Providencia» en la línea que sigue a una dirección; tras una calle sin número, también
/// la numeración sola («2345, Providencia») (revisión de Codex f0619f3, como Python).
fn address_unit_line(c: &mut Collector, t: &Text, pos: usize, label: &str, house: bool) {
    let Some(caps) = ok(CONTINUATION_RE.captures(&t.s[pos..])) else { return };
    let vm = caps.name("value").expect("value");
    if is_match(&UNIT_LINE_RE, vm.as_str()) || house && house_start(vm.as_str()) {
        let value = vm.as_str().trim_end_matches([' ', '*', '_']);
        let start = t.ch(pos + vm.start());
        c.add("ADDRESS", &format!("label:{}", plain(label)), CRITICAL, start, start + value.chars().count());
    }
}

fn context_names(c: &mut Collector, t: &Text) {
    for m in find_all(&PERSON_CONTEXT_RE, t.s) {
        let pos = t.ch(m.end());
        let rest = t.slice(pos, pos + 80);
        let rest = rest.split('\n').next().unwrap_or("");
        let rt = Text::new(rest);
        let mut words: Vec<(usize, usize)> = vec![];
        let mut i = 0;
        let rchars: Vec<char> = rest.chars().collect();
        while i < rchars.len() {
            if rchars[i].is_whitespace() {
                i += 1;
                continue;
            }
            let s = i;
            while i < rchars.len() && !rchars[i].is_whitespace() {
                i += 1;
            }
            let token = rt.slice(s, i);
            let core = token.trim_matches(|ch: char| ".,;:()«»\"'".contains(ch));
            if is_match(&PLACEHOLDER_FULL_RE, core)
                || !is_match(&WORD_FULL_RE, core)
                || COMMON.contains(&plain(core))
            {
                break;
            }
            // Como Python: inicio de la palabra (no del núcleo) y largo del núcleo.
            words.push((pos + s, pos + s + core.chars().count()));
            if token != core || words.len() == 4 {
                break;
            }
        }
        if words.len() >= 2 {
            c.add(
                "NAME",
                "context",
                CRITICAL,
                words[0].0,
                words[words.len() - 1].1,
            );
        }
    }
}

/// Palabras de contexto que el OCR suele deformar en una letra («detivo a», «acompanada»).
const CONTEXT_OCR: [&str; 18] = [
    "derivo",
    "deriva",
    "derivado",
    "derivada",
    "acompañado",
    "acompañada",
    "acompañante",
    "identificado",
    "identificada",
    "llamado",
    "llamada",
    "apoderado",
    "apoderada",
    "cuidador",
    "cuidadora",
    "representante",
    "familiar",
    "contacto",
];
static CONTEXT_OCR_PLAIN: LazyLock<Vec<Vec<char>>> = LazyLock::new(|| {
    CONTEXT_OCR
        .iter()
        .map(|w| plain(w).chars().collect())
        .collect()
});
static AFTER_CONTEXT_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(&format!(
        r"^[ \t]*(?:a|al|por|de|del|con|como|:)?[ \t]*:?[ \t]*(?P<name>[{UP}][{LO}'’\-]+(?:[ \t]+(?:de|del|la|y)?[ \t]*[{UP}][{LO}'’\-]+){{1,3}})"
    ))
});

/// Distancia de edición exactamente 1 (sustitución, inserción u omisión), en caracteres.
fn edit1(a: &[char], b: &[char]) -> bool {
    if a == b || a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    if a.len() == b.len() {
        return a.iter().zip(b).filter(|(x, y)| x != y).count() == 1;
    }
    let (a, b) = if a.len() > b.len() { (b, a) } else { (a, b) };
    (0..b.len()).any(|i| a[..i] == b[..i] && a[i..] == b[i + 1..])
}

fn context_ocr(c: &mut Collector, t: &Text) {
    for m in find_all(&WORD_RE, t.s) {
        let word: Vec<char> = plain(m.as_str()).chars().collect();
        if word.len() < 6 || !CONTEXT_OCR_PLAIN.iter().any(|w| edit1(&word, w)) {
            continue;
        }
        let Some(caps) = ok(AFTER_CONTEXT_RE.captures(&t.s[m.end()..])) else {
            continue;
        };
        let Some(n) = caps.name("name") else { continue };
        if n.as_str()
            .split_whitespace()
            .filter(|w| !COMMON.contains(&plain(w)))
            .count()
            >= 2
        {
            c.add(
                "NAME",
                "context_ocr",
                CRITICAL,
                t.ch(m.end() + n.start()),
                t.ch(m.end() + n.end()),
            );
        }
    }
}

/// Entrega de turno, por registro (como `_bed_lines` de Python): en cada «Cama N» (también «- Cama
/// 1:», «**Cama 1:**», «| Cama 1 |», con salto de línea tras los dos puntos) el primer campo es el
/// paciente, con o sin mayúsculas y con o sin RUT después. El campo termina en un signo, un fin de
/// línea o un campo clínico («Dg:»). «Cama», «RUT», «Dg»… nunca son parte del nombre. Una fila sin
/// nombre («Cama 3: Neumonía…», «Cama 4: libre») no alerta.
static BED_RE: LazyLock<Regex> = LazyLock::new(|| {
    let key = r"(?:cama|box|pieza|camilla|bed)";
    let stop = r"(?:rut|run|ci|dni|ficha|cama|box|pieza|camilla|bed|dg|dx|diag|diagn[oó]sticos?|motivo|plan|edad|sexo|alergias?|obs|observaciones|indicaciones|evoluci[oó]n|estado|tto|tratamiento|ingreso|antecedentes)";
    let l = format!("{UP}{LO}");
    let word = format!(r"(?!{stop}(?![{l}]))[{l}][{l}'’\-]*");
    rx(&format!(
        r"(?im)^[ \t]*(?:\|[ \t]*)?(?:(?:[-*•·>+]|\d{{1,3}}[.)])[ \t]+)*(?:\*\*|__)?{key}[ \t]*(?:n[°º.]?[ \t]*)?\d{{1,3}}[a-z]?(?![{l}\d])(?:\*\*|__)?[ \t]*(?:[:=\-–.|·][ \t]*)?(?:\*\*|__)?(?:[ \t]*\n){{0,2}}[ \t]*(?:[-*•][ \t]+)?(?:\*\*|__)?(?P<name>{word}(?:(?:[ \t]+|[ \t]*\n[ \t]*){word}){{1,5}})(?=[ \t]*(?:[,;·|/\-–:.()\[]|\n|$|{stop}(?![{l}])))"
    ))
});

/// Palabras que no empiezan un nombre de paciente en una cama: comunes, estados de la cama y el
/// léxico clínico de las reglas sin los epónimos (que son apellidos).
static BED_REJECT: LazyLock<HashSet<String>> = LazyLock::new(|| {
    let mut words: HashSet<String> = COMMON.iter().cloned().collect();
    words.extend(
        "libre libres disponible ocupada estable estables pendiente pendientes cambios novedad novedades aislamiento bloqueada vacia reservada limpieza entrega turno resumen sala servicio unidad"
            .split_whitespace()
            .map(plain),
    );
    words.extend(CLINICAL.iter().cloned());
    words
});

/// Léxico clínico de las reglas (data/clinical_terms.txt) sin los epónimos.
static CLINICAL: LazyLock<HashSet<String>> = LazyLock::new(|| {
    let mut words = HashSet::new();
    let mut skip = false;
    for line in include_str!("../../../backend/anonymizer/data/clinical_terms.txt").lines() {
        if line.starts_with("# ---") {
            skip = line.contains("ep") && line.contains("nimos");
        }
        if !skip {
            words.extend(line.split('#').next().unwrap_or("").split_whitespace().map(plain));
        }
    }
    words
});

// Registros de pacientes por estructura (como `_records` de Python): no depende de un separador
// concreto. Ver el comentario de Python para las tres formas (clave y número, identificador, lista).
const REC_STRONG: &[&str] = &["cama", "box", "pieza", "camilla", "bed", "hab", "habitacion", "cubiculo", "cub", "cupo"];
const REC_WEAK: &[&str] = &["paciente", "pac", "pcte", "pte", "usuario", "usuaria", "sala"];
const REC_LABELS: &[&str] = &["nombre", "paciente", "pcte", "pte", "usuario", "usuaria", "nombres"];
/// Campos de edad y sexo antes del nombre («54 años», «F 54 años»): se saltan.
const REC_DEMOGRAPHIC: &[&str] = &["anos", "ano", "a", "m", "meses", "mes", "dias", "dia", "d", "f", "fem", "femenino", "femenina", "masc", "masculino", "masculina", "mujer", "hombre", "varon", "sexo", "edad", "aprox"];

fn demographic(w: &str) -> bool {
    let digits = |x: &str| !x.is_empty() && x.chars().all(char::is_numeric);
    let last = w.chars().last().map(|c| c.to_string()).unwrap_or_default();
    digits(w)
        || REC_DEMOGRAPHIC.contains(&plain(w).as_str())
        || (digits(&w[..w.len() - last.len()]) && REC_DEMOGRAPHIC.contains(&plain(&last).as_str()))
}

const BED_STOP: &str = r"(?:rut|run|ci|dni|ficha|cama|box|pieza|camilla|bed|dg|dx|diag|diagn[oó]sticos?|motivo|plan|edad|sexo|alergias?|obs|observaciones|indicaciones|evoluci[oó]n|estado|tto|tratamiento|ingreso|antecedentes)";
static REC_HEAD_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(&format!(
        r"(?i)(?<!\w)(?P<key>[{UP}{LO}]{{2,11}})\.?[ \t\u{{a0}}]*(?:n[°º.]?[ \t\u{{a0}}]*)?(?P<num>[\dlIoO]{{1,4}})[a-z]?(?!\w)(?P<sep>[^\w\n]*)"
    ))
});
static REC_FIELD_SEP_RE: LazyLock<Regex> =
    LazyLock::new(|| rx(&format!(r"(?i)[^\w\s'’\-]+|(?<!\w)-(?!\w)|\t|\s{{2,}}|(?<!\w){BED_STOP}(?!\w)")));
static REC_WORD_RE: LazyLock<Regex> = LazyLock::new(|| rx(&format!(r"[{UP}{LO}][{UP}{LO}'’\-]*")));
static REC_WORD_FULL_RE: LazyLock<Regex> = LazyLock::new(|| rx(&format!(r"^[{UP}{LO}][{UP}{LO}'’\-]*$")));
static REC_ID_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(r"(?i)(?<!\w)(?:rut|run|ci|dni)(?!\w)|\d{1,2}\.?\d{3}\.?\d{3}\s*-\s*[\dkK](?!\w)|\[(?:RUN|RUT|DNI|CI|ID|PASAPORTE|FICHA|NHC)\w*\]")
});
static REC_PREFIX_RE: LazyLock<Regex> = LazyLock::new(|| rx(r"^[^\w\n]*(?:\d{1,3}[.)][^\w\n]*)?$"));
static INLINE_SEP_RE: LazyLock<Regex> = LazyLock::new(|| rx(r"\s(?:—|–|-|·|•|\||;)\s"));

/// Coincidencias en `s[pos..end]`, viendo lo anterior a `pos` (como `finditer(s, pos, end)`).
fn matches_in<'t>(re: &Regex, s: &'t str, pos: usize, end: usize) -> Vec<fancy_regex::Captures<'t>> {
    let hay = &s[..end];
    let mut out = vec![];
    let mut at = pos;
    while at <= end {
        let Some(caps) = ok(re.captures_from_pos(hay, at)) else { break };
        let m = caps.get(0).expect("match");
        at = if m.end() > m.start() { m.end() } else { m.end() + hay[m.end()..].chars().next().map_or(1, char::len_utf8) };
        out.push(caps);
    }
    out
}

fn rec_key_ok(key: &str, num: &str, sep: &str) -> bool {
    let k = plain(key);
    let kc: Vec<char> = k.chars().collect();
    let strong = REC_STRONG.contains(&k.as_str()) || (kc.len() >= 4 && edit1(&kc, &['c', 'a', 'm', 'a']));
    if !(strong || REC_WEAK.contains(&k.as_str())) {
        return false;
    }
    if !num.chars().any(|c| c.is_numeric()) && !(strong && sep.chars().any(|c| ":-–—|·;=".contains(c))) {
        return false; // «l» u «O» por 1 y 0 sólo tras una clave clara y con signo de campo («Carna l:»)
    }
    strong || sep.chars().any(|c| ":-–—|·;=".contains(c))
}

/// (inicio, fin, índice del campo) en bytes del primer campo de palabras de `s[start..end]`.
const REC_TITLES: &[&str] = &["dr", "dra", "doctor", "doctora", "enf", "eu", "tens", "kine", "klgo", "nut", "mat", "matrona", "prof", "sr", "sra", "srta", "don", "dona"];

/// `skip_clinical`: en un registro de cama, salta los campos que no son un nombre (todo el registro).
fn rec_candidate(s: &str, start: usize, end: usize, skip_clinical: bool) -> Option<(usize, usize, usize)> {
    let mut bounds: Vec<(usize, usize)> = matches_in(&REC_FIELD_SEP_RE, s, start, end)
        .iter()
        .map(|c| {
            let m = c.get(0).expect("match");
            (m.start(), m.end())
        })
        .collect();
    bounds.push((end, end));
    let (mut pos, mut index, mut skipped) = (start, 0, 0);
    for (a, b) in bounds {
        let raw = &s[pos..a];
        let fs = pos + (raw.len() - raw.trim_start().len());
        let field = raw.trim();
        pos = b;
        if field.is_empty() || !field.chars().any(char::is_alphabetic) {
            continue;
        }
        let words: Vec<&str> = field.split_whitespace().collect();
        if words.len() <= 3 && REC_LABELS.contains(&plain(words[words.len() - 1]).as_str()) {
            index += 1; // «Nombre», «epicrisis pcte»: es la etiqueta del campo siguiente (como Python)
            continue;
        }
        let lead = words.iter().take_while(|w| demographic(w)).count();
        if lead == words.len() {
            index += 1; // edad o sexo: el nombre puede venir en el campo siguiente
            continue;
        }
        let (fs, field, words) = if lead > 0 {
            // «54 años nombre», «M 54a nombre»: el nombre empieza tras la edad
            let cut = field.split_whitespace().nth(lead).map_or(0, |w| w.as_ptr() as usize - field.as_ptr() as usize);
            (fs + cut, &field[cut..], words[lead..].to_vec())
        } else {
            (fs, field, words)
        };
        if words.len() == 1 && REC_TITLES.contains(&plain(words[0]).as_str()) {
            return None; // «Dr. …», «Sra. …»: lo revisan las reglas de profesionales y tratamientos
        }
        let p: Vec<String> = words.iter().map(|w| plain(w)).collect();
        let rejected = (skip_clinical && CLINICAL.contains(&p[0]))
            || !(2..=6).contains(&words.len())
            || !words.iter().all(|w| is_match(&REC_WORD_FULL_RE, w))
            || BED_REJECT.contains(&p[0])
            || p.iter().all(|w| BED_REJECT.contains(w))
            || (skipped > 0 && p.iter().any(|w| BED_REJECT.contains(w)))
            || p.iter().any(|w| REC_STRONG.contains(&w.as_str()) || REC_WEAK.contains(&w.as_str()));
        if rejected {
            if skip_clinical {
                // en un registro de cama se revisan todos sus campos (como Python)
                skipped += 1;
                index += 1;
                continue;
            }
            return None;
        }
        return Some((fs, fs + field.len(), index));
    }
    None
}

fn rec_heads<'t>(s: &'t str, ls: usize, le: usize) -> Vec<fancy_regex::Captures<'t>> {
    matches_in(&REC_HEAD_RE, s, ls, le)
        .into_iter()
        .filter(|m| {
            let g = |n: &str| m.name(n).map_or("", |x| x.as_str());
            if !rec_key_ok(g("key"), g("num"), g("sep")) {
                return false;
            }
            let before = &s[ls..m.get(0).expect("match").start()];
            is_match(&REC_PREFIX_RE, before)
                || before.trim_end().chars().last().is_some_and(|c| ".;|·•".contains(c))
        })
        .collect()
}

fn records(c: &mut Collector, t: &Text) {
    let s = t.s;
    let mut lines = vec![];
    let mut pos = 0;
    for line in s.split('\n') {
        lines.push((pos, pos + line.len()));
        pos += line.len() + 1;
    }
    let strip_cont = |x: &str| x.trim_matches(|ch: char| " \t\u{a0}*_:-–—|·•".contains(ch)).to_string();
    let mut listing: Vec<Option<(usize, usize)>> = vec![];
    for (i, &(ls, le)) in lines.iter().enumerate() {
        let heads = rec_heads(s, ls, le);
        if let Some(first) = heads.first() {
            // «nombre | Cama 1 | Dg»: el nombre antes de la clave, separado por un signo (no por «.»)
            let at = first.get(0).expect("match").start();
            let before = &s[ls..at];
            if !is_match(&REC_PREFIX_RE, before)
                && before.trim_end().chars().last().is_some_and(|c| "|—–-·•;,".contains(c))
            {
                if let Some((a, b, _)) = rec_candidate(s, ls, at, true) {
                    c.add("NAME", "record_name", CRITICAL, t.ch(a), t.ch(b));
                }
            }
        }
        for (h, head) in heads.iter().enumerate() {
            let m0 = head.get(0).expect("match");
            let mut seg_end = heads.get(h + 1).map_or(le, |n| n.get(0).expect("match").start());
            let mut seg_start = m0.end();
            let alone = is_match(&REC_PREFIX_RE, &s[ls..m0.start()])
                && !head.name("sep").map_or("", |x| x.as_str()).contains('.');
            if alone && strip_cont(&s[seg_start..seg_end]).is_empty() {
                for &(ns, ne) in lines.iter().skip(i + 1).take(3) {
                    if !s[ns..ne].trim_matches(|ch: char| " \t\u{a0}*_-•".contains(ch)).is_empty() {
                        if rec_heads(s, ns, ne).is_empty() {
                            (seg_start, seg_end) = (ns, ne);
                        }
                        break;
                    }
                }
            }
            if let Some((a, b, _)) = rec_candidate(s, seg_start, seg_end, true) {
                c.add("NAME", "record_name", CRITICAL, t.ch(a), t.ch(b));
            }
        }
        if !heads.is_empty() {
            listing.push(None);
            continue;
        }
        let cand = rec_candidate(s, ls, le, false);
        if let Some((a, b, _)) = cand {
            if !matches_in(&REC_ID_RE, s, ls, le).is_empty() {
                c.add("NAME", "record_name", CRITICAL, t.ch(a), t.ch(b));
                listing.push(None);
                continue;
            }
        }
        let mut listed = None;
        if let Some((a, b, 0)) = cand {
            let rest = &s[b..le];
            let clinical = REC_FIELD_SEP_RE
                .split(rest)
                .map_while(Result::ok)
                .any(|f| f.split_whitespace().next().is_some_and(|w| CLINICAL.contains(&plain(w))));
            if clinical {
                listed = Some((a, b));
            }
        }
        listing.push(listed);
    }
    for i in 0..listing.len() {
        let near = [i.checked_sub(1), Some(i + 1)].into_iter().flatten().any(|j| listing.get(j).is_some_and(Option::is_some));
        if let Some((a, b)) = listing[i] {
            if near {
                c.add("NAME", "record_list", REVIEW, t.ch(a), t.ch(b));
            }
        }
    }
    inline_list(c, t, &lines);
}

/// La misma lista unida en un párrafo (como `_inline_list` de Python).
fn inline_list(c: &mut Collector, t: &Text, lines: &[(usize, usize)]) {
    let s = t.s;
    for &(ls, le) in lines {
        let seps = matches_in(&INLINE_SEP_RE, s, ls, le);
        let kinds: BTreeSet<String> = seps.iter().map(|m| m.get(0).expect("match").as_str().trim().to_string()).collect();
        for kind in kinds {
            let mut hits = vec![];
            for m in seps.iter().map(|x| x.get(0).expect("match")).filter(|m| m.as_str().trim() == kind) {
                let after = REC_WORD_RE.find_from_pos(s, m.end()).ok().flatten().filter(|w| w.start() == m.end());
                if !after.is_some_and(|w| CLINICAL.contains(&plain(w.as_str()))) {
                    continue;
                }
                let words: Vec<(usize, usize, String)> = matches_in(&REC_WORD_RE, s, ls, m.start())
                    .iter()
                    .map(|c| {
                        let w = c.get(0).expect("match");
                        (w.start(), w.end(), plain(w.as_str()))
                    })
                    .collect();
                let mut run: Vec<(usize, usize)> = vec![];
                for (ws, we, wp) in words.iter().rev().take(4) {
                    let gap_end = run.last().map_or(m.start(), |r| r.0);
                    if BED_REJECT.contains(wp) || !s[*we..gap_end].trim().is_empty() {
                        break;
                    }
                    run.push((*ws, *we));
                }
                if run.len() >= 2 {
                    hits.push((run[run.len() - 1].0, run[0].1));
                }
            }
            if hits.len() >= 3 {
                for (a, b) in hits {
                    c.add("NAME", "record_list", REVIEW, t.ch(a), t.ch(b));
                }
            }
        }
    }
}

fn bed_lines(c: &mut Collector, t: &Text) {
    for caps in captures_all(&BED_RE, t.s) {
        let Some(n) = caps.name("name") else { continue };
        let words: Vec<String> = n.as_str().split_whitespace().map(plain).collect();
        if words.is_empty() || BED_REJECT.contains(&words[0]) || words.iter().all(|w| BED_REJECT.contains(w)) {
            continue; // fila sin nombre: diagnóstico o estado de la cama
        }
        c.add("NAME", "bed_line", CRITICAL, t.ch(n.start()), t.ch(n.end()));
    }
}

/// Un identificador: dígitos con separadores y, al final, quizá el dígito verificador K.
fn is_identifier(v: &str) -> bool {
    let body = v.strip_suffix('k').unwrap_or(v);
    body.chars().any(|c| c.is_ascii_digit())
        && body.chars().all(|c| c.is_ascii_digit() || c.is_whitespace() || ".-/()+".contains(c))
}

fn marker_residue(c: &mut Collector, t: &Text) {
    for caps in captures_all(&MARKER_RESIDUE_RE, t.s) {
        let Some(n) = caps.name("name") else { continue };
        if n.as_str().split_whitespace().any(|w| {
            let p = plain(w);
            !COMMON.contains(&p) && !CLINICAL.contains(&p)
        }) {
            c.add("NAME", "marker_residue", CRITICAL, t.ch(n.start()), t.ch(n.end()));
        }
    }
}

// «derivo a [PERSONA_1], Yerko, contactar …»: el nombre de pila tras la coma (como `_marker_given`).
static MARKER_GIVEN_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(&format!(
        r"(?m)\[(?:PACIENTE|PERSONA|PATIENT|PERSON)_\d+\][ \t]*,[ \t]*(?P<name>[{UP}][{LO}'’\-]+(?:[ \t]+[{UP}][{LO}'’\-]+)?)[ \t]*(?=[,.;:)]|$)"
    ))
});

fn marker_given(c: &mut Collector, t: &Text) {
    for caps in captures_all(&MARKER_GIVEN_RE, t.s) {
        let Some(n) = caps.name("name") else { continue };
        if n.as_str().split_whitespace().all(|w| {
            let p = plain(w);
            !COMMON.contains(&p) && !CLINICAL.contains(&p)
        }) {
            c.add("NAME", "marker_given", REVIEW, t.ch(n.start()), t.ch(n.end()));
        }
    }
}

// Lo que la detección dejó pegado a un marcador, sin espacio (como `_placeholder_residue`).
static GLUED_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(r"(?P<before>[\w.\-]*)(?P<marker>\[(?P<kind>[A-ZÁÉÍÓÚÑ_]+?)(?:_\d+)?\])(?P<after>[\w.\-]*)")
});
const PERSON_MARKERS: &[&str] = &["PACIENTE", "PERSONA", "PROFESIONAL", "NOMBRE", "PATIENT", "PERSON", "PROVIDER"];

fn placeholder_residue(c: &mut Collector, t: &Text) {
    for caps in captures_all(&GLUED_RE, t.s) {
        let kind = caps.name("kind").map_or("", |k| k.as_str());
        for side in ["before", "after"] {
            let Some(g) = caps.name(side) else { continue };
            let raw = g.as_str();
            let lead = raw.len() - raw.trim_start_matches(['.', '-', '_']).len();
            let piece = raw.trim_matches(['.', '-', '_']);
            if piece.is_empty() {
                continue;
            }
            let digits = ndigits(piece);
            let letters = piece.chars().filter(|ch| ch.is_alphabetic()).count();
            let severity = if digits >= 4
                || (letters >= 2 && ((PERSON_MARKERS.contains(&kind) && side == "after") || kind == "EMAIL" || kind == "CORREO"))
            {
                CRITICAL
            } else if digits >= 2 {
                REVIEW // «[TELEFONO_1]-877l»: pocos dígitos, a menudo ruido del OCR
            } else {
                continue;
            };
            let start = g.start() + lead;
            c.add("LABELED", "placeholder_residue", severity, t.ch(start), t.ch(start + piece.len()));
        }
    }
}

fn honorifics(c: &mut Collector, t: &Text) {
    for caps in captures_all(&HONORIFIC_RE, t.s) {
        let Some(n) = caps.name("name") else { continue };
        if n.as_str()
            .split_whitespace()
            .any(|w| !COMMON.contains(&plain(w)))
        {
            c.add(
                "NAME",
                "honorific",
                CRITICAL,
                t.ch(n.start()),
                t.ch(n.end()),
            );
        }
    }
}

fn emails(c: &mut Collector, t: &Text) {
    for (re, rule) in [(&*EMAIL_RE, "email"), (&*EMAIL_OCR_RE, "email_ocr")] {
        for m in find_all(re, t.s) {
            c.add("EMAIL", rule, CRITICAL, t.ch(m.start()), t.ch(m.end()));
        }
    }
}

// Móvil chileno con letras del OCR (como Python `_phones_ocr`).
static PHONE_OCR_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(r"(?<![\w+])(?:\+?[5S][6G][ \t.\-]*)?9[ \t.\-]*(?P<body>(?:[0-9OolIBSZ][ \t.\-]?){7}[0-9OolIBSZ])(?![\w])")
});

fn phones_ocr(c: &mut Collector, t: &Text) {
    for caps in captures_all(&PHONE_OCR_RE, t.s) {
        let (Some(m), Some(body)) = (caps.get(0), caps.name("body")) else { continue };
        let body = body.as_str();
        if body.chars().filter(char::is_ascii_digit).count() >= 6 && body.chars().any(|ch| "OolIBSZ".contains(ch)) {
            c.add("PHONE", "phone_ocr", CRITICAL, t.ch(m.start()), t.ch(m.end()));
        }
    }
}

fn numbers(c: &mut Collector, t: &Text) {
    for m in find_all(&DIGITS_RE, t.s) {
        let raw = m.as_str();
        let clean: String = raw
            .chars()
            .filter(|ch| ch.is_ascii_digit() || *ch == 'k' || *ch == 'K')
            .collect();
        let bare = raw.trim_matches(|ch: char| " \t()".contains(ch));
        let rut_like = is_match(&RUT_LIKE_RE, bare);
        if is_match(&DATE_FULL_RE, bare)
            || (is_match(&RANGE_FULL_RE, bare) && !(rut_like && rut_ok(&clean)))
        {
            continue;
        }
        let (s, e) = (t.ch(m.start()), t.ch(m.end()));
        let after = t.slice(e, e + 8);
        let before = t.slice(s.saturating_sub(24), s).to_lowercase();
        let n = clean.chars().count();
        let rut = (8..=9).contains(&n) && rut_ok(&clean);
        if rut
            && (raw.contains('-')
                || raw.matches('.').count() >= 2
                || is_match(&RUT_LABEL_BEFORE_RE, &before))
        {
            c.add("ID", "rut", CRITICAL, s, e);
            continue;
        }
        let digits = ndigits(raw);
        let phone_shape =
            raw.starts_with('+') || raw.starts_with('(') || is_match(&PHONE_SHAPE_RE, raw);
        let clinical = is_match(&UNIT_RE, after) || raw.contains('/');
        if (8..=13).contains(&digits)
            && !clinical
            && (phone_shape || is_match(&PHONE_BEFORE_RE, &before))
        {
            c.add("PHONE", "phone", CRITICAL, s, e);
        } else if rut && !clinical {
            c.add("ID", "rut_bare", REVIEW, s, e);
        } else if digits >= 9 && !clinical && !is_match(&DECIMAL_END_RE, raw) {
            c.add("ID", "long_number", REVIEW, s, e);
        }
    }
}

const CONNECTORS: [&str; 8] = ["de", "del", "la", "los", "las", "y", "van", "von"];

fn capitalized_names(c: &mut Collector, t: &Text) {
    for m in find_all(&CAP_SEQ_RE, t.s) {
        let words: Vec<&str> =
            m.as_str().split_whitespace().filter(|w| !CONNECTORS.contains(&w.to_lowercase().as_str())).collect();
        let uncommon = words.iter().filter(|w| !COMMON.contains(&plain(w))).count();
        if uncommon < 2 || words.first().is_some_and(|w| TERM_HEADS.contains(&plain(w))) {
            continue;
        }
        let (s, e) = (t.ch(m.start()), t.ch(m.end()));
        let named = words.iter().filter(|w| !COMMON.contains(&plain(w)) && !CLINICAL.contains(&plain(w))).count();
        if named < 2 && !is_match(&ID_AFTER_RE, t.slice(e, e + 24)) {
            continue; // «Signos Vitales», «Plan Terapéutico»: títulos clínicos (como Python)
        }
        let before = t.slice(s.saturating_sub(24), s);
        if is_match(&PRO_BEFORE_RE, before) {
            continue;
        }
        let strong =
            is_match(&ID_AFTER_RE, t.slice(e, e + 24)) || is_match(&PATIENT_BEFORE_RE, before);
        let (rule, sev) = if strong {
            ("name_near_id", CRITICAL)
        } else {
            ("capitalized_sequence", REVIEW)
        };
        c.add("NAME", rule, sev, s, e);
    }
}

fn source_names(c: &mut Collector, t: &Text, source: &str) {
    let st = Text::new(source);
    let mut probe = Collector::new(&st);
    labeled(&mut probe, &st);
    context_names(&mut probe, &st);
    // registros de entrega de turno del original (como `_source_names` de Python)
    bed_lines(&mut probe, &st);
    records(&mut probe, &st);
    let mut tokens: HashMap<String, &'static str> = HashMap::new();
    for f in probe.findings.iter().filter(|f| f.category == "NAME") {
        let severity = if f.rule == "record_list" { REVIEW } else { CRITICAL };
        for w in find_all(&WORD_RE, st.slice(f.start, f.end)) {
            let p = plain(w.as_str());
            // también apellidos cortos («Paz», «Gil»), como Python
            if w.as_str().chars().count() >= 3 && !COMMON.contains(&p) && !CLINICAL.contains(&p)
                && tokens.get(&p) != Some(&CRITICAL)
            {
                tokens.insert(p, severity);
            }
        }
    }
    if tokens.is_empty() {
        return;
    }
    let pros: Vec<(usize, usize)> = find_all(&PRO_NAME_RE, t.s)
        .map(|m| (t.ch(m.start()), t.ch(m.end())))
        .collect();
    for m in find_all(&WORD_RE, t.s) {
        if let Some(&found) = tokens.get(&plain(m.as_str())) {
            let s = t.ch(m.start());
            let inside = pros.iter().any(|&(a, b)| a <= s && s < b);
            c.add(
                "NAME",
                "source_name",
                if inside { REVIEW } else { found },
                s,
                t.ch(m.end()),
            );
        }
    }
}

const EDGE: &[char] = &[' ', '\t', '\n', '.', ',', ';', ':', '(', ')', '[', ']', '{', '}', '"', '\'', '«', '»', '*', '_', '-'];

/// Minúsculas y sin tildes, carácter por carácter: conserva las posiciones (en caracteres).
fn fold(text: &str) -> String {
    text.chars()
        .map(|ch| {
            let p: Vec<char> = plain(&ch.to_string()).chars().collect();
            if p.len() == 1 { p[0] } else { ch.to_lowercase().next().unwrap_or(ch) }
        })
        .collect()
}

/// Dónde aparece en el texto (en caracteres) cada valor que el usuario decidió conservar, completo.
fn exception_spans(text: &str, whitelist: &[&String]) -> Vec<(usize, usize)> {
    let folded = fold(text);
    let mut spans = vec![];
    for value in whitelist {
        let v = fold(value);
        let v = v.trim_matches(EDGE);
        // Un identificador se compara por sus dígitos; cualquier otro valor («REF137755130», un
        // correo), completo y con sus letras.
        let pattern = if is_identifier(v) {
            let chars: Vec<String> =
                v.chars().filter(|c| c.is_ascii_digit() || *c == 'k').map(|c| c.to_string()).collect();
            if chars.len() < 3 {
                continue;
            }
            format!(r"(?<![\dk]){}(?![\dk])", chars.join(r"[\s.\-]*"))
        } else {
            let words: Vec<String> = v.split_whitespace().map(fancy_regex::escape).map(|w| w.into_owned()).collect();
            if words.is_empty() {
                continue;
            }
            format!(r"(?<!\w){}(?!\w)", words.join(r"\s+"))
        };
        let Ok(re) = fancy(&pattern) else { continue };
        for m in find_all(&re, &folded) {
            spans.push((folded[..m.start()].chars().count(), folded[..m.end()].chars().count()));
        }
    }
    spans
}

/// Se conserva sólo si el hallazgo cae entero dentro de una aparición de un valor conservado: una
/// parte de un valor, o un valor que contiene a otro, no autoriza nada.
fn allowed_at(t: &Text, start: usize, end: usize, spans: &[(usize, usize)]) -> bool {
    let frag = t.slice(start, end);
    let start = start + frag.chars().count() - frag.trim_start_matches(EDGE).chars().count();
    let end = end - (frag.chars().count() - frag.trim_end_matches(EDGE).chars().count());
    end > start && spans.iter().any(|&(a, b)| a <= start && end <= b)
}

/// Hallazgos en `text` (el resultado). `source`: el original, para cruzar nombres. `whitelist`:
/// términos que el usuario pidió conservar, uno por uno (no es un «aceptar todo»).
/// Invisibles que no se ven pero cortan una palabra (como `_INVISIBLE` de Python).
fn invisible(c: char) -> bool {
    matches!(c,
        '\u{00AD}' | '\u{034F}' | '\u{061C}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}'
        | '\u{3164}' | '\u{FEFF}' | '\u{FFA0}'
        | '\u{180B}'..='\u{180F}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206F}' | '\u{FE00}'..='\u{FE0F}')
}

fn fold_width(c: char) -> Option<char> {
    match c {
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0),
        '\u{3000}' | '\u{2028}' | '\u{2029}' => Some(' '),
        _ => None,
    }
}

/// Lo que ve quien lee y la posición (en caracteres) de cada carácter en `text`; `None` si ya lo es
/// (como `_visible` de Python, propio del verificador).
fn visible(text: &str) -> Option<(String, Vec<usize>)> {
    use unicode_normalization::char::canonical_combining_class;
    use unicode_normalization::{is_nfc, UnicodeNormalization};
    if text.is_ascii() || (!text.chars().any(|c| invisible(c) || fold_width(c).is_some()) && is_nfc(text)) {
        return None;
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut out, mut index) = (String::with_capacity(text.len()), Vec::with_capacity(chars.len()));
    let mut i = 0;
    while i < chars.len() {
        if invisible(chars[i]) {
            i += 1;
            continue;
        }
        let mut group = String::from(fold_width(chars[i]).unwrap_or(chars[i]));
        let mut j = i + 1;
        while j < chars.len() && (invisible(chars[j]) || canonical_combining_class(chars[j]) != 0) {
            if !invisible(chars[j]) {
                group.push(chars[j]);
            }
            j += 1;
        }
        let composed: String = if group.chars().count() > 1 { group.nfc().collect() } else { group };
        for piece in composed.chars() {
            out.push(piece);
            index.push(i);
        }
        i = j;
    }
    Some((out, index))
}

fn visible_or(text: &str) -> String {
    visible(text).map_or_else(|| text.to_string(), |v| v.0)
}

/// Se revisa el texto tal como se ve: un espacio de ancho cero dentro de un nombre no lo esconde.
/// Las posiciones de los hallazgos se refieren a `text`.
pub fn scan(text: &str, source: Option<&str>, r#where: &str, whitelist: &[String]) -> Vec<Finding> {
    let Some((view, index)) = visible(text) else { return scan_visible(text, source, r#where, whitelist) };
    let source = source.map(visible_or);
    let whitelist: Vec<String> = whitelist.iter().map(|w| visible_or(w)).collect();
    let mut found = scan_visible(&view, source.as_deref(), r#where, &whitelist);
    let total = text.chars().count();
    let back = |p: usize| index.get(p).copied().unwrap_or(total);
    for f in &mut found {
        if f.rule != "guard_error" {
            (f.start, f.end) = (back(f.start), back(f.end));
        }
    }
    found
}

fn scan_visible(text: &str, source: Option<&str>, r#where: &str, whitelist: &[String]) -> Vec<Finding> {
    let run = || {
        let allowed: Vec<&String> = whitelist.iter().filter(|w| w.trim().chars().count() >= 3).collect();
        let spans = exception_spans(text, &allowed);
        let t = Text::new(text);
        let mut c = Collector::new(&t);
        labeled(&mut c, &t);
        address_tail(&mut c, &t);
        emails(&mut c, &t);
        context_names(&mut c, &t);
        context_ocr(&mut c, &t);
        honorifics(&mut c, &t);
        marker_residue(&mut c, &t);
        marker_given(&mut c, &t);
        placeholder_residue(&mut c, &t);
        bed_lines(&mut c, &t);
        // antes de las listas a revisar (como Python)
        if let Some(src) = source.filter(|s| !s.is_empty()) {
            source_names(&mut c, &t, src);
        }
        records(&mut c, &t);
        numbers(&mut c, &t);
        phones_ocr(&mut c, &t);
        capitalized_names(&mut c, &t);
        let mut out: Vec<Finding> = c
            .findings
            .into_iter()
            .filter(|f| spans.is_empty() || !allowed_at(&t, f.start, f.end, &spans))
            .collect();
        out.sort_by_key(|f| f.start); // estable, como `sorted` de Python
        for f in &mut out {
            f.r#where = r#where.to_string();
        }
        out
    };
    std::panic::catch_unwind(run).unwrap_or_else(|_| {
        vec![Finding {
            category: "ERROR",
            rule: "guard_error".into(),
            severity: CRITICAL,
            start: 0,
            end: 0,
            page: None,
            r#where: r#where.into(),
        }]
    })
}

/// «block» (algún crítico), «review» (sólo ambiguos) o «pass».
pub fn verdict(findings: &[Finding]) -> &'static str {
    if findings.iter().any(|f| f.severity == CRITICAL) {
        "block"
    } else if findings.is_empty() {
        "pass"
    } else {
        "review"
    }
}

/// Resumen sin valores: cuántos por severidad y categoría, y páginas afectadas.
pub fn summary(findings: &[Finding]) -> Value {
    let mut cats: BTreeMap<&str, usize> = BTreeMap::new();
    for f in findings {
        *cats.entry(f.category).or_default() += 1;
    }
    let pages: BTreeSet<u32> = findings.iter().filter_map(|f| f.page).collect();
    json!({
        "verdict": verdict(findings),
        "critical": findings.iter().filter(|f| f.severity == CRITICAL).count(),
        "review": findings.iter().filter(|f| f.severity == REVIEW).count(),
        "by_category": cats,
        "pages": pages,
    })
}

/// El nombre del archivo de salida no debe llevar datos personales (sólo genéricos).
static FILENAME_DATE_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(r"(?<!\d)(?:(?:19|20)\d{2}[-_.]\d{1,2}[-_.]\d{1,2}|\d{1,2}[-_.]\d{1,2}[-_.](?:19|20)\d{2})(?!\d)")
});

pub fn scan_filename(name: &str) -> Vec<Finding> {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let stem = match base.rfind('.') {
        Some(i) if i > 0 => &base[..i],
        _ => base,
    };
    // una fecha («informe_2027-01-15») no es un identificador (como Python)
    let stem = FILENAME_DATE_RE.replace_all(stem, " ").replace(['_', '-'], " ");
    let mk = |category: &'static str, rule: &str| Finding {
        category,
        rule: rule.into(),
        severity: CRITICAL,
        start: 0,
        end: 0,
        page: None,
        r#where: "filename".into(),
    };
    let mut found: Vec<Finding> = scan(&stem, None, "text", &[])
        .into_iter()
        .filter(|f| f.category != "NAME" || f.rule != "capitalized_sequence")
        .map(|f| mk(f.category, &f.rule))
        .collect();
    let words = find_all(&WORD_RE, &stem)
        .filter(|w| {
            let p = plain(w.as_str());
            !COMMON.contains(&p) && !GENERIC_NAME_WORDS.contains(p.as_str()) && !CLINICAL.contains(&p)
                && !BED_REJECT.contains(&p)
        })
        .count();
    if words >= 2 {
        found.push(mk("NAME", "filename_words"));
    }
    if ndigits(&stem) >= 7 {
        found.push(mk("ID", "filename_number"));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_that_cannot_be_evaluated_blocks_instead_of_passing() {
        // revisión de Claude sobre f4e6f21: antes un error de la regex contaba como «sin coincidencia»
        let tight = fancy_regex::RegexBuilder::new(r"(?:a|a)*(?=b)").backtrack_limit(10).build().unwrap();
        let text = "a".repeat(40);
        assert!(std::panic::catch_unwind(|| find_all(&tight, &text).count()).is_err());
        assert!(std::panic::catch_unwind(|| is_match(&tight, &text)).is_err());
        assert!(std::panic::catch_unwind(|| captures_all(&tight, &text).count()).is_err());
        // control: una regex que sí se evalúa devuelve sus coincidencias
        assert_eq!(find_all(&WORD_RE, "Juan Pérez").count(), 2);
    }

    #[test]
    fn uncensored_blocks_and_clinical_passes() {
        assert_eq!(
            verdict(&scan(
                "Paciente: Ignatius Okonkwo-Prieto",
                None,
                "text",
                &[]
            )),
            "block"
        );
        assert_eq!(
            verdict(&scan(
                "Llamar al +56 9 8765 4321 si empeora.",
                None,
                "text",
                &[]
            )),
            "block"
        );
        assert_eq!(
            verdict(&scan(
                "Se identifica con 13.775.513-0 en admisión.",
                None,
                "text",
                &[]
            )),
            "block"
        );
        let clinical =
            "Leucocitos 11.200 /mm3 (4.500 - 11.000). PA 120/80 mmHg. Paciente: [PACIENTE_1]";
        assert_ne!(verdict(&scan(clinical, None, "text", &[])), "block");
    }

    #[test]
    fn an_exception_must_match_the_whole_value() {
        // Revisión de Codex 9d94502: una parte (o un valor que contiene a otro) no autoriza nada.
        for (text, w) in [
            ("RUT: 13.775.513-0", "775"),
            ("Correo: paciente@example.org", "org"),
            ("Se adjunta 137755130", "1377551300"),
            ("Se adjunta 137755130", "37755130"),
        ] {
            assert_ne!(verdict(&scan(text, None, "text", &[w.to_string()])), "pass", "{text} / {w}");
        }
        // control: el valor completo (con o sin formato) sí se conserva
        assert_eq!(verdict(&scan("RUT: 13.775.513-0", None, "text", &["13775513-0".into()])), "pass");
        assert_eq!(verdict(&scan("Se adjunta 137755130", None, "text", &["137755130".into()])), "pass");
        assert_eq!(verdict(&scan("Correo: paciente@example.org", None, "text", &["Paciente@Example.org".into()])), "pass");
        // conservar el nombre completo cubre sus palabras sólo dentro de ese nombre
        let src = Some("Paciente: Ignacio Vadremkuz Lefebre");
        let w = vec!["Ignacio Vadremkuz Lefebre".to_string()];
        assert_eq!(verdict(&scan("Consulta con Ignacio Vadremkuz Lefebre.", src, "text", &w)), "pass");
        assert_ne!(verdict(&scan("Consulta con Ignacio Vadremkuz Lefebre. Vadremkuz refiere dolor.", src, "text", &w)), "pass");
    }

    #[test]
    fn clinical_terms_and_institutions_are_not_alerts() {
        for t in ["Bloqueo de Rama Derecha.", "Hospital Padre Hurtado.", "Síndrome de Guillain Barré descartado."] {
            assert_eq!(verdict(&scan(t, None, "text", &[])), "pass", "{t}");
        }
        assert_ne!(verdict(&scan("Se conversa con Francisco Silva.", None, "text", &[])), "pass");
    }

    #[test]
    fn filenames() {
        assert_eq!(
            verdict(&scan_filename("documento_03_anonimizado_2.docx")),
            "pass"
        );
        assert_eq!(verdict(&scan_filename("juan_perez_epicrisis.pdf")), "block");
        assert_eq!(verdict(&scan_filename("epicrisis 15234567K.pdf")), "block");
    }
}
