//! Identificadores personales por país (port de `identifiers.py` + `country_rules.py`).
//!
//! Tres capas: estructurales (formato propio + dígito verificador), contextuales (palabra
//! clave + valor) y agresiva (>= 7 dígitos). Las reglas son los mismos JSON de Python,
//! incrustados en el binario (ver `build.rs`).

use crate::validators::{self, Validator};
use fancy_regex::Regex;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

include!(concat!(env!("OUT_DIR"), "/rules_data.rs"));

const B: &str = r"(?<![A-Za-z0-9])";
const E: &str = r"(?![A-Za-z0-9])";

pub struct Pattern {
    pub label: String,
    pub country: String,
    pub name: String,
    pub regex: Regex,
    pub validator: Option<Validator>,
}

pub struct Rules {
    pub patterns: Vec<Pattern>,
    pub country_codes: HashMap<String, Vec<String>>,
    pub regions: Vec<(String, Vec<String>)>,
    contextual_ci: Regex,
    contextual_cs: Regex,
    label_rules: Vec<(Regex, String)>,
}

#[derive(Deserialize)]
struct RawPattern {
    label: String,
    name: String,
    regex: String,
    validator: Option<String>,
    #[serde(default)]
    flags: Vec<String>,
}

#[derive(Deserialize)]
struct RawCountry {
    country: String,
    codes: Vec<String>,
    #[serde(default)]
    macros: HashMap<String, String>,
    #[serde(default)]
    patterns: Vec<RawPattern>,
    #[serde(default)]
    keywords: HashMap<String, Vec<String>>,
}

fn compile(pattern: &str, where_: &str) -> Regex {
    crate::rx::fancy(pattern).unwrap_or_else(|e| panic!("{where_}: expresión regular inválida ({e})"))
}

fn expand_macros(regex: &str, macros: &HashMap<String, String>, where_: &str) -> String {
    static MACRO_RE: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"\$\{([A-Za-z_][A-Za-z0-9_]*)\}").unwrap());
    MACRO_RE
        .replace_all(regex, |c: &regex::Captures| {
            macros.get(&c[1]).cloned().unwrap_or_else(|| panic!("{where_}: macro desconocida ${{{}}}", &c[1]))
        })
        .into_owned()
}

fn push_unique(list: &mut Vec<String>, items: impl IntoIterator<Item = String>) {
    for item in items {
        if !list.contains(&item) {
            list.push(item);
        }
    }
}

fn sorted_alternation(keywords: &[String]) -> String {
    let mut sorted = keywords.to_vec();
    crate::normalize::by_length_desc(&mut sorted);
    sorted.join("|")
}

const SEP: &str = r"(?i:\s*(?:n[°ºo]\.?|nro\.?|n[uú]m(?:ero)?\.?|number|#|:|=|-)\s*)*\s*";
const VALOR: &str = r"[A-Za-z0-9](?:[A-Za-z0-9]|[./-](?=[A-Za-z0-9])|[ \t](?=\d)){3,24}";

fn contextual(kw: &str, first: &str) -> Regex {
    let pattern = format!(r"(?={first}){B}(?P<kw>{kw})\.?{E}{SEP}(?P<valor>{VALOR})(?![A-Za-z0-9])");
    compile(&pattern.replace(r"\s", r"[ \t]"), "contextual")
}

pub static RULES: LazyLock<Rules> = LazyLock::new(load);

fn load() -> Rules {
    let ctx: Value = serde_json::from_str(CONTEXTUAL).expect("contextual.json");
    let strings = |v: &Value| -> Vec<String> {
        v.as_array().into_iter().flatten().filter_map(|s| s.as_str().map(String::from)).collect()
    };
    let mut keywords_ci = strings(&ctx["keywords_ci"]);
    let mut keywords_cs = strings(&ctx["keywords_cs"]);
    let label_rules = ctx["label_rules"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| (compile(r["match"].as_str().unwrap(), "label_rules"), r["label"].as_str().unwrap().to_string()))
        .collect();

    // regions.json: el orden del archivo (serde_json ordena las claves de un objeto).
    let regions_raw: Value = serde_json::from_str(REGIONS).expect("regions.json");
    let order = ["latam", "north_america", "europe", "asia"];
    let mut regions: Vec<(String, Vec<String>)> = regions_raw
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), strings(v)))
        .collect();
    regions.sort_by_key(|(k, _)| order.iter().position(|o| o == k).unwrap_or(usize::MAX));

    let mut patterns = Vec::new();
    let mut country_codes = HashMap::new();
    for (file, raw) in COUNTRY_FILES {
        let data: RawCountry = serde_json::from_str(raw).unwrap_or_else(|e| panic!("{file}: {e}"));
        let mut macros: HashMap<String, String> = HashMap::from([("B".into(), B.into()), ("E".into(), E.into())]);
        macros.extend(data.macros);
        for (i, p) in data.patterns.into_iter().enumerate() {
            let where_ = format!("{file}: patterns[{i}]");
            let mut regex = expand_macros(&p.regex, &macros, &where_);
            if p.flags.iter().any(|f| f == "IGNORECASE") {
                regex = format!("(?i){regex}");
            }
            let validator = p.validator.as_deref().map(|v| {
                validators::get(v).unwrap_or_else(|| panic!("{where_}: validador desconocido {v:?}"))
            });
            patterns.push(Pattern {
                label: p.label,
                country: data.country.clone(),
                name: p.name,
                regex: compile(&regex, &where_),
                validator,
            });
        }
        if let Some(k) = data.keywords.get("ci") {
            push_unique(&mut keywords_ci, k.iter().cloned());
        }
        if let Some(k) = data.keywords.get("cs") {
            push_unique(&mut keywords_cs, k.iter().cloned());
        }
        country_codes.insert(data.country, data.codes);
    }
    let (ci, cs) = (dedupe(keywords_ci), dedupe(keywords_cs));
    Rules {
        patterns,
        country_codes,
        regions,
        contextual_ci: contextual(&sorted_alternation(&ci), "[a-z]"),
        contextual_cs: contextual(&sorted_alternation(&cs), "[A-Z]"),
        label_rules,
    }
}

fn dedupe(items: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    push_unique(&mut out, items);
    out
}

/// Países activos: `None` = capa desactivada; `Some(vacío)` = todos.
pub fn resolver_region(region: &str) -> Option<HashSet<String>> {
    let region = region.trim();
    if region.is_empty() || region == "general" {
        return None;
    }
    if region == "all" {
        return Some(HashSet::new());
    }
    if let Some((_, codes)) = RULES.regions.iter().find(|(k, _)| k == region) {
        return Some(codes.iter().cloned().collect());
    }
    Some(HashSet::from([region.to_uppercase()]))
}

/// Código de país -> formatos estructurales validados (para la interfaz).
pub fn formatos_por_pais() -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for p in &RULES.patterns {
        for code in RULES.country_codes.get(&p.country).into_iter().flatten() {
            if code == "*" {
                continue;
            }
            let pos = out.iter().position(|(c, _)| c == code).unwrap_or_else(|| {
                out.push((code.clone(), vec![]));
                out.len() - 1
            });
            if !out[pos].1.contains(&p.name) {
                out[pos].1.push(p.name.clone());
            }
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hallazgo {
    pub inicio: usize,
    pub fin: usize,
    pub texto: String,
    pub etiqueta: String,
    pub capa: &'static str, // estructural | contextual | agresiva
}

fn applies(p: &Pattern, paises: &HashSet<String>) -> bool {
    if paises.is_empty() {
        return true;
    }
    let codes = RULES.country_codes.get(&p.country);
    codes.is_some_and(|c| c.iter().any(|x| x == "*" || paises.contains(x)))
}

pub fn estructurales(texto: &str, paises: &HashSet<String>) -> Vec<Hallazgo> {
    let mut out = Vec::new();
    for p in RULES.patterns.iter().filter(|p| applies(p, paises)) {
        for m in p.regex.find_iter(texto).map_while(Result::ok) {
            if let Some(v) = p.validator {
                if !validators::check(v, m.as_str()) {
                    continue;
                }
            }
            out.push(Hallazgo {
                inicio: m.start(),
                fin: m.end(),
                texto: m.as_str().into(),
                etiqueta: p.label.clone(),
                capa: "estructural",
            });
        }
    }
    out
}

static FECHA: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"^(?:\d{1,2}[.\-/]\d{1,2}[.\-/]\d{2,4}|\d{4}[.\-/]\d{1,2}[.\-/]\d{1,2})$").unwrap()
});

fn etiqueta_contextual(kw: &str) -> String {
    let k = kw.trim().to_lowercase();
    for (re, label) in &RULES.label_rules {
        if re.is_match(&k).unwrap_or(false) {
            return label.clone();
        }
    }
    static NO_ALNUM: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"[^A-Z0-9]+").unwrap());
    let upper = NO_ALNUM.replace_all(&kw.trim().to_uppercase(), "_").trim_matches('_').to_string();
    format!("ID_{}", upper.chars().take(20).collect::<String>())
}

fn digit_count(s: &str) -> usize {
    s.chars().filter(|c| c.is_ascii_digit()).count()
}

pub fn contextuales(texto: &str) -> Vec<Hallazgo> {
    let lowered = crate::rules::lower_same_length(texto);
    let mut caps: Vec<(usize, usize, usize, usize)> = Vec::new(); // kw y valor
    for (re, haystack) in [(&RULES.contextual_ci, lowered.as_str()), (&RULES.contextual_cs, texto)] {
        for c in re.captures_iter(haystack).map_while(Result::ok) {
            let (kw, valor) = (c.name("kw").unwrap(), c.name("valor").unwrap());
            caps.push((kw.start(), kw.end(), valor.start(), valor.end()));
        }
    }
    let mut out = Vec::new();
    for (ks, ke, vs, ve) in caps {
        let valor = texto[vs..ve].trim_end_matches(['.', '-', '/', ' ']);
        if digit_count(valor) < 4 || FECHA.is_match(valor) {
            continue;
        }
        out.push(Hallazgo {
            inicio: vs,
            fin: vs + valor.len(),
            texto: valor.into(),
            etiqueta: etiqueta_contextual(&texto[ks..ke]),
            capa: "contextual",
        });
    }
    out
}

static AGRESIVO: LazyLock<Regex> =
    LazyLock::new(|| compile(&format!(r"{B}\d(?:\d|[.\- ](?=\d)){{6,}}\d?{E}"), "agresivo"));

pub fn agresivos(texto: &str) -> Vec<Hallazgo> {
    AGRESIVO
        .find_iter(texto)
        .map_while(Result::ok)
        .filter(|m| !FECHA.is_match(m.as_str()) && digit_count(m.as_str()) >= 7)
        .map(|m| Hallazgo {
            inicio: m.start(),
            fin: m.end(),
            texto: m.as_str().into(),
            etiqueta: "NUMERO".into(),
            capa: "agresiva",
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_load_like_python() {
        assert_eq!(RULES.patterns.len(), 34);
        assert!(resolver_region("general").is_none());
        assert!(resolver_region("all").unwrap().is_empty());
        assert!(resolver_region("latam").unwrap().contains("CL"));
        assert_eq!(resolver_region("cl").unwrap(), HashSet::from(["CL".to_string()]));
    }

    #[test]
    fn layers() {
        let hits = estructurales("Paciente RUN 12.345.678-5 y 12.345.678-4", &HashSet::from(["CL".into()]));
        assert_eq!(hits.iter().map(|h| h.texto.as_str()).collect::<Vec<_>>(), vec!["12.345.678-5"]);
        let ctx = contextuales("Pasaporte: AB123456, ficha 778201");
        let labels: Vec<(&str, &str)> = ctx.iter().map(|h| (h.texto.as_str(), h.etiqueta.as_str())).collect();
        assert!(labels.contains(&("AB123456", "PASAPORTE")));
        assert!(labels.contains(&("778201", "FICHA_CLINICA")));
        assert_eq!(agresivos("cuenta 123 456 789 y 01-02-2020")[0].texto, "123 456 789");
    }
}
