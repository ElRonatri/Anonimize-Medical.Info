//! Construcción de regex con lookaround (fancy-regex) con el comportamiento de Python.
//!
//! fancy-regex corta una búsqueda tras 1 millón de retrocesos (Python no tiene límite): en un
//! texto largo con pocas coincidencias se llega a ese número sumando todas las posiciones,
//! y el iterador devolvía el mismo error sin avanzar. Aquí el límite es mucho mayor y los
//! iteradores terminan ante un error en lugar de repetirlo.

use fancy_regex::{Regex, RegexBuilder};

const BACKTRACK_LIMIT: usize = 1_000_000_000;

pub fn fancy(pattern: &str) -> Result<Regex, Box<fancy_regex::Error>> {
    RegexBuilder::new(pattern).backtrack_limit(BACKTRACK_LIMIT).build().map_err(Box::new)
}

pub fn find_all<'r, 't>(regex: &'r Regex, text: &'t str) -> impl Iterator<Item = fancy_regex::Match<'t>> + use<'r, 't> {
    regex.find_iter(text).map_while(Result::ok)
}

pub fn captures_all<'r, 't>(
    regex: &'r Regex,
    text: &'t str,
) -> impl Iterator<Item = fancy_regex::Captures<'t>> + use<'r, 't> {
    regex.captures_iter(text).map_while(Result::ok)
}
