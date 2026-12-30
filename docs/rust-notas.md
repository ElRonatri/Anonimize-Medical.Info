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

## Parte 5 · App Tauri

- Crate `rust/api` (`anonimizer-api`): port de `api.py` + `appdata.py`. Mismos comandos,
  argumentos y respuestas JSON (`get_job`, `start_batch`, `export_*`, `combine_items`...).
  Sin crates nuevos (base64 e ids propios). `Api::call(method, args)` despacha todo.
- Preferencias (`prefs.rs`): misma lista cerrada de claves y tipos, escritura atómica,
  mismas rutas (`%APPDATA%\AnonimizeMedical\prefs.json`, `ANONIMIZE_DATA_DIR`).
  `custom_terms` nunca se guarda.
- Lotes: un hilo de trabajo con cola (`mpsc`). Cancelar corta el documento en la página
  actual (el aviso de avance de `load_bytes` ahora devuelve `bool`). El OCR se libera tras
  60 s sin lotes (0,5 s con «Ahorro de recursos»), como en Python.
- `--self-test [--self-test-report X] [--expect-ocr tesseract|rapidocr]`: mismas
  comprobaciones que Python (motor, exportadores, lote, PDF censurado, OCR real sobre una
  página escaneada sintética, interfaz incrustada). No escribe nada. Pasa con los dos motores.
- Crate `rust/app` (binario `anonimize-medical`): Tauri 2.13 + tauri-plugin-dialog 2.9
  (Apache-2.0 OR MIT). Un solo comando `api`; la interfaz va incrustada en el ejecutable.
  Ventana 1280×820 (mín. 900×600), fondo `#0f172a`, **incógnito** y perfil propio
  (`%LOCALAPPDATA%\AnonimizeMedical\WebView2`) que se borra al abrir y al cerrar.
  Sin devtools en release. CSP: sólo `self` e IPC. Soltar archivos lo maneja la interfaz (HTML5).
- `frontend/src/api.js`: si existe `window.__TAURI__.core.invoke`, `getApi()` devuelve un
  proxy con la misma forma que `window.pywebview.api`. Nada más cambia en la interfaz.
  Prueba e2e nueva (`frontend/e2e/tauri.mjs`).
- Tamaño: el ejecutable release pesa **10,7 MB** en Linux (con la interfaz; sin pdfium ni OCR).
  La versión Python «base» ocupa bastante más. Medir en Windows en la parte 6.
- Probado en Linux (webkit2gtk 2.52, Xvfb): la ventana abre, carga info y preferencias por
  IPC y guarda `prefs.json`.
- CI (Linux): compila la ventana, clippy y autoprueba con Tesseract y RapidOCR; comprueba que
  no escribe en `ANONIMIZE_DATA_DIR`.

### Para decidir después
- ~~Lotes secuenciales~~: resuelto en «Lotes en paralelo» (abajo).
- `worker` en cada archivo es el número de hilo (1..N), no un pid.
- Portapapeles: la interfaz usa `navigator.clipboard`; el respaldo nativo devuelve
  `clipboard_error` (no se agregó tauri-plugin-clipboard). Revisar en WebView2.
- Sondas de privacidad y de memoria (`--privacy-probe`, `--memory-probe`): pasan a la parte 6.
- `network_blocked` no existe en la autoprueba: Rust no tiene sockets en el motor (Python
  los bloquea en tiempo de ejecución). Se podría revisar con `cargo tree` en el CI.
- En Linux, webkit crea caché en el perfil aun en incógnito; se borra al cerrar normal. Si el
  proceso muere, se borra al siguiente inicio (igual que Python con WebView2).

## Parte 6 · CI Windows

- `.github/workflows/build-windows-rust.yml` (variantes `rust` y `rust-ocr`), llamado desde
  `ci.yml` tras los jobs `rust` y `frontend`. Pasos: interfaz, `cargo build --release`, carpeta
  `dist\AnonimizeMedical` (exe + `pdfium.dll` de pypdfium2; en `rust-ocr` también
  `onnxruntime.dll` y los `.onnx` de rapidocr 3.10.1), autoprueba, sonda de privacidad
  (cierre abrupto + normal + búsqueda del centinela), memoria (sólo `rust-ocr`), tamaño, ZIP y
  SHA-256. Todo se baja al compilar; la app no descarga nada.
- Sondas en `rust/app/src/probe.rs` (`--privacy-probe`, `--memory-probe`), mismas opciones
  que Python. La de privacidad maneja la interfaz real con el mismo JavaScript; el resultado
  vuelve por `invoke('api', {method: '__probe_ui'})`, que sólo se acepta durante la sonda.
- Memoria: la app marca la etapa en su informe y el CI mide el árbol de procesos desde fuera
  (Python la medía desde dentro). Mismas etapas y misma tabla en el resumen.
- WebView2 arranca con `--disable-breakpad --disable-crash-reporter` (más los
  `--disable-features` que Tauri pone por defecto, porque `additional_browser_args` los
  reemplaza).
- Probado en Linux con Xvfb: sonda de privacidad completa (9 comprobaciones), cierre abrupto
  (código 3, el perfil se borra al siguiente inicio) y sonda de memoria.

- En Windows, WebView2 suelta el perfil unos segundos después de cerrar la ventana: al cerrar
  se reintenta hasta ~18 s (al iniciar, 3 s como en Python). La sonda informa cuánto tardó
  (`profile_cleanup_seconds`). Ojo: tras cerrar la última ventana no hay que llamar
  `app.exit` (con el bucle ya terminado, Tauri hace `process::exit` y corta la limpieza). Primera corrida del CI: autoprueba OK en las dos variantes
  (RapidOCR incluido), interfaz, OCR, exportación y PDF censurado OK; sólo fallaba el borrado.

- Memoria en Windows (CI, 4 PDF escaneados por RapidOCR, MB del árbol de procesos):

  | Etapa | Python normal | Rust normal | Python ahorro | Rust ahorro |
  |---|---|---|---|---|
  | ventana abierta | 433 | 350 | 436 | 351 |
  | pico OCR | 1185 | 763 | 837 | 935 |
  | tras el OCR | 888 | 445 | 545 | 411 |
  | reposo | 443 | 411 | 502 | 419 |

  Antes de apagar la arena de onnxruntime (RapidOCR de Python la apaga) el pico de Rust era
  1348 MB. En Rust «Ahorro de recursos» sólo adelanta la liberación (ya hay un solo hilo): el
  pico es el mismo y la diferencia 763/935 es ruido del muestreo. OCR: ~4 s, igual que Python.
- Tamaño en Windows: `rust` 20 MB (exe 12,3 MB + pdfium) frente a 73,8 MB de Python `base`;
  `rust-ocr` 67,8 MB frente a 310,6 MB de Python `ocr`.

### Para decidir después
- No hay prueba de «ZIP descargado» (Mark of the Web): era un problema de .NET al cargar
  DLL marcadas; el ejecutable Rust no usa .NET. Se puede agregar si aparece algo.
- No hay variante `rust` con Tesseract empaquetado (Python sí tiene `tesseract`). La Rust
  usa el Tesseract del equipo si está instalado.
- Sin instalador (NSIS de Tauri está configurado pero el CI publica un ZIP, como Python).

## Parte 7 · NER (no se hizo)

- Queda fuera, como permitía el plan. La variante NER de Python usa spaCy (`xx_ent_wiki_sm`),
  que no existe en Rust. Igualarla exigiría convertir o cambiar el modelo (por ejemplo a ONNX
  con `ort`), con otro tamaño y otro resultado: no pasaría las pruebas doradas.
- La versión Rust informa `ner.available = false`; la interfaz ya oculta la opción en ese caso.

### Para decidir después
- Si se quiere NER en Rust: elegir un modelo ONNX de NER en español (licencia y tamaño), como
  variante optativa (`rust-ner`), y aceptar que no será idéntico a spaCy.

## Pendientes generales (al volver)
- Revisar a mano la app Windows (ZIP del artefacto `AnonimizeMedical-windows-rust*` del CI):
  diálogos, copiar al portapapeles, arrastrar archivos.
- Comparar memoria y tamaño con la variante Python en el resumen del CI.
- Fallas al azar vistas en el CI, ajenas a la versión Rust: `test_parallel` (Python 3.10,
  tiempos) y axe «claro · resultado» (contraste de un botón, quizá en plena transición).

## Lotes en paralelo

- Hilos, no procesos: `max_workers` («auto» = mín(4, núcleos − 1)) hilos toman los archivos en el
  orden de la cola. Mismas reglas que Python para usar paralelo: más de 1 archivo y 1 hilo, y
  además OCR forzado, `parallel: "force"` o ≥ 1 MB en total. «Ahorro de recursos» = 1 hilo.
- pdfium sigue detrás de un candado global, pero ahora **se suelta durante el OCR**: la página se
  renderiza con el candado y el reconocimiento corre sin él (`OcrEngine::dpi` +
  `recognize_lines`). El documento se vuelve a abrir tras cada página con OCR. Mismo resultado
  en todas las pruebas doradas.
- Tesseract: cada hilo usa núcleos/hilos (`OMP_THREAD_LIMIT`, como Python).
- Un pánico en un archivo lo marca `process_error` y el lote sigue.
- Medido en Linux (4 núcleos, 6 PDF escaneados): Tesseract 4,3 s → 2,5 s (2 hilos) → 1,7 s
  (3 hilos). RapidOCR: sin cambio (~8,5 s).
- Windows (CI, 4 PDF escaneados, RapidOCR): 3 hilos 3,4 s frente a 3,8 s secuencial; pico de
  memoria 872 MB (Python con procesos: 1185 MB); «Ahorro de recursos» 1 hilo, pico 781 MB.
- Pruebas: `pdf/tests/ocr_without_lock.rs` (dos hilos dentro del OCR a la vez) y en
  `api/tests/api.rs` (paralelo = secuencial, orden de la cola, cancelar, ahorro de recursos,
  2 archivos activos a la vez con OCR real). La autoprueba usa `parallel_batch` como Python.

### Para decidir después
- ~~RapidOCR, una sola sesión~~: hecho, ver «Una sesión de RapidOCR por hilo».
- ~~Sin proceso aparte~~: hecho, ver «Fallos graves aislados en procesos».

## Una sesión de RapidOCR por hilo

- `ocr/src/pool.rs`: grupo de sesiones. Cada hilo pide una; si no hay libre y no se llegó al
  máximo, carga otra; si no, espera. Al terminar la devuelve.
- Cada lote fija el máximo: en paralelo, 1 sesión por hilo con núcleos/hilos de onnxruntime;
  en secuencial, 1 sesión con todos los núcleos. Si cambia, las sesiones viejas se descartan.
- Tras el reposo (60 s, o 0,5 s en «Ahorro de recursos») se liberan todas.
- Mismo texto que con una sesión (pruebas doradas y `parallel_rapidocr_uses_one_session_per_worker`).
- Medido en Linux (4 núcleos, 6 PDF escaneados):

  | Hilos | Tiempo | Pico de memoria |
  |---|---|---|
  | 1 | 7,3 s | 640 MB |
  | 2 | 6,6 s | 1220 MB |
  | 3 | 7,8 s | 1670 MB |

  Cada sesión suma ~550 MB y casi no hay ganancia: una sesión sola ya usa todos los núcleos.
- Windows (CI, 4 PDF escaneados, 3 hilos): pico 1093 MB (antes 872 MB con una sesión; Python
  1185 MB). OCR 7,8 s en paralelo frente a 8,4 s con 1 hilo en la misma corrida (la corrida
  anterior dio 3,4 s y 3,8 s: el equipo del CI varía mucho).
- **Decisión: se volvió a una sola sesión compartida** también en paralelo
  (`configure_rapid(1, None)` en `run_job`). El grupo de sesiones queda: los hilos esperan su
  turno para RapidOCR, y Tesseract sigue en paralelo. Para probar otra vez varias sesiones
  basta cambiar ese 1.

## Fallos graves aislados en procesos

- Todo lo que hace pdfium con archivos del usuario corre **en un proceso aparte**: leer cada
  archivo de un lote y generar el PDF censurado (uno o «todo junto»). El proceso es el mismo
  `.exe` con `--extract-worker` (`api/src/worker.rs`). Si el proceso muere, la app sigue: se reintenta una
  vez en un proceso nuevo y, si vuelve a morir, sólo ese archivo queda con `process_crashed`.
- Todo viaja por stdin/stdout (tramas con tipo y largo), nunca por el disco. El hijo no usa
  stderr (se descarta). En Windows: sin ventana de consola, sin diálogo de «dejó de funcionar» y
  sin el heap en los informes de error (`WerSetFlags`, también en la app, como Python).
- El OCR sigue en la app: el hijo envía la página renderizada y recibe las líneas (o las
  palabras con su posición, para el PDF censurado), así se mantiene una sola sesión de RapidOCR.
  `OcrWords` ahora es de dos pasos como `OcrEngine` (`dpi` + `recognize_words`).
- PDF censurado: si el proceso muere dos veces, la exportación responde `process_crashed` y no
  se escribe nada. Mismo resultado byte a byte que dentro de la app (con y sin OCR). Tesseract ya era un proceso aparte.
- Los procesos se reutilizan entre archivos y se cierran con el reposo (60 s; 0,5 s en «Ahorro
  de recursos»), al cancelar (el que está trabajando) y al salir. Si la app se cae, leen fin de
  archivo y terminan (el CI de Windows lo revisa tras el cierre abrupto).
- Si no se puede crear el proceso, la app lee el archivo ella misma (como antes).
- `isolated` en cada archivo dice si se leyó aparte. Lo revisan la autoprueba
  (`isolated_extraction`: un PDF hace caer su proceso a propósito con `ANONIMIZE_TEST_WORKER_ABORT`),
  la sonda de privacidad y `api/tests/isolation.rs`.
- Windows (CI, 4 PDF escaneados con RapidOCR): pico 1060 MB con 3 procesos (antes 784 MB) y
  967 MB con «Ahorro de recursos» (antes 761 MB). Cada proceso suma su pdfium y su copia de la
  página renderizada. En reposo vuelve a ~415 MB (los procesos se cierran). OCR 4,0–4,4 s, igual
  que antes.
- En la app sólo queda pdfium para la autoprueba (PDF sintéticos, sin datos del usuario).

## Una sola copia abierta

- `tauri-plugin-single-instance` (Apache-2.0 OR MIT, idea tomada de `Universal-Urg-Esp`): si ya
  hay una copia abierta, la segunda trae al frente su ventana y se cierra con código 0.
- Antes era un error: la segunda copia, al iniciar, borraba el perfil de WebView2 que la primera
  estaba usando, y las dos escribían las mismas preferencias. Ahora el perfil se limpia en
  `setup`, que corre después del chequeo del plugin.
- Windows: mutex con nombre (se libera solo si la app se cae). Linux: nombre en D-Bus; sin bus de
  sesión arranca normal. La autoprueba y el proceso de extracción no pasan por el plugin.
- Probado en Linux (Xvfb + D-Bus: la segunda copia sale en 0,05 s y el perfil de la primera
  sigue) y en el CI de Windows (paso «Una sola copia abierta», variante rust-ocr).

## Ejecutable optimizado por tamaño

- Idea tomada de `Universal-Urg-Esp` (`opt-level = "s"`). Medido en Linux (4 núcleos; corpus
  dorado de 106 casos, autoprueba con RapidOCR):

  | Perfil | Ejecutable (con RapidOCR) | Motor (corpus) | Autoprueba |
  |---|---|---|---|
  | todo en 3 (antes) | 12,5 MB | 3,2 s | 2,3 s |
  | todo en "s" | 9,5 MB | 4,4 s | 2,4 s |
  | todo en "z" | 8,5 MB | 6,8 s | 3,1 s |
  | **"s" + 3 en lo pesado (ahora)** | **10,0 MB** | **3,3 s** | **2,2 s** |

- «Lo pesado» queda en nivel 3: el motor y sus regex, la lectura de PDF, el OCR y la compresión
  de imágenes (lista en `rust/Cargo.toml`). El OCR casi no cambia en ningún caso: el trabajo lo
  hacen onnxruntime y Tesseract, que no se compilan aquí.
- No se usa `panic = "abort"` (también de ese repo): un pánico al procesar un archivo debe marcar
  sólo ese archivo y dejar seguir el lote.

## Censura segura ante fallos (revisión de Codex sobre a3a0c79)

- Antes: si fallaba el OCR por palabras de una página (o no había motor), la página se copiaba
  al PDF censurado **sin tapar nada** y sólo se avisaba. Ahora sale negra entera, en Python y en
  Rust (`page_errors` + `pages_hidden` en el informe). Se mantiene el número de páginas.
- Pruebas: `pdf/tests/redact_fail_closed.rs` y `tests/test_redact_pdf.py` (OCR que falla a
  propósito, individual y agrupado). Sin el arreglo, la página fallida quedaba visible en un
  99,6–99,9 % de sus píxeles; con él, 0 %.
- Las pruebas doradas suman `pages_hidden: 0` a los informes de Python guardados (único cambio).
- Pendiente de decidir: los valores «sin ubicar» (`unlocated`) también pueden quedar visibles en
  la página; hoy sólo se avisa (igual que Python). Ver el informe al usuario.
