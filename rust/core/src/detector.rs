//! Detección de datos personales y reemplazo por marcadores (port de `detector.py`).
//!
//! Igual que Python con el motor "auto": nombres, términos e identificadores se buscan con
//! una regex combinada si son menos de [`AHO_MIN_TERMS`], y con Aho-Corasick si son más.
//! La variante NER (spaCy) no existe en Rust.

use crate::fastmatch::TermMatcher;
use crate::identifiers::{self, Hallazgo};
use crate::lang;
use crate::normalize::{
    by_length_desc, compile_terms, fuzzy_digits_pattern, fuzzy_text_pattern, lookup_key, norm, norm_digits,
    NAME_SPACE, SPACE,
};
use crate::rules::{self, LabelRule};
use fancy_regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

pub const NAME_CATEGORIES: [&str; 3] = ["PATIENT", "PERSON", "PROFESSIONAL"];
const CATEGORY_ORDER: [&str; 14] = [
    "PATIENT", "BIRTHDATE", "ID", "RECORD", "PERSON", "PHONE", "EMAIL", "ADDRESS", "PROFESSIONAL",
    "ORGANIZATION", "CUSTOM", "URL", "IP", "DATE",
];
pub const AHO_MIN_TERMS: usize = 100;

pub fn category_priority(category: &str) -> usize {
    CATEGORY_ORDER.iter().position(|c| *c == category).unwrap_or(99)
}

fn is_name_category(category: &str) -> bool {
    NAME_CATEGORIES.contains(&category)
}

fn chars(s: &str) -> usize {
    s.chars().count()
}

fn digit_count(s: &str) -> usize {
    s.chars().filter(|c| c.is_numeric()).count()
}

fn re(pattern: &str) -> Regex {
    crate::rx::fancy(pattern).unwrap_or_else(|e| panic!("regex inválida: {e}"))
}

use crate::rx::find_all;

// --------------------------------------------------------------------------- opciones

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub language: String,
    pub output_format: String,
    pub replacement_style: String,
    pub anonymize_professionals: bool,
    pub anonymize_all_dates: bool,
    pub anonymize_addresses: bool,
    pub remove_repeated: bool,
    pub page_markers: bool,
    pub region: String,
    pub aggressive_numbers: bool,
    pub custom_terms: Vec<String>,
    pub only_custom: bool,
    pub whitelist: Vec<String>,
    pub exclude: Vec<String>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            language: "auto".into(),
            output_format: "markdown".into(),
            replacement_style: "numbered".into(),
            anonymize_professionals: false,
            anonymize_all_dates: false,
            anonymize_addresses: true,
            remove_repeated: true,
            page_markers: true,
            region: "general".into(),
            aggressive_numbers: false,
            custom_terms: vec![],
            only_custom: false,
            whitelist: vec![],
            exclude: vec![],
        }
    }
}

impl Options {
    /// Como `Options.from_dict`: claves desconocidas o nulas se ignoran; listas limpias.
    pub fn from_value(data: &Value) -> Options {
        let mut map = serde_json::Map::new();
        if let Some(obj) = data.as_object() {
            for (k, v) in obj {
                if !v.is_null() {
                    map.insert(k.clone(), v.clone());
                }
            }
        }
        let mut opts: Options = serde_json::from_value(Value::Object(map)).unwrap_or_default();
        opts.custom_terms = opts.custom_terms.iter().map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();
        opts.whitelist = opts.whitelist.iter().map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();
        opts.exclude.retain(|t| !t.is_empty());
        opts
    }
}

// --------------------------------------------------------------------------- conocimiento

#[derive(Debug, Clone)]
pub struct Literal {
    pub category: String,
    pub key: String,
    pub value: String,
    pub source: String,
    pub digits: bool,
    pub name_token: bool,
    pub label: Option<String>,
}

impl Literal {
    fn lookup(&self) -> String {
        if self.digits { norm_digits(&self.value) } else { lookup_key(&self.value) }
    }
}

const DIGIT_KINDS: [&str; 3] = ["ID", "RECORD", "PHONE"];

#[derive(Default)]
pub struct Knowledge {
    excluded: HashSet<String>,
    pub whitelist: HashSet<String>,
    whitelist_re: Option<Regex>,
    literals: Vec<Literal>,
    slots: HashMap<(String, bool), usize>,
    token_keys: HashMap<String, (String, String)>,
    name_keys: HashMap<String, (String, HashSet<String>)>,
    token_owners: HashMap<String, Vec<String>>,
    professional_re: Option<Regex>,
    counter: usize,
    text_re: Option<Regex>,
    digit_re: Option<Regex>,
    text_lookup: HashMap<String, Vec<usize>>,
    digit_lookup: HashMap<String, Vec<usize>>,
    term_matcher: Option<TermMatcher>,
    digit_matcher: Option<TermMatcher>,
}

fn end_boundary(value: &str) -> &'static str {
    if value.chars().last().is_some_and(|c| c.is_numeric()) { r"(?![0-9])" } else { r"(?![\w])" }
}

impl Knowledge {
    pub fn new(excluded: HashSet<String>, whitelist: &[String]) -> Self {
        Knowledge {
            excluded,
            whitelist: whitelist.iter().map(|t| norm(t)).collect(),
            whitelist_re: compile_terms(whitelist),
            ..Default::default()
        }
    }

    pub fn is_excluded(&self, value: &str) -> bool {
        let n = norm(value);
        self.excluded.contains(&n) || self.whitelist.contains(&n) || self.excluded.contains(&norm_digits(value))
    }

    fn store(&mut self, slot: (String, bool), literal: Literal) {
        match self.slots.get(&slot) {
            Some(&i) => self.literals[i] = literal,
            None => {
                self.slots.insert(slot, self.literals.len());
                self.literals.push(literal);
            }
        }
    }

    /// Prepara la búsqueda: regex combinadas o Aho-Corasick según la cantidad de valores.
    fn compile(mut self) -> Self {
        let names = self.literals.iter().filter(|l| l.name_token || l.category == "CUSTOM").count();
        let digit_lits = self.literals.iter().filter(|l| l.digits).count();
        let mut term = (names >= AHO_MIN_TERMS).then(|| TermMatcher::new(false));
        let mut digit = (digit_lits >= AHO_MIN_TERMS).then(|| TermMatcher::new(true));
        let mut groups: [Vec<usize>; 2] = [vec![], vec![]];
        self.text_lookup.clear();
        self.digit_lookup.clear();
        for (i, lit) in self.literals.iter().enumerate() {
            if let Some(m) = term.as_mut().filter(|_| lit.name_token || lit.category == "CUSTOM") {
                m.add(&lit.value, i);
                continue;
            }
            if let Some(m) = digit.as_mut().filter(|_| lit.digits) {
                m.add(&lit.value, i);
                continue;
            }
            groups[lit.digits as usize].push(i);
            let table = if lit.digits { &mut self.digit_lookup } else { &mut self.text_lookup };
            table.entry(lit.lookup()).or_default().push(i);
        }
        let build = |ids: &[usize]| -> Option<Regex> {
            if ids.is_empty() {
                return None;
            }
            let mut ordered: Vec<&Literal> = ids.iter().map(|&i| &self.literals[i]).collect();
            ordered.sort_by_key(|l| std::cmp::Reverse(chars(&l.value)));
            let mut alternatives: Vec<String> = vec![];
            for lit in ordered {
                let alt = format!("(?:{}){}", lit.source, end_boundary(&lit.value));
                if !alternatives.contains(&alt) {
                    alternatives.push(alt);
                }
            }
            Some(re(&format!(r"(?i)(?<![\w])(?:{})", alternatives.join("|"))))
        };
        self.text_re = build(&groups[0]);
        self.digit_re = build(&groups[1]);
        for m in [term.as_mut(), digit.as_mut()].into_iter().flatten() {
            m.build();
        }
        self.term_matcher = term;
        self.digit_matcher = digit;
        self
    }

    pub fn add_value(&mut self, category: &str, value: &str, label: Option<&str>) {
        let value = value.trim_matches([' ', '.', ',', ';', ':', '-', '|']);
        if chars(value) < 3 || self.is_excluded(value) {
            return;
        }
        let digits = DIGIT_KINDS.contains(&category);
        let (source, key) = if digits {
            let canon = norm_digits(value);
            if canon.chars().filter(|c| c.is_ascii_digit()).count() < 3 {
                return;
            }
            (fuzzy_digits_pattern(value), format!("{category}:{canon}"))
        } else {
            (fuzzy_text_pattern(value, SPACE), format!("{category}:{}", norm(value)))
        };
        if let Some(&i) = self.slots.get(&(key.clone(), false)) {
            if let Some(l) = label {
                if self.literals[i].label.is_none() {
                    self.literals[i].label = Some(l.to_string());
                }
            }
            return;
        }
        self.store(
            (key.clone(), false),
            Literal {
                category: category.into(),
                key,
                value: value.into(),
                source,
                digits,
                name_token: false,
                label: label.map(String::from),
            },
        );
    }

    pub fn add_custom(&mut self, term: &str) {
        if self.is_excluded(term) {
            return;
        }
        let key = format!("CUSTOM:{}", norm(term));
        self.store(
            (key.clone(), false),
            Literal {
                category: "CUSTOM".into(),
                key,
                value: term.into(),
                source: fuzzy_text_pattern(term, SPACE),
                digits: false,
                name_token: false,
                label: None,
            },
        );
    }

    pub fn add_name(&mut self, category: &str, raw: &str) {
        let tokens = parse_name(raw);
        if tokens.is_empty() {
            return;
        }
        let full = tokens.join(" ");
        if self.is_excluded(&full) {
            return;
        }
        let significant: Vec<&String> =
            tokens.iter().filter(|t| significant_token(t) && !self.is_excluded(t)).collect();
        if significant.is_empty() {
            return;
        }
        let sig_norm: HashSet<String> = significant.iter().map(|t| norm(t)).collect();

        // ¿Persona ya conocida? Pacientes y profesionales nunca se mezclan.
        let mut category = category.to_string();
        let professional = category == "PROFESSIONAL";
        let known: HashSet<String> = sig_norm.iter().filter_map(|t| self.first_owner(t, professional)).collect();
        let mut key = None;
        if known.len() == 1 {
            let existing = known.into_iter().next().unwrap();
            let existing_tokens = &self.name_keys[&existing].1;
            if sig_norm.is_subset(existing_tokens) || sig_norm.intersection(existing_tokens).count() >= 2 {
                category = self.name_keys[&existing].0.clone();
                key = Some(existing);
            }
        }
        let key = key.unwrap_or_else(|| {
            self.counter += 1;
            let k = format!("{category}:{}", self.counter);
            self.name_keys.insert(k.clone(), (category.clone(), HashSet::new()));
            k
        });
        self.name_keys.get_mut(&key).unwrap().1.extend(sig_norm.iter().cloned());
        for t in &sig_norm {
            let owners = self.token_owners.entry(t.clone()).or_default();
            if !owners.contains(&key) {
                owners.push(key.clone());
            }
        }

        if tokens.len() > 1 {
            let slot = (format!("{key}|{}", norm(&full)), true);
            if !self.slots.contains_key(&slot) {
                let source = fuzzy_text_pattern(&full, NAME_SPACE);
                self.store(slot, Literal {
                    category: category.clone(),
                    key: key.clone(),
                    value: full.clone(),
                    source,
                    digits: false,
                    name_token: true,
                    label: None,
                });
            }
        }
        for token in significant {
            let t_norm = norm(token);
            if self.token_keys.contains_key(&t_norm) {
                continue;
            }
            self.token_keys.insert(t_norm.clone(), (category.clone(), key.clone()));
            self.store((format!("{key}|{t_norm}"), true), Literal {
                category: category.clone(),
                key: key.clone(),
                value: token.clone(),
                source: fuzzy_text_pattern(token, SPACE),
                digits: false,
                name_token: true,
                label: None,
            });
        }
    }

    fn first_owner(&self, token: &str, professional: bool) -> Option<String> {
        self.token_owners
            .get(token)?
            .iter()
            .find(|k| (self.name_keys[*k].0 == "PROFESSIONAL") == professional)
            .cloned()
    }

    pub fn professional_key(&self, text: &str) -> Option<String> {
        let parsed = parse_name(text);
        let tokens: Vec<String> =
            if parsed.is_empty() { text.split_whitespace().map(String::from).collect() } else { parsed };
        tokens.iter().find_map(|t| self.first_owner(&norm(t), true))
    }

    pub fn set_professionals(&mut self, names: &[String]) {
        let mut full: Vec<String> = vec![];
        for raw in names {
            let tokens = parse_name(raw);
            if tokens.len() > 1 && tokens.iter().filter(|t| significant_token(t)).count() > 1 {
                let name = tokens.join(" ");
                if !full.contains(&name) {
                    full.push(name);
                }
            }
        }
        if full.is_empty() {
            return;
        }
        let mut alternatives: Vec<String> = vec![];
        for n in &full {
            let p = fuzzy_text_pattern(n, NAME_SPACE);
            if !alternatives.contains(&p) {
                alternatives.push(p);
            }
        }
        by_length_desc(&mut alternatives);
        self.professional_re = Some(re(&format!(r"(?i)(?<![\w])(?:{})(?![\w])", alternatives.join("|"))));
    }
}

static NON_NAME_NORM: LazyLock<HashSet<String>> =
    LazyLock::new(|| rules::NON_NAME_WORDS.iter().map(|w| norm(w)).collect());
static TITLES_NORM: LazyLock<HashSet<String>> = LazyLock::new(|| rules::TITLES.iter().map(|w| norm(w)).collect());

fn is_particle(word: &str) -> bool {
    rules::PARTICLES.contains(&word.to_lowercase().as_str())
}

fn is_initial(token: &str) -> bool {
    rules::INITIAL_RE.is_match(token).unwrap_or(false)
}

static PERSON_CONTEXT_LEAD: LazyLock<HashSet<&'static str>> =
    LazyLock::new(|| rules::PERSON_CONTEXT_LEAD.split(' ').collect());
static PERSON_CONTEXT_STOP: LazyLock<HashSet<&'static str>> =
    LazyLock::new(|| rules::PERSON_CONTEXT_STOP.split(' ').collect());
const CONTEXT_PARTICLES: &[&str] = &["de", "del", "la", "las", "los", "van", "von", "da", "di"];
static CONTEXT_WORD_RE: LazyLock<Regex> = LazyLock::new(|| {
    let l = rules::letter();
    crate::rx::fancy(&format!("^[{l}]+(?:['’\\-][{l}]+)*$")).unwrap()
});
/// Términos clínicos de `backend/anonymizer/data/clinical_terms.txt` sin la sección de epónimos
/// («Wilson» o «Bell» también son apellidos), como `_context_rejects` de Python.
static CONTEXT_REJECTS: LazyLock<HashSet<String>> = LazyLock::new(|| {
    let text = include_str!("../../../backend/anonymizer/data/clinical_terms.txt");
    let (mut words, mut skip) = (HashSet::new(), false);
    for line in text.lines() {
        if line.starts_with("# ---") {
            skip = line.contains("ep") && line.contains("nimos");
        }
        if skip {
            continue;
        }
        let body = line.split('#').next().unwrap_or("");
        words.extend(body.split_whitespace().map(norm));
    }
    words
});

fn is_context_particle(word: &str) -> bool {
    CONTEXT_PARTICLES.contains(&norm(word).as_str())
}

fn capitalized(name: &str) -> String {
    name.split_whitespace()
        .map(|t| {
            if is_context_particle(t) {
                return t.to_string();
            }
            let mut chars = t.chars();
            match chars.next() {
                Some(c) => c.to_uppercase().chain(chars).collect(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Nombre tras un contexto de persona, con o sin mayúsculas; "" si no hay (`_context_person_name`).
// Terminaciones de adjetivos clínicos habituales: tras la coma no son nombre de pila (como Python).
static CLINICAL_ADJ_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:ic[oa]|ad[oa]|id[oa]|ente|il|os[oa]|iv[oa]|dor[a]?|ant[e])s?$").unwrap());
// Forma de término clínico (como Python `_CLINICAL_WORD_RE`): «colecistectomía», «postoperado».
static CLINICAL_WORD_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:ectomia|tomia|stomia|plastia|scopia|grafia|itis|osis|emia|algia|patia|operad[oa]s?)$|^post|^pre$").unwrap()
});
static COMMA_TAIL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([^\W\d_]{2,})(?:[ \t]+([^\W\d_]{2,}))?[ \t]*(?=$|\n|[|;\t]|[ \t]{2,})").unwrap()
});

/// «díaz quispe, paula»: apellidos rotulados en minúscula, coma y nombre de pila (como Python
/// `_comma_given_names`). Devuelve (texto tal cual, nombre de pila).
fn comma_given_names(value: &str, loose: &str) -> Option<(String, String)> {
    let words: Vec<&str> = loose.split_whitespace().collect();
    if words.len() > 3 {
        return None;
    }
    let escaped: Vec<String> = words.iter().map(|w| fancy_regex::escape(w).into_owned()).collect();
    let head = Regex::new(&format!(r"{}[ \t]*,[ \t]*", escaped.join(r"[ \t]+"))).ok()?;
    let m = head.find(value).ok()??;
    let caps = COMMA_TAIL_RE.captures(&value[m.end()..]).ok()??;
    let given: Vec<&str> = (1..=2).filter_map(|i| caps.get(i).map(|g| g.as_str())).collect();
    for w in &given {
        let key = norm(w);
        if CONTEXT_REJECTS.contains(&key)
            || is_context_particle(w)
            || PERSON_CONTEXT_STOP.contains(key.as_str())
            || PERSON_CONTEXT_LEAD.contains(key.as_str())
            || rules::NON_NAME_WORDS.contains(&w.to_lowercase().as_str())
            || rules::NON_NAME_WORDS.contains(&key.as_str())
            || CLINICAL_ADJ_RE.is_match(&key).unwrap_or(false)
        {
            return None;
        }
    }
    let end = m.end() + caps.get(0)?.end();
    Some((value[m.start()..end].trim_end().to_string(), given.join(" ")))
}

fn context_person_name(rest: &str) -> String {
    let words: Vec<&str> = rest.split_whitespace().take(12).collect();
    let mut i = 0;
    while i < words.len() {
        let core = words[i].trim_matches(&[':', ',', ';', '.', '(', ')', '"', '\'', '«', '»'][..]);
        if !PERSON_CONTEXT_LEAD.contains(norm(core).as_str()) {
            break;
        }
        i += 1;
    }
    let mut kept: Vec<&str> = vec![];
    for word in &words[i..] {
        let core = word.trim_start_matches(&['"', '\'', '«', '»', '('][..]).trim_end_matches(&['"', '\'', '«', '»', '('][..]);
        let trimmed = core.trim_end_matches(&['.', ',', ';', ':', ')'][..]);
        let ends = trimmed.len() != core.len();
        let core = trimmed;
        let key = norm(core);
        if !CONTEXT_WORD_RE.is_match(core).unwrap_or(false)
            || (core.chars().count() < 2 && !CONTEXT_PARTICLES.contains(&key.as_str()))
        {
            break;
        }
        if CONTEXT_PARTICLES.contains(&key.as_str()) {
            if kept.is_empty() || ends {
                break;
            }
            kept.push(core);
            continue;
        }
        if PERSON_CONTEXT_STOP.contains(key.as_str())
            || PERSON_CONTEXT_LEAD.contains(key.as_str())
            || CONTEXT_REJECTS.contains(&key)
            || rules::NON_NAME_WORDS.contains(&core.to_lowercase().as_str())
            || rules::NON_NAME_WORDS.contains(&key.as_str())
        {
            break;
        }
        kept.push(core);
        if ends || kept.len() >= 7 {
            break;
        }
    }
    while kept.last().is_some_and(|w| is_context_particle(w)) {
        kept.pop();
    }
    if kept.iter().filter(|w| !is_context_particle(w)).count() < 2 {
        return String::new();
    }
    kept.join(" ")
}

/// ¿Está activa la región de Chile (RUT tolerante al OCR)?
fn chile_active(region: &str) -> bool {
    identifiers::resolver_region(region).is_some_and(|c| c.is_empty() || c.contains("CL"))
}

pub fn significant_token(token: &str) -> bool {
    let plain = token.trim_matches(['.', ',', '\'', '’', '-']);
    chars(plain) >= 3 && !is_particle(plain) && !NON_NAME_NORM.contains(&norm(plain)) && !is_initial(token)
}

/// Secuencia de palabras que forman un nombre propio al inicio de `raw`.
/// Sustantivos que encabezan un término clínico o una institución (como Python `_SUBJECT_NOT_NAME`).
const SUBJECT_NOT_NAME: &[&str] = &[
    "escala", "score", "test", "signo", "signos", "prueba", "maniobra", "clasificacion", "indice", "grado", "estadio",
    "tipo", "sindrome", "enfermedad", "examen", "control", "unidad", "servicio", "hospital", "clinica", "centro",
    "consultorio", "cesfam", "programa", "protocolo", "equipo", "turno", "glasgow", "apgar", "barthel", "sala", "box",
    "cama", "pabellon", "urgencia", "policlinico",
];

pub fn parse_name(raw: &str) -> Vec<String> {
    // «Núñez·RUT», «Núñez•RUT»: el OCR pegó el signo (y la palabra siguiente) al apellido (como Python)
    let replaced = raw.replace(',', " , ").replace('·', "· ").replace('•', "• ").replace('|', "| ");
    let mut tokens: Vec<&str> = replaced.split_whitespace().collect();
    let mut out: Vec<String> = vec![];
    let mut comma_used = false;
    while tokens.first().is_some_and(|t| TITLES_NORM.contains(&norm(t.trim_end_matches('.')))) {
        tokens.remove(0);
    }
    for tok in tokens {
        if tok == "," {
            if !out.is_empty() && !comma_used && out.len() <= 3 {
                comma_used = true;
                continue;
            }
            break;
        }
        let bare = tok.trim_end_matches(['.', ':', ';', '·', '•', '|']);
        if bare.is_empty() {
            break;
        }
        if !out.is_empty() && is_particle(bare) && tok == bare {
            out.push(bare.into());
            continue;
        }
        if is_initial(tok) {
            out.push(tok.into());
            continue;
        }
        if !rules::NAME_TOKEN_RE.is_match(bare).unwrap_or(false) || NON_NAME_NORM.contains(&norm(bare)) {
            break;
        }
        out.push(bare.into());
        if tok != bare || out.len() >= 7 {
            break;
        }
    }
    while out.last().is_some_and(|t| is_particle(t)) {
        out.pop();
    }
    if !out.iter().any(|t| significant_token(t)) {
        return vec![];
    }
    out
}

// --------------------------------------------------------------------------- valores rotulados

static ID_VALUE_RE: LazyLock<Regex> = LazyLock::new(|| re(r"^[A-Za-z]{0,4}[\s.\-]?\d[\dA-Za-z.\-/]*"));
// Valor rotulado que el OCR dejó ilegible: se oculta igual (falla cerrado).
static SPACED_ID_RE: LazyLock<Regex> = LazyLock::new(|| re(r"^\d[\d .:\-/]{3,20}[\dkK](?![\dA-Za-z])"));

/// Correo rotulado que el OCR rompió ("ana.rojasSsalud cl", "ana. rojas@salud. cl").
fn loose_email(value: &str) -> Option<&str> {
    let v = value.trim();
    let len = v.chars().count();
    ((5..=60).contains(&len)
        && v.split_whitespace().count() <= 4
        && (v.contains('@') || v.contains('.'))
        && v.chars().any(char::is_alphabetic))
    .then_some(v)
}
static GLUED_WORD_RE: LazyLock<Regex> = LazyLock::new(|| re(r"(?<=\d)[A-ZÁÉÍÓÚÑ][a-záéíóúñ]{2,}.*$"));
static PHONE_VALUE_RE: LazyLock<Regex> = LazyLock::new(|| re(r"\+?\(?\d[\d\s().\-]{5,22}\d"));

fn cut_value(rest: &str, address: bool) -> String {
    let mut rest = rest;
    if let Some(m) = rules::VALUE_STOP_RE.find(rest).ok().flatten() {
        rest = &rest[..m.start()];
    }
    if let Some(start) = rules::clinical_result_start(rest) {
        if start > 0 {
            rest = &rest[..start]; // un resultado clínico tras el valor es otro campo
        }
    }
    if let Some(m) = rules::NEXT_LABEL_RE.find(rest).ok().flatten() {
        // en un domicilio, «Código postal=7500000» o «Unidad=905» siguen en el valor (como Python)
        if m.start() > 0 && !(address && m.as_str().ends_with('=')) {
            rest = &rest[..m.start()];
        }
    }
    rest.trim().to_string()
}

fn match_date(value: &str) -> Option<String> {
    for pattern in rules::DATE_PATTERNS.iter() {
        if let Some(m) = pattern.find(value).ok().flatten() {
            if chars(&value[..m.start()]) <= 2 {
                return Some(m.as_str().into());
            }
        }
    }
    None
}

/// Líneas inmediatamente anteriores a una línea de profesión ("Médico Cirujano"): la firma.
fn signature_lines(text: &str) -> Vec<(usize, usize)> {
    let mut lines = vec![];
    let mut previous: Option<(usize, usize)> = None;
    let mut pos = 0;
    for line in text.split('\n') {
        let end = pos + line.len();
        if !line.trim().is_empty() {
            if let Some(prev) = previous {
                if rules::PROFESSION_LINE_RE.is_match(line).unwrap_or(false) {
                    lines.push(prev);
                }
            }
            previous = Some((pos, end));
        }
        pos = end + 1;
    }
    lines
}

fn signature_names(text: &str) -> Vec<String> {
    let mut names = vec![];
    for (start, end) in signature_lines(text) {
        let line = text[start..end].trim().trim_end_matches('.');
        let tokens = parse_name(line);
        let plain = line.replace(',', " ").split_whitespace().collect::<Vec<_>>().join(" ");
        if tokens.len() >= 2 && tokens.join(" ") == plain {
            names.push(line.to_string());
        }
    }
    names
}

static COMBINED: LazyLock<Vec<(Regex, Vec<LabelRule>)>> = LazyLock::new(|| {
    [(false, false), (false, true), (true, false), (true, true)]
        .iter()
        .map(|&(p, a)| rules::combined_rules(p, a))
        .collect()
});

const SIGNATURE_RULE: LabelRule = LabelRule { category: "PROFESSIONAL", kind: "name", labels: &[], colon_required: true };

/// Una pasada por el texto en minúsculas; si la etiqueta queda sola al final de la línea, el
/// valor se toma de la siguiente. `sink` recibe (regla, valor).
/// Devuelve los tramos (bytes) donde va el valor de una etiqueta de nombre.
/// La etiqueta termina en « - » y no abre la línea: no es un campo (como Python `_dash_mid_line`).
fn dash_mid_line(text: &str, start: usize, matched: &str) -> bool {
    let t = matched.trim_end();
    if !(t.ends_with('-') || t.ends_with('–')) {
        return false;
    }
    let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
    !text[line_start..start].trim_matches(|c| matches!(c, ' ' | '\t' | '*' | '#' | '>' | '-' | '•')).is_empty()
}

fn extract_labeled(text: &str, opts: &Options, sink: &mut dyn FnMut(&LabelRule, &str)) -> Vec<(usize, usize)> {
    let mut name_spans = vec![];
    let length = text.len();
    let lowered = rules::lower_same_length(text);
    let (regex, active) = &COMBINED[(opts.anonymize_professionals as usize) * 2 + opts.anonymize_addresses as usize];
    let signatures = signature_lines(text);
    for caps in regex.captures_iter(&lowered).map_while(Result::ok) {
        let m = caps.get(0).unwrap();
        let index = (0..active.len()).find(|i| caps.name(&format!("r{i}")).is_some()).unwrap_or(0);
        let mut rule = &active[index];
        if rule.colon_required && dash_mid_line(text, m.start(), m.as_str()) {
            continue;
        }
        if rule.kind == "name" && rule.category != "PROFESSIONAL"
            && signatures.iter().any(|(a, b)| *a <= m.start() && m.start() < *b)
        {
            if !opts.anonymize_professionals {
                continue;
            }
            rule = &SIGNATURE_RULE;
        }
        let line_end = text[m.end()..].find('\n').map_or(length, |i| m.end() + i);
        let rest = &text[m.end()..line_end];
        let address = rule.kind == "address";
        let mut value = cut_value(rest, address);
        let mut span_end = line_end;
        if value.is_empty() && rest.trim().is_empty() && line_end < length {
            let next_end = text[line_end + 1..].find('\n').map_or(length, |i| line_end + 1 + i);
            span_end = next_end;
            value = cut_value(&text[line_end + 1..next_end], address);
        }
        if !value.is_empty() {
            sink(rule, &value);
            if rule.kind == "name" {
                name_spans.push((m.end(), span_end));
                if span_end == line_end && line_end < length && parse_name(&value).len() <= 2 {
                    // «Nombre: Jara» + «Rojas, Diego»: el nombre sigue abajo (revisión de Codex aa02ac8).
                    let next_end = text[line_end + 1..].find('\n').map_or(length, |i| line_end + 1 + i);
                    let below = &text[line_end + 1..next_end];
                    if name_continuation(below) {
                        sink(rule, below.trim().trim_end_matches('.'));
                        name_spans.push((line_end + 1, next_end));
                    }
                }
            }
            if rule.kind == "address" && span_end == line_end {
                // el resto de la misma línea tras un hueco, «|», «;» o « - » (revisión de Codex 8bb6657)
                let after = rest.find(value.as_str()).map_or(rest.len(), |i| i + value.len());
                for part in same_line_parts(&rest[after..]) {
                    sink(rule, &part);
                }
            }
            if rule.kind == "address" && line_end < length {
                // «Domicilio: Av.» / «Av. Pedro» + salto (y hasta dos líneas en blanco): la dirección sigue
                // abajo, sólo si la línea parece una dirección, nunca otro campo ni un valor clínico (como Python)
                let (mut cont, mut cont_end) = next_line(text, line_end);
                if !value.chars().any(|c| c.is_ascii_digit()) {
                    let ok = match continuation_kind(&cont) {
                        Some("sure") => true,
                        Some("maybe") => street_prefix_only(&value),
                        _ => false,
                    };
                    if !ok {
                        continue;
                    }
                    sink(rule, &cont);
                    if !cont.chars().any(|c| c.is_ascii_digit()) {
                        // la calle sin número y la numeración abajo («Los Aromos» + «2345, Providencia»)
                        let (nxt, nxt_end) = next_line(text, cont_end);
                        // la línea tal cual: el corte de valor se detiene en « - » («2345 - Providencia»)
                        let raw = &text[text[..nxt_end].rfind('\n').map_or(0, |i| i + 1)..nxt_end];
                        if let Some(house) = if nxt.is_empty() { None } else { house_part(raw) } {
                            sink(rule, &house);
                            cont_end = nxt_end;
                        }
                    }
                    (cont, cont_end) = next_line(text, cont_end);
                }
                let _ = cont_end;
                // y el departamento o el block en la línea siguiente («Depto 503, Providencia»)
                if UNIT_LINE_RE.is_match(cont.trim()).unwrap_or(false) {
                    sink(rule, &cont);
                }
            }
            if address
                && span_end == line_end
                && !value.chars().any(char::is_alphabetic)
                && value.chars().filter(char::is_ascii_digit).count() >= 3
            {
                // «Código postal: 7500000»: se oculta junto con su etiqueta (como Python)
                if let Some(i) = rest.find(value.as_str()) {
                    sink(rule, &text[m.start()..m.end() + i + value.len()]);
                }
            }
        }
    }
    name_spans
}

/// La siguiente línea con texto, saltando hasta dos líneas en blanco (como Python).
/// Una línea que es entera un nombre de 2 a 4 palabras (como Python `_name_continuation`).
fn name_continuation(line: &str) -> bool {
    let line = line.trim().trim_end_matches('.');
    if line.is_empty() || line.contains(':') || line.matches(',').count() > 1 || line.chars().count() > 60 {
        return false;
    }
    let tokens = parse_name(line);
    let plain = line.replace(',', " ").split_whitespace().collect::<Vec<_>>().join(" ");
    if !(2..=4).contains(&tokens.len()) || tokens.join(" ") != plain {
        return false;
    }
    !tokens.iter().any(|t| {
        let n = norm(t);
        CONTEXT_REJECTS.contains(&n) || NON_NAME_NORM.contains(&n)
    })
}

fn next_line(text: &str, line_end: usize) -> (String, usize) {
    let mut pos = line_end;
    for _ in 0..3 {
        if pos >= text.len() {
            return (String::new(), text.len());
        }
        let nxt = text[pos + 1..].find('\n').map_or(text.len(), |i| pos + 1 + i);
        let line = &text[pos + 1..nxt];
        if !line.trim().is_empty() {
            return (cut_value(line, false), nxt);
        }
        pos = nxt;
    }
    (String::new(), pos)
}

static CONT_LABEL_RE: LazyLock<Regex> =
    LazyLock::new(|| crate::rx::fancy(r"^[^\W\d_][\w .()/]{0,30}:").expect("regex"));
static CONT_UNIT_RE: LazyLock<Regex> = LazyLock::new(|| {
    crate::rx::fancy(concat!(
        r"(?i)\d[ \t]*(?:mg|mcg|ug|g|kg|ml|dl|l|mmhg|mm|cm|ui|u|meq|mmol|lpm|rpm|%|x|hrs?|horas?|d[ií]as?|semanas?",
        r"|meses|años?)(?![^\W\d_])"
    ))
    .expect("regex")
});
static CONT_FRACTION_RE: LazyLock<Regex> = LazyLock::new(|| crate::rx::fancy(r"\d[ \t]*/[ \t]*\d").expect("regex"));
// Señales fuertes de dirección aunque la calle tenga nombre clínico o común (revisión de Codex 1cbe184):
// «Colón 1234-B», «Brasil 1234/5», «21 de Mayo 987», «Depto 503, Providencia». Igual que Python.
static CALENDAR_STREET_RE: LazyLock<Regex> = LazyLock::new(|| {
    crate::rx::fancy(concat!(
        r"(?i)^\d{1,2}[ \t]+de[ \t]+(?:enero|febrero|marzo|abril|mayo|junio|julio|agosto|septiembre|setiembre",
        r"|octubre|noviembre|diciembre)[ \t]+(?P<n>\d{1,5})(?!\d)"
    ))
    .expect("regex")
});
static HOUSE_SUFFIX_RE: LazyLock<Regex> = LazyLock::new(|| {
    crate::rx::fancy(r"(?<!\d)\d{1,5}[ \t]?-[ \t]?[A-Za-z](?![^\W\d_])|(?<!\d)\d{1,5}[A-Z](?![^\W\d_])").expect("regex")
});
static BIG_FRACTION_RE: LazyLock<Regex> =
    LazyLock::new(|| crate::rx::fancy(r"(?<!\d)\d{4,5}[ \t]*/[ \t]*\d{1,4}(?!\d)").expect("regex"));
pub(crate) static UNIT_LINE_RE: LazyLock<Regex> = LazyLock::new(|| {
    crate::rx::fancy(concat!(
        r"(?i)^(?:depto|dpto|departamento|block|blk|torre|casa|piso|of|oficina|local|parcela|lote|sitio|condominio)",
        r"\.?[ \t]*(?:n[°º]\.?[ \t]*)?\d"
    ))
    .expect("regex")
});

// Numeración al comienzo de la línea bajo una calle sin número: «2345», «2345 Providencia», «N° 2345,
// Providencia», «2345 - Providencia», «2345-B, Depto 601». Sólo la parte del domicilio, nunca un campo
// siguiente («Hb=13.2») ni una dosis o un signo vital (revisión de Codex f0619f3 y d36c9be, como Python).
const UNIT_WORDS: &[&str] =
    &["depto", "dpto", "departamento", "block", "blk", "torre", "casa", "piso", "of", "oficina", "local", "interior", "int"];
static HOUSE_PART_RE: LazyLock<Regex> = LazyLock::new(|| {
    crate::rx::fancy(concat!(
        r"^(?P<num>(?:(?i:n[°º]|nro|n[úu]m|#)\.?[ \t]*)?\d{1,5}[A-Za-z]?(?:[ \t]*-[ \t]*[A-Za-z0-9]{1,3}(?![^\W\d_]))?)",
        r"(?P<tail>(?:(?:[ \t]*[,\-–][ \t]*|[ \t]+)(?:(?i:depto|dpto|departamento|block|blk|torre|casa|piso|of|oficina",
        r"|local|interior|int)\.?[ \t]*(?:(?i:n[°º])\.?[ \t]*)?\d{1,5}[A-Za-z]?",
        r"|[A-ZÁÉÍÓÚÑ][^\W\d_]*(?![\w°º⁺₀-₉+]*[ \t]*[=:])))*)"
    ))
    .expect("regex")
});

fn house_part(line: &str) -> Option<String> {
    let v = line.trim();
    let caps = HOUSE_PART_RE.captures(v).ok().flatten()?;
    let all = caps.get(0).expect("match");
    let tail = caps.name("tail").map_or("", |m| m.as_str());
    if tail.is_empty() && !v[all.end()..].trim().is_empty() {
        return None;
    }
    let words: Vec<String> = tail.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).map(norm).collect();
    if let Some(head) = words.iter().find(|w| !UNIT_WORDS.contains(&w.as_str())) {
        if CONTEXT_REJECTS.contains(head) || NON_NAME_NORM.contains(head) {
            return None;
        }
    }
    Some(all.as_str().trim_end_matches([' ', ',', '-', '–']).to_string())
}

/// La línea tiene forma de dirección aunque su primera palabra sea clínica o común (como Python).
fn address_signal(v: &str) -> bool {
    if let Some(cal) = CALENDAR_STREET_RE.captures(v).ok().flatten() {
        let n: u32 = cal.name("n").map_or(0, |m| m.as_str().parse().unwrap_or(0));
        if !(1900..=2100).contains(&n) {
            return true;
        }
    }
    HOUSE_SUFFIX_RE.is_match(v).unwrap_or(false)
        || BIG_FRACTION_RE.is_match(v).unwrap_or(false)
        || UNIT_LINE_RE.is_match(v).unwrap_or(false)
}
const CONT_PARTICLES: &[&str] = &["de", "del", "la", "las", "los", "el", "y"];

// Resto de la línea de un domicilio cortado por un separador: unidad con número o letra, código postal o
// comuna con mayúscula. Se detiene en el primer tramo que no lo sea (como Python).
static TAIL_SEP_RE: LazyLock<Regex> =
    LazyLock::new(|| crate::rx::fancy(r"(?:[ \t]*[|;,][ \t]*|[ \t]+[-–][ \t]+|[ \t]+)").expect("regex"));
static TAIL_PART_RE: LazyLock<Regex> = LazyLock::new(|| {
    crate::rx::fancy(concat!(
        r"(?i:depto|dpto|departamento|block|blk|torre|casa|piso|of|oficina|local|interior|int",
        r"|unidad|parcela|lote|sitio|condominio)\.?(?![^\W\d_])[ \t]*[=:#]?[ \t]*",
        r"(?:(?i:n[°º])\.?[ \t]*)?(?:[A-Za-z]?\d{1,5}[A-Za-z]?|[A-Z])(?![\w])",
        r"|(?i:c\.?[ \t]?p\.?|c[oó]digo[ \t]+postal)(?![^\W\d_])[ \t]*[=:#]?[ \t]*\d{3,8}(?![\w])"
    ))
    .expect("regex")
});
static TAIL_COMMUNE_RE: LazyLock<Regex> = LazyLock::new(|| {
    crate::rx::fancy(concat!(
        r"[A-ZÁÉÍÓÚÑ][^\W\d_]+(?:[ \t]+(?:de|del|la|las|los|el|y|[A-ZÁÉÍÓÚÑ][^\W\d_]+)){0,3}",
        r"(?=[ \t]*(?:$|[|;,]|[ \t]-[ \t]|[ \t]{2}|\t))"
    ))
    .expect("regex")
});
const TAIL_NOT_COMMUNE: &[&str] = &["sin", "con", "no", "por", "en", "para", "se", "muy", "bajo", "sobre"];

fn at(re: &Regex, text: &str, pos: usize) -> Option<(usize, usize)> {
    re.find_from_pos(text, pos).ok().flatten().filter(|m| m.start() == pos).map(|m| (m.start(), m.end()))
}

fn same_line_parts(tail: &str) -> Vec<String> {
    let mut parts = vec![];
    let mut pos = 0;
    while pos < tail.len() {
        let Some((_, start)) = at(&TAIL_SEP_RE, tail, pos) else { break };
        let end = match at(&TAIL_PART_RE, tail, start) {
            Some((_, e)) => e,
            None => {
                let Some((_, e)) = at(&TAIL_COMMUNE_RE, tail, start) else { break };
                let raw: Vec<&str> = tail[start..e].split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).collect();
                let words: Vec<String> =
                    raw.iter().map(|w| norm(w)).filter(|w| !CONT_PARTICLES.contains(&w.as_str())).collect();
                // ninguna palabra clínica o común («Sin Alergias»); una sigla sola no es comuna («HTA»)
                let acronym = raw.len() == 1
                    && raw[0].chars().any(char::is_uppercase)
                    && !raw[0].chars().any(char::is_lowercase);
                if words.is_empty()
                    || TAIL_NOT_COMMUNE.contains(&norm(raw[0]).as_str())
                    || words.iter().any(|w| CONTEXT_REJECTS.contains(w) || NON_NAME_NORM.contains(w))
                    || acronym
                {
                    break;
                }
                e
            }
        };
        parts.push(tail[start..end].to_string());
        pos = end;
    }
    parts
}

/// «sure»: parece el resto de una dirección (palabras y número); «maybe»: sólo palabras (como Python).
fn continuation_kind(line: &str) -> Option<&'static str> {
    let v = line.trim();
    if v.is_empty()
        || v.starts_with('[')
        || CONT_LABEL_RE.is_match(v).unwrap_or(true)
        || CONT_UNIT_RE.is_match(v).unwrap_or(true)
    {
        return None;
    }
    if address_signal(v) {
        return Some("sure");
    }
    if CONT_FRACTION_RE.is_match(v).unwrap_or(true) {
        return None;
    }
    let words: Vec<String> = v.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).map(norm).collect();
    let head = words.iter().find(|w| !CONT_PARTICLES.contains(&w.as_str()))?;
    if CONTEXT_REJECTS.contains(head) || NON_NAME_NORM.contains(head) {
        return None;
    }
    if v.chars().any(|c| c.is_ascii_digit()) {
        Some("sure")
    } else if words.len() >= 2 {
        Some("maybe")
    } else {
        None
    }
}

/// Tipo de vía sin el resto de la dirección («Domicilio: Av.»). Igual que Python.
pub const STREET_PREFIXES: &[&str] = &[
    "av", "avda", "avenida", "calle", "pasaje", "psje", "pje", "camino", "pob", "poblacion", "villa", "jiron", "jr",
    "calzada", "diagonal", "carrera", "cra", "street", "st", "road", "rd", "avenue", "ave",
];

fn street_prefix_only(value: &str) -> bool {
    let words: Vec<String> = value
        .split(|c: char| !c.is_alphabetic())
        .filter(|w| !w.is_empty())
        .map(norm)
        .collect();
    (1..=2).contains(&words.len())
        && words.iter().all(|w| STREET_PREFIXES.contains(&w.as_str()))
        && !value.chars().any(|c| c.is_ascii_digit())
}

fn register_value(knowledge: &mut Knowledge, rule: &LabelRule, value: &str) {
    match rule.kind {
        "name" => {
            // OCR: la primera letra en minúscula ("isabel Soto Núñez").
            let mut chars = value.chars();
            let first: String = chars.next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
            let fixed = first + chars.as_str();
            let tokens = parse_name(&fixed).len();
            if value.chars().next().is_some_and(char::is_lowercase) && parse_name(value).is_empty() && tokens >= 2 {
                // también tal cual: los nombres sólo se buscan con mayúscula inicial
                let raw: Vec<&str> = value.split_whitespace().take(tokens).collect();
                knowledge.add_value(rule.category, &raw.join(" "), None);
                knowledge.add_name(rule.category, &fixed);
            } else if parse_name(value).len() < 2 && !context_person_name(value).is_empty() {
                // en minúscula o con un parentesco delante («Contacto: hermano jürgen müller»)
                let mut loose = context_person_name(value);
                knowledge.add_value(rule.category, &loose, None);
                if let Some((raw, given)) = comma_given_names(value, &loose) {
                    // «paciente: díaz quispe, paula»: el nombre de pila tras la coma (como Python)
                    knowledge.add_value(rule.category, &raw, None);
                    loose = format!("{loose} {given}");
                }
                knowledge.add_name(rule.category, &capitalized(&loose));
            } else {
                knowledge.add_name(rule.category, value);
            }
        }
        "date" => {
            if let Some(date) = match_date(value) {
                knowledge.add_value(rule.category, &date, None);
            }
        }
        "id" => {
            if match_date(value).is_some() {
                return;
            }
            let unglued = GLUED_WORD_RE.replace(value, "");
            let mut best = match ID_VALUE_RE.find(&unglued).ok().flatten() {
                Some(m) if digit_count(m.as_str()) >= 3 => m.as_str().trim_end_matches(['.', '-', '/']).to_string(),
                _ => String::new(),
            };
            let trimmed = value.trim_start_matches([' ', ',', '.', ';', ':']);
            if let Some(s) = SPACED_ID_RE.find(trimmed).ok().flatten() {
                if digit_count(s.as_str()) >= 5.max(digit_count(&best) + 1) {
                    best = s.as_str().to_string(); // el OCR partió el número: se toma completo
                }
            }
            if !best.is_empty() {
                knowledge.add_value(rule.category, &best, None);
            }
        }
        "phone" => {
            for m in find_all(&PHONE_VALUE_RE, value) {
                if digit_count(m.as_str()) >= 7 {
                    knowledge.add_value(rule.category, m.as_str().trim(), None);
                }
            }
        }
        "email" => {
            if let Some(m) = rules::EMAIL_RE.find(value).ok().flatten() {
                knowledge.add_value(rule.category, m.as_str(), None);
            } else if let Some(v) = loose_email(value) {
                knowledge.add_value(rule.category, v, None);
            }
        }
        "address" => {
            if value.chars().any(char::is_alphabetic) && chars(value) >= 3 {
                knowledge.add_value(rule.category, value, None);
            }
        }
        _ => knowledge.add_value(rule.category, value, None),
    }
}

/// Nombres que las reglas identifican como profesionales (se anonimicen o no).
pub fn professional_names(text: &str) -> Vec<String> {
    let mut names: Vec<String> = vec![];
    let opts = Options { anonymize_professionals: true, anonymize_addresses: false, ..Default::default() };
    extract_labeled(text, &opts, &mut |rule, value| {
        if rule.kind == "name" && rule.category == "PROFESSIONAL" {
            names.push(value.to_string());
        }
    });
    for pattern in rules::PROFESSIONAL_PATTERNS.iter() {
        for caps in pattern.captures_iter(text).map_while(Result::ok) {
            names.push(caps.name("name").unwrap().as_str().to_string());
        }
    }
    names.extend(signature_names(text));
    names
}

pub fn build_knowledge(text: &str, opts: &Options) -> Knowledge {
    let mut excluded: HashSet<String> = opts.exclude.iter().map(|v| norm(v)).collect();
    excluded.extend(opts.exclude.iter().map(|v| norm_digits(v)).filter(|v| !v.is_empty()));
    let mut knowledge = Knowledge::new(excluded, &opts.whitelist);

    if opts.only_custom {
        for term in &opts.custom_terms {
            knowledge.add_custom(term);
        }
        return knowledge.compile();
    }

    let labeled_names = extract_labeled(text, opts, &mut |rule, value| register_value(&mut knowledge, rule, value));

    let professionals = professional_names(text);
    knowledge.set_professionals(&professionals);
    if opts.anonymize_professionals {
        for name in &professionals {
            knowledge.add_name("PROFESSIONAL", name);
        }
    }
    for pattern in rules::PERSON_PATTERNS.iter() {
        for caps in pattern.captures_iter(text).map_while(Result::ok) {
            knowledge.add_name("PERSON", caps.name("name").unwrap().as_str());
        }
    }
    // Nombres sin etiqueta (por contexto): nunca un profesional ya reconocido ni dentro del valor
    // de una etiqueta de nombre (la etiqueta manda en su propia línea).
    let sig_of = |raw: &str| -> HashSet<String> {
        parse_name(raw).iter().filter(|t| significant_token(t)).map(|t| norm(t)).collect()
    };
    let pro_tokens: Vec<HashSet<String>> =
        professionals.iter().map(|n| sig_of(n)).filter(|s| !s.is_empty()).collect();
    for pattern in rules::CONTEXT_PERSON_PATTERNS.iter() {
        for caps in pattern.captures_iter(text).map_while(Result::ok) {
            let found = caps.name("name").unwrap();
            if labeled_names.iter().any(|(a, b)| *a <= found.start() && found.start() < *b) {
                continue;
            }
            let name = found.as_str();
            let sig = sig_of(name);
            if !sig.is_empty()
                && !pro_tokens.iter().any(|p| sig.is_subset(p) || sig.intersection(p).count() >= 2)
            {
                knowledge.add_name("PERSON", name);
            }
        }
    }
    for caps in rules::SUBJECT_PERSON_RE.captures_iter(text).map_while(Result::ok) {
        let found = caps.name("name").unwrap();
        let raw = found.as_str();
        // «Marta R0jas»: se valida como «Marta Rojas»; un dígito confundido por palabra, como máximo.
        let clean = rules::OCR_DIGIT_RE
            .replace_all(raw, |c: &fancy_regex::Captures| match &c[0] {
                "0" => "o",
                "1" => "l",
                "5" => "s",
                _ => "b",
            })
            .into_owned();
        let damaged = clean != raw;
        let digits_in = |w: &str| rules::OCR_DIGIT_RE.find_iter(w).map_while(Result::ok).count();
        if damaged
            && raw.split_whitespace().any(|w| {
                let (n, len) = (digits_in(w), w.chars().count());
                n > 1 || (n > 0 && (len < 4 || len - n < 3))
            })
        {
            continue; // «A1c», «R00jas»: no es una letra confundida en un nombre
        }
        let tokens: Vec<String> = parse_name(&clean).iter().map(|t| norm(t)).collect();
        if tokens.len() < 2
            || tokens.iter().any(|t| {
                CONTEXT_REJECTS.contains(t) || NON_NAME_NORM.contains(t) || SUBJECT_NOT_NAME.contains(&t.as_str())
            })
            || labeled_names.iter().any(|(a, b)| *a <= found.start() && found.start() < *b)
        {
            continue;
        }
        let sig = sig_of(&clean);
        if !sig.is_empty() && !pro_tokens.iter().any(|p| sig.is_subset(p) || sig.intersection(p).count() >= 2) {
            if damaged {
                // La forma dañada se oculta tal cual, y también cada palabra dañada sola («R0jas» repetido).
                // El nombre leído («Marta Rojas») se busca en todo el documento; «1» puede ser «l» o «i».
                knowledge.add_value("PERSON", raw, None);
                for w in raw.split_whitespace().filter(|w| digits_in(w) > 0) {
                    knowledge.add_value("PERSON", w, None);
                }
                knowledge.add_name("PERSON", &clean);
                if raw.contains('1') {
                    let alt = rules::OCR_DIGIT_RE
                        .replace_all(raw, |c: &fancy_regex::Captures| match &c[0] {
                            "0" => "o",
                            "1" => "i",
                            "5" => "s",
                            _ => "b",
                        })
                        .into_owned();
                    knowledge.add_name("PERSON", &alt);
                }
            } else {
                knowledge.add_name("PERSON", raw);
            }
        }
    }
    // Persona tras un contexto fuerte (familiar, acompañante, contacto de emergencia...), con o
    // sin mayúsculas y aunque el nombre no sea conocido (igual que Python).
    for m in rules::PERSON_CONTEXT_RE.find_iter(text).map_while(Result::ok) {
        let line_end = text[m.end()..].find('\n').map(|i| m.end() + i);
        let mut rest = &text[m.end()..line_end.unwrap_or(text.len())];
        if rest.trim_matches(&[' ', '\t', ':', ','][..]).is_empty() {
            if let Some(le) = line_end {
                let nxt = text[le + 1..].find('\n').map_or(text.len(), |i| le + 1 + i);
                rest = &text[le + 1..nxt];
            }
        }
        let name = context_person_name(rest);
        if name.is_empty() || labeled_names.iter().any(|(a, b)| *a <= m.end() && m.end() < *b) {
            continue;
        }
        let fixed = capitalized(&name);
        let sig = sig_of(&fixed);
        if !sig.is_empty() && !pro_tokens.iter().any(|p| sig.is_subset(p) || sig.intersection(p).count() >= 2) {
            knowledge.add_value("PERSON", &name, None);
            knowledge.add_name("PERSON", &fixed);
        }
    }
    // Listado de camas: el campo tras «Cama N:» es el paciente si tiene forma de nombre (como Python).
    for m in rules::BED_ROSTER_RE.find_iter(text).map_while(Result::ok) {
        let line_end = text[m.end()..].find('\n').map_or(text.len(), |i| m.end() + i);
        let mut field = cut_value(&text[m.end()..line_end], false);
        if let Some(cut) = rules::BED_FIELD_END_RE.find(&field).ok().flatten() {
            field.truncate(cut.start());
        }
        let field = field.trim_end_matches(&[' ', '\t', ',', '.', ';'][..]);
        let clinical = field.split_whitespace().any(|w| {
            let key = norm(w.trim_matches(&['.', ',', ';', ':', '(', ')'][..]));
            CONTEXT_REJECTS.contains(&key) || CLINICAL_WORD_RE.is_match(&key).unwrap_or(false)
        });
        if clinical {
            continue; // «Cama 7: Post operado colecistectomía»
        }
        let mut name = context_person_name(field);
        if name.is_empty() || labeled_names.iter().any(|(a, b)| *a <= m.end() && m.end() < *b) {
            continue;
        }
        let mut raw = name.clone();
        if let Some((r, given)) = comma_given_names(field, &name) {
            raw = r;
            name = format!("{name} {given}");
        }
        let fixed = capitalized(&name);
        let sig = sig_of(&fixed);
        if !sig.is_empty() && !pro_tokens.iter().any(|p| sig.is_subset(p) || sig.intersection(p).count() >= 2) {
            knowledge.add_value("PATIENT", &raw, None);
            knowledge.add_name("PATIENT", &fixed);
        }
    }
    if identifiers::resolver_region(&opts.region).is_some() {
        for hit in identifiers::contextuales(text) {
            let (category, label) = identifier_category(&hit.etiqueta);
            knowledge.add_value(category, &hit.texto, label);
        }
    }
    if chile_active(&opts.region) {
        // RUT deteriorado por el OCR o sin formato: se oculta también su forma normal.
        for cand in crate::rut_ocr::find(text) {
            knowledge.add_value("ID", &cand.canonical, Some("RUN_CL"));
            if cand.raw.contains('\n') {
                // partido entre líneas: cada trozo también (se redacta por línea)
                for piece in cand.raw.split('\n') {
                    if piece.chars().filter(|c| c.is_ascii_digit()).count() >= 3 {
                        knowledge.add_value("ID", piece.trim(), Some("RUN_CL"));
                    }
                }
            }
        }
    }
    for term in &opts.custom_terms {
        knowledge.add_custom(term);
    }
    knowledge.compile()
}

fn identifier_category(etiqueta: &str) -> (&'static str, Option<&str>) {
    if etiqueta == "FICHA_CLINICA" { ("RECORD", None) } else { ("ID", Some(etiqueta)) }
}

fn localized_label(specific: &str, lang: &str) -> String {
    match (specific, lang) {
        ("PASAPORTE", "en") => "PASSPORT".into(),
        ("NUMERO", "en") => "NUMBER".into(),
        _ => specific.into(),
    }
}

// --------------------------------------------------------------------------- redacción

/// Regex de literales, tabla de búsqueda y función de clave.
type LiteralTable<'a> = (&'a Option<Regex>, &'a HashMap<String, Vec<usize>>, fn(&str) -> String);

#[derive(Debug, Clone)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub category: String,
    pub key: String,
    pub label: Option<String>,
    pub rank: u8,
}

static DIGIT_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"\d").unwrap());
static URL_HINT_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"(?i)www\.|https?://").unwrap());
static JOINABLE_GAP: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"(?i)^[\s,]*(?:(?:de|del|la|las|los|y|e|van|von|da|di)[\s,]+)*$").unwrap()
});

#[derive(Debug, Clone, Serialize)]
pub struct Entity {
    pub category: String,
    pub placeholder: String,
    pub values: Vec<String>,
    pub count: usize,
}

pub struct Redactor {
    knowledge: Knowledge,
    opts: Options,
    lang: String,
    countries: Option<HashSet<String>>,
    chile: bool,
    numbers: HashMap<(String, String), usize>,
    per_category: HashMap<String, usize>,
    report: Vec<Entity>,
    report_index: HashMap<String, usize>,
}

fn upper_first(text: &str) -> bool {
    text.chars().next().is_some_and(char::is_uppercase)
}

impl Redactor {
    pub fn new(knowledge: Knowledge, opts: Options, lang: &str) -> Self {
        let lang = if lang::SUPPORTED_LANGUAGES.contains(&lang) { lang } else { "es" };
        Redactor {
            countries: identifiers::resolver_region(&opts.region),
            chile: chile_active(&opts.region),
            knowledge,
            opts,
            lang: lang.into(),
            numbers: HashMap::new(),
            per_category: HashMap::new(),
            report: vec![],
            report_index: HashMap::new(),
        }
    }

    pub fn placeholder(&mut self, category: &str, key: &str, specific: Option<&str>) -> String {
        let label = match specific {
            Some(s) => localized_label(s, &self.lang),
            None => lang::placeholder(&self.lang, category).map_or_else(|| category.to_string(), String::from),
        };
        if self.opts.replacement_style == "tag" {
            return format!("[{label}]");
        }
        let number_key = (label.clone(), key.to_string());
        if !self.numbers.contains_key(&number_key) {
            let n = self.per_category.entry(label.clone()).or_default();
            *n += 1;
            self.numbers.insert(number_key.clone(), *n);
        }
        format!("[{label}_{}]", self.numbers[&number_key])
    }

    fn literal_spans(&self, text: &str, spans: &mut Vec<Span>) {
        let kn = &self.knowledge;
        let span_for = |start, end, lit: &Literal| Span {
            start,
            end,
            category: lit.category.clone(),
            key: lit.key.clone(),
            label: lit.label.clone(),
            rank: if lit.label.is_some() { 1 } else { 2 },
        };
        for matcher in [&kn.term_matcher, &kn.digit_matcher].into_iter().flatten() {
            for (start, end, candidates) in matcher.find(text) {
                let upper = upper_first(&text[start..]);
                if let Some(lit) =
                    candidates.iter().map(|&i| &kn.literals[i]).find(|l| !(l.name_token && !upper))
                {
                    spans.push(span_for(start, end, lit));
                }
            }
        }
        let tables: [LiteralTable; 2] =
            [(&kn.text_re, &kn.text_lookup, lookup_key), (&kn.digit_re, &kn.digit_lookup, norm_digits)];
        for (regex, table, keyfn) in tables {
            let Some(regex) = regex else { continue };
            for m in find_all(regex, text) {
                let found = m.as_str();
                let Some(ids) = table.get(&keyfn(found)) else { continue };
                if let Some(lit) = ids.iter().map(|&i| &kn.literals[i]).find(|l| !(l.name_token && !upper_first(found))) {
                    spans.push(span_for(m.start(), m.end(), lit));
                }
            }
        }
    }

    fn find_spans(&self, text: &str) -> Vec<Span> {
        let mut spans = vec![];
        self.literal_spans(text, &mut spans);
        if self.opts.only_custom {
            return spans;
        }
        let has_digit = DIGIT_RE.is_match(text);
        if text.contains('@') {
            self.pattern_spans(text, &mut spans, &rules::EMAIL_RE, "EMAIL", false);
        }
        if URL_HINT_RE.is_match(text) {
            self.pattern_spans(text, &mut spans, &rules::URL_RE, "URL", false);
        }
        if has_digit {
            self.digit_spans(text, &mut spans);
        }
        if (self.countries.is_some() || self.opts.aggressive_numbers)
            && (rules::ID_CANDIDATE_RE.is_match(text).unwrap_or(false) || (has_digit && self.chile))
        {
            self.identifier_spans(text, &mut spans);
        }
        let mut spans = self.professional_context(text, spans);
        if let Some(wl) = &self.knowledge.whitelist_re {
            if !spans.is_empty() {
                let allowed: Vec<(usize, usize)> = find_all(wl, text).map(|m| (m.start(), m.end())).collect();
                if !allowed.is_empty() {
                    spans.retain(|s| !allowed.iter().any(|(a, b)| *a <= s.start && s.end <= *b));
                }
            }
        }
        spans
    }

    /// Un apellido compartido con el paciente dentro del nombre de un profesional no se oculta
    /// como [PACIENTE]: queda visible o, si se anonimizan profesionales, lleva su marcador.
    fn professional_context(&self, text: &str, spans: Vec<Span>) -> Vec<Span> {
        if !spans.iter().any(|s| is_name_category(&s.category) && s.category != "PROFESSIONAL") {
            return spans;
        }
        let mut ranges: Vec<(usize, usize)> = vec![];
        for pattern in rules::PROFESSIONAL_PATTERNS.iter() {
            for caps in pattern.captures_iter(text).map_while(Result::ok) {
                let n = caps.name("name").unwrap();
                ranges.push((n.start(), n.end()));
            }
        }
        if let Some(pro) = &self.knowledge.professional_re {
            ranges.extend(find_all(pro, text).map(|m| (m.start(), m.end())));
        }
        if ranges.is_empty() {
            return spans;
        }
        let mut out = vec![];
        for span in spans {
            let inside = is_name_category(&span.category)
                && span.category != "PROFESSIONAL"
                && text[span.start..span.end].split_whitespace().count() == 1
                && ranges.iter().any(|(a, b)| *a <= span.start && span.end <= *b);
            if !inside {
                out.push(span);
            } else if self.opts.anonymize_professionals {
                match self.knowledge.professional_key(&text[span.start..span.end]) {
                    Some(key) => out.push(Span { category: "PROFESSIONAL".into(), key, label: None, ..span }),
                    None => out.push(span),
                }
            }
        }
        out
    }

    fn pattern_spans(&self, text: &str, spans: &mut Vec<Span>, regex: &Regex, category: &str, digits: bool) {
        for m in find_all(regex, text) {
            let value = m.as_str();
            if self.knowledge.is_excluded(value) {
                continue;
            }
            let canon = if digits { norm_digits(value) } else { norm(value) };
            spans.push(Span {
                start: m.start(),
                end: m.end(),
                category: category.into(),
                key: format!("{category}:{canon}"),
                label: None,
                rank: 2,
            });
        }
    }

    fn digit_spans(&self, text: &str, spans: &mut Vec<Span>) {
        if rules::IP_HINT_RE.is_match(text).unwrap_or(false) {
            self.pattern_spans(text, spans, &rules::IP_RE, "IP", false);
        }
        if rules::ID_CANDIDATE_RE.is_match(text).unwrap_or(false) {
            for regex in rules::ID_PATTERNS.iter() {
                self.pattern_spans(text, spans, regex, "ID", true);
            }
            if self.chile {
                self.pattern_spans(text, spans, &rules::MOBILE_CL_RE, "PHONE", true);
            }
            for regex in rules::PHONE_PATTERNS.iter() {
                self.pattern_spans(text, spans, regex, "PHONE", true);
            }
        }
        if self.opts.anonymize_addresses {
            for regex in rules::ADDRESS_PATTERNS.iter() {
                self.pattern_spans(text, spans, regex, "ADDRESS", false);
            }
        }
        if self.opts.anonymize_all_dates {
            for regex in rules::DATE_PATTERNS.iter() {
                self.pattern_spans(text, spans, regex, "DATE", false);
            }
        }
    }

    fn identifier_spans(&self, text: &str, spans: &mut Vec<Span>) {
        let mut hits: Vec<Hallazgo> = match &self.countries {
            Some(c) => identifiers::estructurales(text, c),
            None => vec![],
        };
        if self.opts.aggressive_numbers {
            hits.extend(identifiers::agresivos(text));
        }
        if self.chile {
            hits.extend(crate::rut_ocr::find(text).into_iter().map(|c| Hallazgo {
                inicio: c.start,
                fin: c.end,
                texto: c.canonical,
                etiqueta: "RUN_CL".into(),
                capa: "estructural",
            }));
        }
        for hit in hits {
            if self.knowledge.is_excluded(&hit.texto) {
                continue;
            }
            let (category, label) = identifier_category(&hit.etiqueta);
            spans.push(Span {
                start: hit.inicio,
                end: hit.fin,
                category: category.into(),
                key: format!("{category}:{}", norm_digits(&hit.texto)),
                label: label.map(String::from),
                rank: if hit.capa == "agresiva" { 3 } else { 0 },
            });
        }
    }

    fn resolve(text: &str, mut spans: Vec<Span>) -> Vec<Span> {
        // A igual longitud gana lo más específico; la capa agresiva siempre pierde.
        spans.sort_by_key(|s| {
            (
                std::cmp::Reverse(chars(&text[s.start..s.end])),
                s.rank >= 3,
                category_priority(&s.category),
                s.rank,
                s.start,
            )
        });
        let mut chosen: Vec<Span> = vec![];
        for span in spans {
            let mut overlapping: Vec<(usize, usize)> =
                chosen.iter().filter(|c| span.start < c.end && c.start < span.end).map(|c| (c.start, c.end)).collect();
            if overlapping.is_empty() {
                chosen.push(span);
                continue;
            }
            // El que pierde no se descarta entero: lo que queda fuera del ganador también es un dato.
            overlapping.sort();
            overlapping.push((span.end, span.end));
            let mut at = span.start;
            for (cs, ce) in overlapping {
                let stop = cs.min(span.end);
                let piece = if at < stop { &text[at..stop] } else { "" };
                let lead = piece.len() - piece.trim_start_matches(|c: char| !c.is_alphanumeric()).len();
                let body = piece.trim_matches(|c: char| !c.is_alphanumeric());
                if body.chars().count() >= 2 {
                    let a = at + lead;
                    chosen.push(Span { start: a, end: a + body.len(), ..span.clone() });
                }
                at = at.max(ce);
            }
        }
        chosen.sort_by_key(|s| s.start);
        chosen
    }

    fn merge_names(text: &str, spans: Vec<Span>) -> Vec<Span> {
        let mut merged: Vec<Span> = vec![];
        for span in spans {
            if let Some(last) = merged.last_mut() {
                if is_name_category(&span.category)
                    && last.key == span.key
                    && JOINABLE_GAP.is_match(&text[last.end..span.start])
                {
                    *last = Span { start: last.start, label: None, rank: 2, ..span };
                    continue;
                }
            }
            merged.push(span);
        }
        merged
    }

    fn spans(&self, text: &str) -> Vec<Span> {
        Self::merge_names(text, Self::resolve(text, self.find_spans(text)))
    }

    /// Tramos a ocultar (inicio, fin en bytes, marcador), sin tocar el reporte (PDF censurado).
    pub fn locate(&mut self, text: &str) -> Vec<(usize, usize, String)> {
        if text.trim().is_empty() {
            return vec![];
        }
        self.spans(text)
            .into_iter()
            .map(|s| {
                let p = self.placeholder(&s.category, &s.key, s.label.as_deref());
                (s.start, s.end, p)
            })
            .collect()
    }

    pub fn redact(&mut self, text: &str) -> String {
        if text.trim().is_empty() {
            return text.to_string();
        }
        let spans = self.spans(text);
        if spans.is_empty() {
            return text.to_string();
        }
        let mut out = String::with_capacity(text.len());
        let mut pos = 0;
        for span in spans {
            let replacement = self.placeholder(&span.category, &span.key, span.label.as_deref());
            out.push_str(&text[pos..span.start]);
            out.push_str(&replacement);
            pos = span.end;
            let report_key = if self.opts.replacement_style != "tag" {
                replacement.clone()
            } else {
                format!("{replacement}|{}", span.key)
            };
            let i = *self.report_index.entry(report_key).or_insert_with(|| {
                self.report.push(Entity {
                    category: span.category.clone(),
                    placeholder: replacement.clone(),
                    values: vec![],
                    count: 0,
                });
                self.report.len() - 1
            });
            let entry = &mut self.report[i];
            entry.count += 1;
            let clean = text[span.start..span.end].split_whitespace().collect::<Vec<_>>().join(" ");
            if !entry.values.contains(&clean) {
                entry.values.push(clean);
            }
        }
        out.push_str(&text[pos..]);
        out
    }

    pub fn entities(&self) -> Vec<Entity> {
        let mut items = self.report.clone();
        items.sort_by(|a, b| {
            (category_priority(&a.category), &a.placeholder).cmp(&(category_priority(&b.category), &b.placeholder))
        });
        items
    }

    /// Idioma de los marcadores ("es" o "en").
    pub fn lang(&self) -> &str {
        &self.lang
    }

    /// Regex de la lista de excepciones (el PDF censurado no tapa lo que está dentro de ella).
    pub fn whitelist_re(&self) -> Option<&Regex> {
        self.knowledge.whitelist_re.as_ref()
    }

    pub fn entities_json(&self) -> Value {
        json!(self.entities())
    }
}
