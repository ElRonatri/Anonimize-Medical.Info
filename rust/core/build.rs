//! Incrusta las reglas por país (backend/anonymizer/data/identifiers) en el binario: la app
//! no depende de archivos sueltos y usa exactamente las mismas reglas que la versión Python.

use std::fs;
use std::path::PathBuf;

fn main() {
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../backend/anonymizer/data/identifiers");
    println!("cargo:rerun-if-changed={}", data.display());
    let mut countries: Vec<PathBuf> = fs::read_dir(data.join("countries"))
        .expect("faltan las reglas por país")
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    countries.sort(); // mismo orden que sorted(glob) en Python
    let mut out = String::from("pub const COUNTRY_FILES: &[(&str, &str)] = &[\n");
    for path in &countries {
        let name = path.file_name().unwrap().to_string_lossy();
        out += &format!("    ({name:?}, include_str!({:?})),\n", path.canonicalize().unwrap());
    }
    out += "];\n";
    for (name, file) in [("CONTEXTUAL", "contextual.json"), ("REGIONS", "regions.json")] {
        out += &format!("pub const {name}: &str = include_str!({:?});\n", data.join(file).canonicalize().unwrap());
    }
    fs::write(PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("rules_data.rs"), out).unwrap();
}
