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

## Parte 2 · Leer PDF/TXT y PDF censurado

- Crate nuevo `rust/pdf` (`anonimizer-pdf`): lectura de TXT y PDF, tablas, mapa de
  caracteres y PDF censurado.
- `scripts/golden_pdf.py` graba los 40 PDF de las pruebas Python y 27 PDF censurados
  (`rust/golden/pdf/`, `rust/golden/pdf.jsonl`, ~1 MB).
- **Iguales a Python:** las 48 páginas dan los mismos bloques (líneas y tablas, páginas
  rotadas 90/180/270) y la misma decisión de OCR; los 27 PDF censurados dan los mismos
  recuadros, marcadores e informe.
- pdfium se carga en tiempo de ejecución: `ANONIMIZE_PDFIUM`, junto al ejecutable o la del
  sistema. En el CI se usa la de pypdfium2 (la misma que usa la app Python).
  Las pruebas de PDF se omiten sin pdfium, salvo con `ANONIMIZE_REQUIRE_PDFIUM=1` (CI).
- Crates nuevos: pdfium-render 0.9 (MIT/Apache, sin la función de imágenes) y
  jpeg-encoder 0.7 (MIT/Apache/Zlib, sin dependencias). El PDF de salida lo escribe un
  módulo propio (`writer.rs`): sólo imágenes JPEG, sin texto, metadatos ni anotaciones.
- Marcadores sobre los recuadros: fuente de mapa de bits 5x7 propia (A–Z, 0–9, `_[]`),
  sin archivo de fuente. Se ve más "pixelada" que la de Pillow.
- `cargo run --release -p anonimizer-pdf --example redact_case -- N salida.pdf` genera el caso
  N del corpus para revisarlo a ojo.

### Cómo se imita a pdfplumber
- Posición de cada letra: origen de pdfium; el alto usa el `Descent` de las métricas AFM
  para las 14 fuentes estándar (como pdfminer) y el de pdfium para las demás.
- Ancho: pdfium ensancha la caja "suelta" de algunos glifos (í, ó…); se usa el origen de la
  letra siguiente del mismo objeto.
- Trazos: misma clasificación de pdfminer (línea / rectángulo / curva) y mismo
  `TableFinder` (estrategia "lines").

### Para decidir después
- Glifo sin Unicode: pdfminer escribe `(cid:127)` con ancho 0 y corre el resto de la línea;
  pdfium da `•` con su ancho real. El texto exportado es igual (Python ya lo cambia a `•`);
  en el PDF censurado Rust calza mejor con lo que se ve.
- Texto rotado dentro de la página (no por /Rotate): se usa la caja de pdfium, no la fórmula
  de pdfminer. No aparece en el corpus.
- pdfium quita letras duplicadas (negrita simulada); pdfminer las mantiene.
- "¿Tiene color?" del JPEG: promedio de bloques 8x8 (Pillow usa bicúbico). Puede cambiar el
  JPEG de gris a color en casos límite; no cambia lo que se tapa.
- `synthetic_text_pdf` (autoprueba y sonda de privacidad) queda para la parte 5.
- El informe de Python trae además `skipped` y `edited_ignored`, que agrega `api.py`
  (parte 5).

## Parte 3 · Exportar md/txt/json/docx

- `rust/core/src/export.rs`: Markdown y texto (UTF-8), JSON y Word. El PDF censurado es la
  parte 2.
- `scripts/golden_export.py` exporta con Python 318 textos del corpus (resultado y las dos
  vistas sin anonimizar) y guarda un hash FNV-1a del `document.xml` y del JSON
  (`rust/golden/export.jsonl`, 48 KB). **Los 318 dan idénticos byte a byte.**
- Word sin crates nuevos: zip sin comprimir y CRC32 propios. Usa los estilos de la plantilla
  de python-docx (MIT), recortados a los que se usan (`rust/core/assets/docx/`, ~20 KB).
  Revisado con python-docx y con LibreOffice (títulos, viñetas, numeración, tabla, salto
  de página).
- `cargo run -p anonimizer-core --example docx_sample -- muestra.docx` genera un ejemplo.

### Para decidir después
- El .docx de Rust no trae `docProps` (Python deja autor "python-docx" y fechas de la
  plantilla). Es más privado; Word lo abre igual.
- Sin comprimir: un .docx típico pesa ~25 KB más que el de Python (~40 KB).
- Caracteres de control no válidos en XML: Python fallaría al exportar; Rust los omite.

## Parte 4 · OCR

- Crate `rust/ocr`. Tesseract siempre (llama a su ejecutable; PNG por stdin, texto por stdout,
  sin temporales, stderr descartado, sin ventana de consola en Windows). RapidOCR con la
  feature `rapidocr` (compilación "OCR"): mismos modelos ONNX y onnxruntime cargado en
  ejecución con `ort` 2.0.0-rc.10 (MIT/Apache, `load-dynamic`: no descarga nada al compilar).
  Suma ~0,5 MB al ejecutable; onnxruntime (~12 MB) y modelos (~31 MB) van sólo en esa variante.
- Búsqueda: `TESSERACT_CMD`, `tesseract/` junto al exe, PATH, rutas de Windows; modelos en
  `ANONIMIZE_OCR_MODELS` o `models/rapidocr/` junto al exe; onnxruntime en
  `ANONIMIZE_ONNXRUNTIME` o junto al exe. `ANONIMIZE_APP_DIR` agrega otra carpeta base.
- Port propio de lo que RapidOCR toma de OpenCV/pyclipper/shapely: resize lineal en punto fijo,
  contornos, rectángulo mínimo, expansión redondeada tipo Clipper, recorte en perspectiva
  bicúbico, clasificador de 180° y decodificación CTC. Sin crates de imagen.
- `scripts/golden_ocr.py` crea 4 PDF escaneados (normal, otro, imagen al revés y página con
  /Rotate 90) y guarda líneas, palabras, documento extraído y PDF censurado de Python.
  **Tesseract: idéntico. RapidOCR: mismo texto, mismo documento y mismos recuadros; cajas a
  ≤0,43 pt (menos de 1 píxel).**
- CI instala `tesseract-ocr` + `tesseract-ocr-spa` y `rapidocr==3.10.1`/`onnxruntime==1.29.0`
  sólo para tomar sus modelos y biblioteca, y exige ambos motores (`ANONIMIZE_REQUIRE_OCR`).

### Para decidir después
- `release()` libera RapidOCR (lo usará la parte 5 tras el reposo, como en Python).
- Si la mediabox no empieza en (0,0), Python desplaza las palabras OCR por esa diferencia al
  censurar; Rust las deja sobre la imagen (lo correcto). Caso raro; sin prueba dorada.
- No se emula el recorte de pdfplumber cuando `page.bbox != cropbox` (páginas recortadas con
  `Page.crop`, que la app no usa).
- La salida de Tesseract depende de su versión y de los `traineddata`: el dorado es de
  Tesseract 5.3.4 con los datos de Ubuntu 24.04.
