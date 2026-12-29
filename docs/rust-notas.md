# Notas de la reescritura en Rust (para revisar al final)

Rama `claude/tauri-rust`. Plan: `docs/plan-rust.md`. Una entrada por parte.

## Parte 0 · Base y pruebas doradas

- `scripts/golden_rust.py` corre toda la suite de pytest y graba cada llamada al motor
  (documento, opciones, salida de Python) en `rust/golden/corpus.jsonl` (106 casos, 1,6 MB).
- El corpus **no** se regenera en el CI: depende del OCR instalado (los PDF escaneados cambian
  con la versión de Tesseract). Se regenera a mano tras cambiar el motor Python.
- `rust/core`: documento, idioma, render y todas las regex de `rules.py`.
  Render e idioma ya dan igual que Python en los 106 casos.
- Posiciones en bytes UTF-8 (Python usa caracteres). `lower_same_length` conserva bytes.
- Crates: serde/serde_json, regex (MIT/Apache), fancy-regex (MIT; lookbehind como Python),
  aho-corasick (MIT/Unlicense), unicode-normalization (MIT/Apache). Todo Rust puro.

### Para decidir después
- `\s` difiere en 4 caracteres de control (U+001C–U+001F): Python los cuenta como espacio y
  Rust no. No aparece en documentos reales.
- `isalpha`/`isupper` de Python vs `is_alphabetic`/`is_uppercase` de Rust: iguales en letras
  latinas; pueden diferir en otros alfabetos.

## Parte 1 · Motor de anonimización

- Nuevos módulos: `validators`, `normalize`, `identifiers` (reglas JSON embebidas en el binario
  con `build.rs`), `fastmatch` (Aho-Corasick), `detector`, `pipeline`, `rx`.
- **Los 106 casos dorados dan igual que Python**: texto, idioma y entidades.
- Motor "auto" como Python: regex combinada con menos de 100 términos, Aho-Corasick desde 100.
- Tiempo: el caso más pesado (28 000 caracteres) tarda unos 250 ms en release.
- `cargo run --release --example timing` muestra el tiempo y el resultado por caso.

### Hallazgo: límite de retrocesos de fancy-regex
- fancy-regex corta una búsqueda tras 1 millón de retrocesos (Python no tiene límite).
  En textos largos la regex combinada de etiquetas llegaba a ese número y el iterador
  repetía el error para siempre (el programa se colgaba).
- Arreglo en `rx.rs`: límite de 1000 millones y los iteradores paran ante un error
  (`map_while`) en vez de repetirlo. Con eso, 40 000 caracteres en ~18 ms.

### Para decidir después
- `ANONIMIZE_RULES_DIR` (reglas externas) todavía no existe en Rust: las reglas vienen
  embebidas. ¿Hace falta cargar reglas propias del usuario?
- NER (spaCy) no está; `ner.used` siempre es `false` (parte 7).
