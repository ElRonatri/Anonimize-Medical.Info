# Plan: Anonimize Medical en Tauri + Rust

Meta: la misma app de hoy, pero con ventana Tauri y todo el motor en Rust (sin Python).
La interfaz React se mantiene igual: sólo cambia el puente (`frontend/src/api.js`).

## Reglas

- Variante **optativa** («rust»). La versión Python sigue siendo la principal hasta igualarla.
- Igual resultado que hoy: cada parte se compara con salidas «doradas» del motor Python.
- Todo local, sin red, sin registrar contenido clínico.
- Cada crate nuevo: tamaño y licencia justificados aquí.

## Partes (en orden)

| # | Parte | Hoy (Python, líneas) | En Rust | Crates (licencia) |
|---|---|---|---|---|
| 0 | Esqueleto + pruebas doradas | — | `rust/` workspace, Tauri vacío; script que guarda salidas del motor Python como JSON | tauri (MIT/Apache) |
| 1 | Motor de anonimización | rules, validators, identifiers, country_rules, detector, pipeline, render, lang, fastmatch (~2700) | crate `anonimizer-core` | fancy-regex (MIT), aho-corasick (MIT/Unlicense), serde (MIT/Apache) |
| 2 | Leer PDF/TXT y PDF censurado | extract, redact_pdf, document (~700) | pdfium (la misma DLL que usa hoy pypdfium2) | pdfium-render (MIT/Apache) |
| 3 | Exportar md/txt/json/docx/pdf | exporters (~200) | | docx-rs (MIT) |
| 4 | OCR | ocr (~360) | RapidOCR con los mismos modelos ONNX; Tesseract llamando a su .exe | ort (MIT/Apache) |
| 5 | App Tauri | api, appdata, main (~1500) | comandos con los mismos nombres; lotes en hilos (no procesos); preferencias; ventana privada | tauri-plugin-dialog (MIT/Apache) |
| 6 | CI Windows | build-windows.yml | build, autoprueba, sonda de privacidad y de memoria | — |
| 7 | NER (spaCy) | ner (~330) | no hay equivalente directo; se deja para el final y puede quedar fuera | — |

## Riesgos

- **Regex:** Python usa lookbehind y `(?i:...)`; `regex` de Rust no tiene lookaround, por eso `fancy-regex`.
- **PDF:** la posición del texto debe coincidir con pdfplumber; se valida con las pruebas doradas.
- **NER:** spaCy no existe en Rust. Sin él, la variante NER no se puede igualar.

## Hecho cuando

- Las pruebas doradas dan igual en las partes 1 a 4.
- La app Rust pasa las mismas pruebas de interfaz (`frontend/e2e`) y de privacidad en Windows.
- La memoria medida en el CI es menor que la de la variante Python.
