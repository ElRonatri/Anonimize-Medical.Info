# Changelog

Todos los cambios relevantes de este proyecto se documentan aquí.
El formato sigue [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/) y el proyecto usa
[Versionado Semántico](https://semver.org/lang/es/). La versión se define en un solo lugar:
`backend/anonymizer/__init__.py` (`__version__`).

## [Unreleased]

### Agregado

- Verificador: nombres en entregas de turno por estructura del registro (`bed_line`,
  `record_name`, `record_list`): con o sin RUT, con cualquier separador ASCII o Unicode, viñetas,
  numeración, tablas (también en DOCX), saltos de línea, OCR («Carna l»), edad o sexo antes del
  nombre y listas sin cama ni RUT. Los nombres de las filas del original se buscan también en la
  salida y en el portapapeles, aunque la salida haya unido las filas.
  También en minúsculas. Las excepciones alfanuméricas («REF137755130», correos) se comparan
  completas y ya no autorizan un RUT con los mismos dígitos.
- Semáforo de revisión de privacidad por documento y por página (verde, amarillo, rojo, gris).
  Muestra cada alerta con su fragmento y permite ocultarla o conservar ese valor concreto. Se
  vuelve a verificar tras cada cambio. Amarillo, rojo y gris bloquean copiar y exportar; el
  backend también detiene las páginas sin verificar (`incomplete_pages`). El lote no se exporta si
  algún documento no está en verde. Verde no es una garantía. Ver `docs/semaforo-revision.md`.
- Verificador: todos los campos de un registro de cama (también varios códigos CIE-10) y el resto
  de un nombre entre un marcador de persona y un identificador (`marker_residue`). La detección
  separa «·», «•» y «|» pegados por el OCR a un apellido («Núñez·RUT»).
- Domicilio con más datos en la misma línea tras un hueco, una tabulación, «|», «;» o « - »: la unidad («Interior=403», «Depto 12», «Torre B», «Of. 1203»), el código postal («CP 7500000», «Código postal=7500000») y la comuna se ocultan. Se detiene en el primer tramo que no sea parte de la vivienda: «PA 120/80 mmHg», «Hb=13.2» o «Glucosa 92 mg/dL» se conservan. Si la primera capa deja una unidad o un código postal, la segunda bloquea; si deja una comuna, manda a revisión.
- Domicilio partido en tres líneas: la numeración bajo una calle sin número se oculta con o sin coma, con guion o con «N°» («2345 Providencia», «N° 2345, Providencia», «2345 - Providencia»). Solo la parte del domicilio: un campo siguiente («Hb=13.2») se conserva. Un número solo («2345») no se busca en el resto del texto; la segunda capa lo detiene.
- Domicilio partido en dos líneas: también «Colón 1234-B», «Brasil 1234/5», «21 de Mayo 987» y el «Depto 503, Providencia» de la línea siguiente, en la primera y la segunda capa. Los valores clínicos («PA 120/80», «Glucosa 92 mg/dL») se conservan.
- Verificador: nombres con letras latinas fuera del español («João Conceição», «Wiśniewski»).
- Verificador: revisa el texto tal como se ve (sin invisibles, ancho completo en ASCII, tildes
  compuestas) y detecta restos pegados a un marcador (`[ID_1]45.678-5`, `juan[EMAIL_1]`).
- Verificador: el DOCX se relee sin los huecos que dejaban las etiquetas XML. Un teléfono o una
  dirección partidos en dos párrafos se detienen igual que en TXT (27 fugas sintéticas menos).
- Verificador: valores en negrita de Markdown, dirección partida tras «Av.», apellidos cortos y
  fallo cerrado de las reglas en Rust. Menos alertas innecesarias (títulos clínicos, fechas en el
  nombre del archivo). Portapapeles: la interfaz copia si pyperclip no tiene portapapeles.
- Segunda capa de privacidad, independiente del motor principal (Python `guard.py` y
  `file_guard.py`; Rust `core/src/guard.rs`, `core/src/file_guard.rs` y `pdf/src/inspect.rs`, con
  paridad comprobada por `scripts/check_guard_parity.py`). Revisa el archivo final **en memoria**
  antes de escribirlo:
  - texto, metadatos del JSON;
  - partes del DOCX: encabezados, pies, comentarios y propiedades;
  - texto, capa invisible y metadatos del PDF; bloquean anotaciones, formularios, adjuntos,
    JavaScript e imágenes inesperadas;
  - nombre del archivo y portapapeles.

  Un hallazgo crítico, una parte que no se puede revisar o un error bloquean la exportación
  (`privacy_check_failed`, con un informe sin valores). Una alerta ambigua también la detiene
  (`privacy_review_required`) hasta que el usuario la resuelva valor por valor. La copia al
  portapapeles pasa siempre por esa verificación en el backend. Los lotes se verifican completos antes de
  escribir el primer archivo. La escritura es atómica (temporal y renombrado). Ver
  `docs/verificacion-independiente.md`.
- NER local (prueba de concepto): `scripts/eval_ner_fuzz.py` compara reglas con reglas + NER
  sobre el corpus con variaciones. Resultados en `docs/ner-local.md`. La pasada NER descarta
  frases clínicas («Bloqueo de Rama Derecha», «Maniobra de Valsalva») sin tocar el léxico de
  las reglas, para no dejar visibles apellidos como «Rama».
- `scripts/eval_ner.py` evalúa cada nota por separado. Antes, el nombre de un profesional
  conservado contaba como fuga en otra nota.
- Fuzzing de privacidad: generador de documentos sintéticos con variaciones (mayúsculas,
  minúsculas, sin tildes, separadores, ruido de OCR, espacios, valores partidos) y anotación por
  posición, con métricas de sensibilidad, precisión, F1/F2, fugas de punta a punta y conservación
  clínica, con controles. Línea base con 10 000 casos en `docs/fuzzing-privacidad.md`.
- Release de la versión Rust (experimental): workflow manual `release-rust.yml` que compila y
  prueba las variantes `rust` y `rust-ocr` y las publica como prerelease `rust-vX.Y.Z` con
  `SHA256SUMS.txt`, sin reemplazar al release de Python. Ver `docs/release.md`.
- Corpus sintético anotado (`scripts/synth_corpus.py`, 80 casos inventados: epicrisis, laboratorio,
  listados con varios pacientes e interconsultas) y medición por categoría
  (`scripts/eval_corpus.py`): sensibilidad, precisión, falsos negativos e información clínica
  perdida. Pruebas en `tests/test_corpus_eval.py`, con un control que demuestra que el evaluador
  detecta una fuga. La misma prueba exporta el corpus por la API a MD, TXT, JSON, DOCX y PDF y
  revisa el archivo final.
- `scripts/eval_ocr_degraded.py`: el corpus como escaneo (sin capa de texto) con baja
  resolución, inclinación, ruido, bajo contraste o todo junto; mide fugas exactas y aproximadas
  por separado en la detección (texto intermedio) y en el PDF exportado releído con PDFium (los
  bloqueados no cuentan como fuga). Ver `docs/validacion-privacidad.md`.
- `tests/test_cancel_residue.py`: cancelar un lote con OCR en curso (procesos en paralelo) no deja
  el dato centinela en las carpetas temporales ni en la de datos (con control positivo).
- CI de Windows (Rust): la variante `rust` prueba el OCR con el Tesseract del sistema (instalado
  sólo en el runner, no se empaqueta) y las sondas de una sola copia y de memoria corren en las
  dos variantes.

### Rendimiento
- Rust con OCR (RapidOCR): sin el «memory pattern» de ONNX Runtime, el pico de memoria baja unos
  70 MB por proceso desde la segunda página de un lote (580 → 507 MB a 200 ppp en Linux) y se
  retienen 34 MB menos. El texto y las coordenadas reconocidas son idénticos (50 comparaciones
  exactas). Medición reproducible con `scripts/bench_ocr_rust.py`; ver `docs/rendimiento-rust.md`.

### Seguridad
- Direcciones y valores con «Nº», «2ª» o «₂» se ocultan: antes el patrón de búsqueda usaba la forma normalizada («no 1234») y la dirección completa quedaba a la vista.
- Detección (Python y Rust, mismo comportamiento): nombres sin etiqueta tras «paciente», una
  derivación («derivo a ...») o un parentesco («su hija ...»), y nombres justo antes de un RUT/DNI
  (listados con varios pacientes); teléfonos fijos con código de área entre paréntesis
  («(2) 2333 1430») y celulares chilenos sin prefijo («9 8765 4321»). Los profesionales
  reconocidos y descriptores clínicos («Paciente Diabético Tipo 2») no se ocultan. En el corpus
  sintético la sensibilidad global pasó de 71,7 % a 99,6 % sin perder información clínica.
  Dentro del valor de una etiqueta de nombre manda la etiqueta. Un caso de `rust/golden` (campo
  esperado) se actualizó: antes dejaba visible «su hija Bernardita Quiroga».
- Valores rotulados que el OCR deja ilegibles se ocultan igual (falla cerrado): RUT con los grupos
  separados («14. 029. 171-4», «452: 4») y correos sin arroba («ana.rojasSsalud cl»). Los dos
  motores de búsqueda (regex y Aho-Corasick) toleran ahora los mismos separadores dentro de un
  identificador, incluidos «:» y varios seguidos. Un nombre que el OCR deja en la línea siguiente
  a «derivo a» / «su hija» también se detecta. También, tras su etiqueta: un número de documento
  partido por el OCR se toma completo («14.782. 574-3»), «RUT,» vale como «RUT:», un nombre con
  la primera letra en minúscula («isabel Soto Núñez») y un correo con espacios
  («ana. rojas@salud. cl»). En `rust/golden` dos casos de OCR reales dejaban visible un correo
  roto («mf.rojas' correo.cl»); ahora se oculta. Etiquetas de nacimiento mal leídas («nacímiento», «denacimiento») y
  «RUt» también se reconocen.
- Nombres tras un contexto de persona, con o sin mayúsculas y aunque no sean conocidos:
  - parentesco, «acompañado por», «contacto de emergencia», «representante legal», «identificado
    como», «derivado por», etc.;
  - ejemplos: «su madre renata flores», «Acompañado por kwame mensah boateng»;
  - el nombre termina en una palabra funcional, un verbo habitual o un término clínico, así que los
    antecedentes familiares («madre diabetes mellitus») se conservan.
- RUT deteriorado por el OCR (`rut_ocr.py` / `rut_ocr.rs`):
  - el dígito verificador se valida con módulo 11 y además se exige contexto;
  - con etiqueta, aunque esté deteriorada («AUT: 137755130», «RU7 13 775 513-0»), se toleran
    confusiones O/0, I/1, S/5, B/8 y Z/2, separadores irregulares y saltos de línea;
  - sin etiqueta, solo con forma de RUT y sin unidad clínica a continuación;
  - se normalizan los dígitos Unicode.
- `scripts/check_engine_parity.py`: compara Python y Rust en 1.418 casos fuera del corpus dorado.
- Publicación de releases (`scripts/publish_release.sh`, Python y Rust): un error transitorio al
  consultar el tag (p. ej. HTTP 503) se tomaba como «el tag no existe» y podía publicar con un tag
  de otro commit; ahora el tag y el release se consultan una vez, cualquier error aborta sin
  publicar y el commit del tag se valida. Un borrador con adjuntos que no son de este build ya no
  se publica (quedarían fuera de `SHA256SUMS.txt`).

## [1.6.0] - 2026-12-30

### Agregado
- Versión experimental en Rust + Tauri (rama `claude/tauri-rust`, carpeta `rust/`). La interfaz
  detecta la ventana Tauri en `api.js` y usa el mismo backend con un solo comando `api`. La
  versión Python no cambia. Detalle en `docs/rust-notas.md`.
- CI de Windows para la versión Rust (`build-windows-rust.yml`): autoprueba, sondas de privacidad
  y de memoria con la ventana real, ZIP y SHA-256.
- Versión Rust: lotes en paralelo con hilos (mismas reglas que Python). El OCR ya no bloquea la
  lectura de PDF: con Tesseract, 6 PDF escaneados pasan de 4,3 s a 1,7 s con 3 hilos.
- Versión Rust: los hilos de un lote comparten una sola sesión de RapidOCR (se probó una por
  hilo: casi sin ganancia y ~550 MB más cada una).
- Versión Rust: pdfium lee cada archivo y genera el PDF censurado en un proceso aparte. Si se cae,
  la app sigue y sólo ese archivo o esa exportación queda con error («El lector de PDF se cerró
  inesperadamente…»). Todo por tuberías, sin disco.
- Versión Rust: una sola copia abierta a la vez. Abrir la app de nuevo trae al frente la ventana
  existente (antes la segunda copia borraba el perfil de la vista web de la primera).
- Versión Rust: ejecutable un 20 % más chico (12,5 → 10,0 MB en Linux) con la misma velocidad:
  se optimiza por tamaño todo salvo el motor, la lectura de PDF, el OCR y las imágenes.

### Seguridad
- Nombres de archivo (revisión de Codex bf0feb3): limpiar el nombre original no es fiable (un RUT
  sin dígito verificador, u otro RUT o apellido que sólo está en el nombre, no se detectan). Ahora
  el nombre original no se reutiliza nunca: salida a carpeta `documento_NN_anonimizado`, diálogo
  `documento_anonimizado` y `source_file` del .json genérico (Python y Rust). Se quita la opción
  «Nombres de archivo genéricos» del menú (ya no hace falta).
- Nombres de archivo (revisión de Codex cf6d115): un RUT en el nombre (p. ej.
  `15.234.567-K_epicrisis.pdf`) llegaba entero al nombre de salida, al `source_file` del .json y a
  la sugerencia del diálogo de guardar. Ahora la búsqueda compara sólo letras y dígitos (cualquier
  separador), el diálogo también la usa y, si quedara algo, el nombre pasa a «documento». La
  exportación a carpeta usa nombres genéricos por defecto (Python y Rust).
- Exportaciones TXT, Markdown, JSON y DOCX (Python y Rust): el nombre del archivo original (que
  suele llevar el del paciente) llegaba al campo `source_file` del .json y al nombre del archivo
  exportado a carpeta; ahora cada valor ocultado, y cada palabra de un nombre ocultado, se cambia
  por su marcador. Control final antes de guardar: si el archivo aún tiene un valor ocultado (p.
  ej. reescrito al editar) no se guarda (`privacy_check_failed`), salvo que esté en la lista de
  excepciones.
- Versión Rust: el mismo PDF reconstruido (`rust/pdf/src/rebuild.rs`, sin pdfium ni
  dependencias nuevas), mismo diseño, control final y bloqueo del modo original con datos sin
  ubicar. Pruebas equivalentes con controles negativos en `redact_fail_closed.rs`; la sonda de
  Windows exporta en los dos modos.
- PDF censurado en modo de privacidad estricta (nuevo predeterminado, versión Python): se crea un
  PDF nuevo con el texto ya anonimizado de cada página (títulos, párrafos, tablas alineadas), en
  Courier estándar, sin imágenes, píxeles, anotaciones, formularios, adjuntos ni metadatos del
  original. Las páginas sin texto verificable (sin texto, OCR fallido o vacío) llevan un aviso.
  Antes de guardar, un control independiente busca cada valor ocultado en el texto escrito: si
  queda alguno no se guarda nada (`privacy_check_failed`, sin valores en el mensaje). El modo
  «Diseño original» (páginas como imagen) sigue disponible con advertencia y ahora también se
  bloquea si un dato detectado no se pudo ubicar. Informe: páginas verificadas y no verificadas,
  revisión manual. Batería sintética `tests/test_privacy_battery.py` con controles negativos
  (el original sin censurar debe fallar cada auditoría: texto, objetos, metadatos y relectura con
  Tesseract con más contraste, brillo, inversión y binarización).
- PDF censurado (Python y Rust): si no se puede ubicar el texto de una página (falla el OCR o
  no hay motor), la página ya no se exporta con sus datos visibles: sale tapada entera en negro.
  El informe la lista en `page_errors` y cuenta `pages_hidden`; el aviso de la interfaz lo dice.
  Afecta a la exportación individual y a la agrupada. Hallazgo de la revisión de Codex (a3a0c79).
- Versión Rust: si el proceso aparte no arranca, el archivo falla con `worker_unavailable`; ya
  no se lee dentro de la app (no se pierde el aislamiento). Un vigilante cierra el proceso si se
  cancela o si deja de responder (`process_timeout`); el lote sigue con los demás archivos.
  Hallazgo de la revisión de Codex (a3a0c79).
- PDF censurado (Python y Rust): si una página tenía texto pero el OCR vuelve sin ninguna
  palabra, la página también sale tapada entera (antes salía sin censurar). Revisión de Codex.
- Versión Rust: cancelar un lote ahora corta también el OCR de Tesseract en curso (antes podía
  esperar hasta 180 s). Si el OCR entra en pánico, el pedido ya no queda bloqueado. Si la app no
  puede saber la ruta de su ejecutable, los archivos fallan con `worker_unavailable` en vez de
  leerse sin aislamiento. Revisión de Codex.
- PDF censurado (Python y Rust): en páginas con OCR, si el OCR de la exportación pierde algún
  dato que el OCR de la lectura vio en esa página (por ejemplo, el nombre del paciente), la
  página sale tapada entera. Se revisa página por página. Revisión de Codex (512fcd2).
- Versión Rust: cancelar corta también la inferencia de RapidOCR en curso (ONNX Runtime
  `terminate`); antes la página seguía hasta el final. Revisión de Codex (512fcd2).
- PDF censurado (Python y Rust): el control por página cuenta cada aparición de un dato (dos
  veces el mismo nombre son dos). Si el OCR de la exportación pierde sólo una, la página sale
  tapada entera. Versión Rust: un pánico de RapidOCR ya no deja bloqueado al vigilante de la
  cancelación. Revisión de Codex (fd1c325).
- PDF censurado (Python y Rust): cada aparición de un dato debe quedar en una zona distinta de
  la página. Si el OCR repite una línea en el mismo lugar, no cubre otra aparición perdida y la
  página sale tapada. Revisión de Codex (5d1d37d).
- PDF censurado: detecciones que se solapan (aunque estén corridas unas décimas de punto)
  cuentan como una sola zona; dos líneas reales cercanas siguen contando como dos. Revisión de
  Codex (69cb21e). Prueba de accesibilidad: axe mide sin transiciones (fallo intermitente).
- PDF censurado (Python y Rust): una página donde no se ubica ningún texto pero que muestra
  contenido (p. ej. un escaneo cuyo OCR no reconoció nada, o con el motor caído) sale tapada
  entera. Una página realmente en blanco queda igual. Revisión de Codex (bacc81c).
- PDF censurado: en una página sin texto verificable nunca se copian sus píxeles. Cualquier
  píxel que no sea blanco puro cuenta como contenido (también un escaneo de muy bajo contraste)
  y la página sale negra; si era blanca pura, sale una página blanca limpia. Revisión de Codex
  (530e967).
- Lectura y PDF censurado (Python y Rust): cada página anota si su OCR falló o no reconoció
  nada (`ocr_failed`). Al exportar, esa página se tapa aunque conserve texto nativo (p. ej. un
  pie de página sobre un escaneo). Revisión de Codex (853c934).
- Lectura (Python y Rust): en una página con poco texto nativo (menos de 25 caracteres), si el
  OCR no aporta ninguna palabra nueva (sólo repite el pie), la página cuenta como OCR fallido y
  el PDF censurado la tapa. Revisión de Codex (c664c84).
- PDF censurado (Python y Rust): en páginas leídas por su capa de texto (sin OCR), cada imagen
  se tapa en negro (`images_covered` en el informe): un escaneo con un pie nativo largo ya no se
  exporta sin verificar. La regla del OCR que sólo repite el texto nativo ahora exige una imagen
  grande (más del 30 % de la página), con pies cortos o largos; una página de texto breve sin
  imagen ya no se tapa al forzar OCR. Revisión de Codex (114aeaa).
- Lectura (Python y Rust): la regla del OCR que sólo repite el texto nativo vale con imágenes de
  cualquier tamaño (antes, sólo más del 30 % de la página): una franja escaneada cuyo OCR sólo
  lee el pie ya no se exporta sin verificar. Revisión de Codex (2808746).
- PDF censurado (Python y Rust): en páginas con OCR, cada imagen sin ninguna palabra leída dentro
  (sin contar las que caen sobre texto nativo, como un pie mal leído) se tapa en negro. Una letra
  mal reconocida en el pie ya no basta para mostrar un escaneo sin leer. Revisión de Codex
  (b46f8cc).
- PDF censurado (Python y Rust): dentro de las imágenes de una página con OCR, la tinta que no cae
  bajo ninguna línea leída (celdas de 6 pt con algún canal bajo 224, más una celda alrededor) se
  tapa en negro, celda entera con su fondo (una superficie uniforme que no conserva la forma de
  los trazos); sólo las líneas leídas quedan visibles. Una línea leída ya no basta para mostrar el
  resto del escaneo sin leer. Revisión de Codex (14007f4 y be0ea9b).
- PDF censurado (Python y Rust): dentro de los escaneos sólo se protegen las cajas de las palabras
  leídas; dos palabras seguidas se protegen juntas sólo si el hueco no supera su altura (un
  espacio normal). Un dato sin leer entre dos palabras leídas ya no queda visible. Revisión de
  Codex (4a2b183).
- PDF censurado (Python y Rust): el umbral de tinta dentro de los escaneos depende del fondo (el
  tono más común en las imágenes): cuenta como tinta todo lo más oscuro que el fondo por más de
  max(2, 3 × su ruido), y nunca menos que bajo 224. Un dato en gris claro (p. ej. 230 sobre blanco)
  ya no queda visible ni se recupera subiendo el contraste; el fondo ruidoso de un escaneo leído no
  se tapa. Revisión de Codex (c17d573).

## [1.5.0] - 2026-12-22

### Agregado
- **Ahorro de recursos** (Opciones → Rendimiento): para equipos con poca memoria. Usa un solo
  proceso de OCR y lo libera apenas termina cada lote. Medido en Windows con 4 PDF escaneados: el
  pico baja de ~1300 MB a ~760 MB (−42 %). El OCR de lotes grandes tarda más.
- Sonda de memoria en el CI de Windows (`--memory-probe`): mide la RAM de todo el árbol de
  procesos (ventana WebView2 y OCR incluidos) con la ventana abierta, durante y después de un lote
  de OCR, en modo normal y en «Ahorro de recursos»; el resumen del CI muestra la tabla.

### Cambiado
- Los procesos de OCR en paralelo y los modelos de OCR se **liberan tras 1 minuto sin uso** (antes
  quedaban cargados hasta cerrar el programa). Medido en Windows: tras un lote, la memoria vuelve
  de ~880 MB a ~440 MB, lo mismo que con la ventana recién abierta. El siguiente lote los vuelve a
  crear.

## [1.4.0] - 2026-12-20

Censurar desde el resultado con **clic derecho** sobre el texto seleccionado, con **Ctrl+Z** para
deshacer durante 10 segundos.

### Agregado
- **Censurar desde el resultado con clic derecho**: selecciona con el mouse un texto que quedó
  visible en el resultado anonimizado, haz clic derecho y elige «Añadir … a palabras a censurar».
  Se agrega a la caja *Palabras a censurar* y se vuelve a anonimizar al instante (también el PDF
  censurado). Funciona con la tecla Menú o Mayús+F10, y Esc cierra el menú sin añadir.
- **Deshacer durante 10 segundos** con **Ctrl+Z** (o el botón «Deshacer» del aviso, con cuenta
  regresiva). Fuera de ese plazo, Ctrl+Z no quita nada. Dentro de los campos de texto Ctrl+Z sigue
  siendo el deshacer normal. Lo añadido, como el resto de la lista, no se guarda al cerrar.

## [1.3.1] - 2026-12-17

Nombres de **profesionales**: ya no salen como pacientes y se detectan más formas de nombrarlos.

### Corregido
- **Profesionales con el apellido del paciente** salían como `[PACIENTE]` («Dr. Pedro [PACIENTE_1]
  Salinas», «Control con Dr. [PACIENTE_1]»). Pacientes y profesionales ya no se mezclan: sin
  «Anonimizar profesionales» el nombre del médico queda visible; con la opción, lleva su marcador
  `[PROFESIONAL_n]`. Un apellido suelto del paciente («la paciente González») sigue oculto, y el
  nombre completo del paciente nunca queda visible por estar junto a una profesión.
- **Firma «Nombre: …» seguida de la profesión** («Médico Cirujano», «Enfermera Universitaria»)
  se tomaba como un segundo paciente; ahora es el profesional que firma.
- Con «Anonimizar profesionales» quedaban visibles: iniciales («Dr. P. Salinas»), «Dr(a).»,
  mayúsculas («DR. PEDRO SALINAS»), profesiones sin dos puntos («Enfermera Ana Rojas»,
  «Kinesióloga…», «Nutricionista…», «Psicóloga…», «Interno…», «EU», «TENS», «TM»), etiquetas como
  «Evaluado por:», «Visado por:», «Indicado por:» y el nombre solo en la línea de firma.

## [1.3.0] - 2026-12-11

Nueva opción **Ver todo junto**: todos los documentos en una vista, para copiar y exportar en un
solo archivo (también el PDF censurado).

### Agregado
- **Ver todo junto**: opción (desactivada por defecto y que no se guarda) que agrupa todos los
  documentos ya procesados (PDF de texto, escaneados con OCR, .txt y texto pegado) en una sola vista,
  en el orden de la lista y bajo encabezados genéricos («Documento 2 de 3», nunca el nombre del
  archivo). Mientras está activa, **Copiar** copia todo, **Exportar** guarda un único archivo
  (.md, .txt, .docx o .json, con nombre `documentos_agrupados_anonimizado`) y el **PDF censurado**
  une las páginas de todos los PDF en un solo archivo; el texto pegado y los .txt se omiten del
  PDF con aviso. Elegir un archivo de la lista vuelve a la vista individual.
- En la vista agrupada la detección usa el texto de todos los documentos: la misma persona lleva el
  mismo marcador en todos, y un nombre que sólo aparece con su etiqueta en uno (p. ej. «Paciente:»
  en la epicrisis) también se oculta en los demás, incluido el PDF censurado.

## [1.2.1] - 2026-12-07

Corrige que **la ventana no abría en Windows si el ZIP se descargó de internet** (error *Failed to
resolve Python.Runtime.Loader.Initialize*). Si ya extrajiste una versión anterior y te pasó, basta
con descargar esta; o, en la carpeta extraída, ejecutar en PowerShell
`Get-ChildItem -Recurse | Unblock-File`.

### Corregido
- **La ventana no abría si el ZIP se descargó de internet** (*Failed to resolve
  Python.Runtime.Loader.Initialize*): Windows marca los archivos extraídos y .NET Framework no
  cargaba las DLL de la ventana. Ahora el ejecutable trae `AnonimizeMedical.exe.config`
  (`loadFromRemoteSources`) y quita la marca a sus propias DLL al iniciar; si aun así falla,
  muestra un mensaje en español con la solución. La autoprueba verifica que el motor de la ventana
  carga, y el CI de Windows reproduce la descarga marcando todos los archivos.

## [1.2.0] - 2026-11-22

**PDF censurado** (el mismo PDF, página por página, con los datos tapados de forma irreversible) y
caja **«Palabras a censurar»** para indicar exactamente qué ocultar.

**Importante — actualiza si procesas PDF con páginas giradas:** en la 1.1.0, las páginas con
`/Rotate` (p. ej. informes apaisados) se extraían desordenadas o al revés y los nombres del paciente
**podían quedar visibles en el texto exportado**. Revisa los textos de ese tipo de PDF generados con
versiones anteriores.

**Al actualizar desde 1.1.0:** la lista «Términos adicionales a ocultar» pasó a la caja «Palabras a
censurar», junto al documento (sigue sin guardarse al cerrar).

### Añadido
- **PDF censurado** (Exportar → «PDF censurado»): recrea cada PDF página por página, con el mismo
  tamaño y aspecto, y tapa con recuadros negros (opcionalmente con su marcador) los mismos datos que
  se ocultan en el texto. Censura irreversible: el resultado sólo contiene imágenes de las páginas
  (sin capa de texto, metadatos, anotaciones ni formularios del original). Funciona con páginas con
  texto y escaneadas (posiciones del OCR), uno a uno o por lotes; avisa por marcador si algún dato
  no se pudo ubicar. Calidad 150/200/300 ppp. Sin dependencias nuevas (pypdfium2 y Pillow ya
  estaban). Ver `docs/pdf-censurado.md`.
- La autoprueba del ejecutable y la sonda de privacidad en disco incluyen PDF censurados.
- **Palabras a censurar:** caja visible junto al documento para escribir exactamente qué palabras o
  frases ocultar (una por línea; sin importar mayúsculas ni tildes, sólo palabra completa), en el
  texto y en el PDF censurado. Indica cuántas coincidencias se ocultaron y qué palabras no aparecen.
  Opción **«Sólo estas palabras»**: desactiva la detección automática y censura exactamente la
  lista, con aviso visible. Ni las palabras ni el modo se guardan al cerrar. Reemplaza la lista
  «Términos adicionales a ocultar» del panel de opciones.

### Corregido
- **Páginas con `/Rotate`** (p. ej. apaisadas): el texto se extraía desordenado o al revés y los
  nombres **no se ocultaban** en el texto exportado. Ahora la capa de texto se lee en su
  orientación natural (prueba con control negativo para 90/180/270°).

## [1.1.0] - 2026-11-17

Versión centrada en **privacidad verificable**, rendimiento y accesibilidad: el CI de Windows
comprueba con el ejecutable real que no quedan datos clínicos en el disco; procesamiento en
paralelo y Aho-Corasick; NER opcional; aviso de uso responsable; «Ver original»; WCAG 2.1 AA.

**Variantes:** `base` (73 MB), `ocr` (293 MB, RapidOCR), `tesseract` (275 MB) y `ner`
(278 MB, nombres sin etiqueta con IA). Tamaños de la carpeta descomprimida; todas funcionan sin
conexión y no descargan nada después de instalarse.

**Releases:** el workflow también publica al ejecutarlo a mano desde `main` (crea el tag si no
existe y completa un borrador creado en la web), sin necesidad de git local.

**Al actualizar desde 1.0.0:** las preferencias (idioma, tema, opciones, lista de excepciones) se
guardaban en el perfil de WebView2 y ahora en `%APPDATA%\AnonimizeMedical\prefs.json`; la primera
vez se verán los valores por defecto y el aviso de uso responsable. La carpeta antigua
`%APPDATA%\pywebview` ya no se usa y puede borrarse (contiene caché de la versión anterior).

### Añadido (UI/UX y accesibilidad)
- **«Ver original»** en la vista resaltada: muestra en pantalla los valores originales en lugar de
  los marcadores para revisar qué se ocultó, con aviso de no compartir la vista. Desactivado por
  defecto, no se guarda, y copiar/exportar siguen usando el texto anonimizado.
- Pruebas de interfaz en `frontend/e2e/` (`npm run test:e2e`, también en el CI): aviso de uso
  responsable, teclado, «Ver original» y auditoría **axe-core** WCAG 2.1 AA en 10 estados (claro y
  oscuro), hoy sin incumplimientos. Dependencias sólo de desarrollo, no van en el ejecutable:
  `playwright` 1.63.0 (Apache-2.0; Chromium se descarga sólo en el CI de pruebas) y `axe-core`
  4.10.3 (MPL-2.0, ~0,5 MB).

### Corregido (accesibilidad)
- Contraste AA en textos secundarios (antes 2,5–4,3:1) y en el anillo de foco (antes teal al 50 %).
- Filas de documentos sin controles anidados (`role="button"` con un botón dentro): ahora dos
  botones, con `aria-current` y «Quitar: <documento>».
- Menú Exportar con el patrón ARIA de menú: flechas, Inicio/Fin, Esc devuelve el foco, opción de
  nombres genéricos como `menuitemcheckbox`.
- El diálogo de uso responsable se cierra con Esc aunque se presione justo al abrirlo (antes la
  tecla se perdía si el foco aún no había entrado al diálogo; lo detectó la prueba e2e en el CI).
- `aria-pressed` en selectores segmentados y vista/edición; nombre accesible en el botón para
  cerrar avisos; íconos decorativos con `aria-hidden`; resultado enfocable para leer con teclado.

### Seguridad (rastros en disco)
- La ventana (WebView2) corre en **modo privado** con un perfil propio en
  `%LOCALAPPDATA%\AnonimizeMedical\WebView2`, que se borra al cerrar y, tras un cierre abrupto, al
  volver a abrir. Antes el perfil era persistente y genérico (`%APPDATA%\pywebview`): caché, Local
  Storage y posibles volcados de Crashpad.
- Informes de fallos de WebView2 desactivados (`--disable-breakpad --disable-crash-reporter`, añadidos
  a las propiedades de creación de pywebview antes de que WebView2 las lea: la variable de entorno
  sola no surtía efecto, según la sonda en el CI; el runtime igual lanza `crashpad-handler`, cuyos
  volcados quedarían dentro del perfil efímero) y
  Windows Error Reporting sin el heap del proceso (`WerSetFlags`).
- Preferencias en `%APPDATA%\AnonimizeMedical\prefs.json`, escritas por el backend con una lista
  cerrada de claves y tipos: cualquier otra cosa se descarta.
- Los procesos de extracción en paralelo terminan si el proceso principal muere (antes quedaban
  vivos, con documentos en memoria, tras un cierre abrupto; lo detectó la sonda en el CI).
- Sonda `--privacy-probe` y paso de CI en Windows: con el `.exe` real, un nombre centinela, OCR en
  procesos paralelos, exportación y un cierre abrupto simulado, busca el centinela (UTF-8/UTF-16)
  en `%TEMP%`, `%LOCALAPPDATA%` y `%APPDATA%`. Documentado en `docs/privacidad-en-disco.md`.

### Cambiado (mantenibilidad)
- Reglas de identificadores por país movidas a JSON (`backend/anonymizer/data/identifiers/`):
  un archivo por país, más `contextual.json` y `regions.json`. Se validan al cargar con mensajes
  que indican archivo y campo. Sin dependencias nuevas (JSON de la biblioteca estándar).
- Validadores de dígito verificador en `validators.py` con registro por clave (`@register`) y
  plugins por *entry points* (`anonimize_medical.validators`, sólo desde el código fuente).
- Reglas locales adicionales sin recompilar con `ANONIMIZE_RULES_DIR`. Guía en
  `docs/reglas-por-pais.md`; la autoprueba del ejecutable verifica que las reglas estén incluidas.
- Textos de la interfaz movidos de `i18n.jsx` a `frontend/src/locales/{es,en}.json` (argumentos
  `{0}` y plurales con `Intl.PluralRules`), aptos para herramientas de traducción. Prueba que
  ambos idiomas tengan las mismas claves y argumentos y que toda clave usada exista. Guía en
  `docs/traducciones.md`. Corrige «Se exportaron 1 archivo» → «Se exportó 1 archivo».
- `mypy --strict` (más `warn_unreachable`) en todo el backend, sin excepciones por módulo: tipos
  completos en las funciones que faltaban (páginas de pdfplumber, OCR, API con `JSONDict`).
  Detectó que `Api._window` se infería como `None`, lo que dejaba sin revisar el código de los
  diálogos de archivo.

### Añadido (privacidad y uso responsable)
- Diálogo de **primer uso** «Privacidad y uso responsable» (ES/EN): procesamiento 100 % local,
  herramienta de *apoyo* (no garantía de anonimización legal) y revisión obligatoria del resultado,
  más los límites por diseño. Accesible: `role="dialog"`, `aria-modal`, foco atrapado, Esc para
  cerrar, foco devuelto al cerrar y resto de la app `inert` mientras está abierto.
- Casilla «No volver a mostrar»: es lo **único** que se guarda (`responsibleUseDismissed`); nunca
  contenido clínico.
- Botón permanente «Privacidad y uso responsable» en el encabezado para reabrir el diálogo.
- Recordatorio no bloqueante («Revisa el resultado antes de compartirlo») en la primera copia o
  exportación de cada sesión, una sola vez.

### Cambiado
- Botón primario con contraste AA (`teal-700` + blanco, 5,4:1; antes `teal-600`, 3,7:1). Los
  avisos informativos usan `role="status"` y los errores `role="alert"`.
- Tamaño medido de la variante `--ner`: 278 MB (ZIP 98 MB).

### Añadido
- Integración continua (GitHub Actions): `ruff`, `mypy`, `pytest` con cobertura mínima del 70 %
  en Python 3.10, 3.12 y 3.13, build del frontend y build de Windows con PyInstaller.
- Autoprueba del ejecutable sin ventana: `AnonimizeMedical.exe --self-test --self-test-report informe.json`.
- Información de versión de Windows en el `.exe`, inyectada desde `__version__`.
- Pruebas de regresión con *golden files* (`tests/golden/`).
- `CHANGELOG.md` y configuración centralizada en `pyproject.toml`.

### Añadido (lotes en paralelo)
- Extracción de PDF y OCR en paralelo con procesos (`ProcessPoolExecutor`, contexto *spawn*):
  hasta ×2,8 más rápido con 3 procesos en lotes escaneados. Límite configurable en la interfaz
  («Procesos en paralelo», por defecto `min(4, núcleos − 1)`); los archivos empiezan en el orden
  de la cola.
- Cancelación inmediata: un documento en curso se abandona en la página siguiente (también en
  modo secuencial). Tiempo restante estimado (ponderado por tamaño) y archivos en curso en la UI.
- Recuperación: si un proceso muere, sus archivos se reprocesan y el pool se recrea; si los
  procesos no pueden arrancar, el lote sigue en modo secuencial.
- Los procesos hijos aplican el bloqueo de red y el logging seguro; la autoprueba del `.exe`
  verifica el paralelismo (`freeze_support`).

### Añadido (releases)
- Workflow de release (`release.yml`, tags `vX.Y.Z`): compila y prueba las tres variantes,
  publica los ZIP con `SHA256SUMS.txt` y notas tomadas del CHANGELOG; ensayo sin publicar desde
  *Run workflow*. Build de Windows extraído a un workflow reutilizable (`build-windows.yml`).
- `scripts/checksums.py` (crear/verificar sumas) y `scripts/release_notes.py`.
- `docs/release.md` y `docs/signing.md` (firma Authenticode documentada, no activada).

### Añadido (detección con IA)
- Segunda pasada NER opcional (variante `build.bat --ner`, desactivada por defecto) para nombres
  sin etiqueta y organizaciones: modelo multilingüe `xx_ent_wiki_sm` (MIT; se descartó
  `es_core_news_sm` por GPL-3.0), confianza por *beam search* con umbral ajustable, filtro con
  léxico clínico editable (`data/clinical_terms.txt`), respeto de excepciones y de la opción de
  profesionales. Carga sólo los pesos NER sobre el tokenizador del idioma: 127 MB de memoria en
  lugar de 508 MB. Modelo fijado por hash en `requirements-ner.txt`; nunca se descarga en tiempo
  de ejecución. `scripts/eval_ner.py`, `docs/ner.md`; CI con job NER y variante Windows `ner`.

### Cambiado
- **OCR int8 evaluado y descartado:** los modelos cuantizados ahorran ≤23 MB (8 % de la variante
  `--ocr`) pero reconocen menos palabras, exponen más datos y son más lentos
  (`scripts/eval_ocr.py`, `docs/benchmarks.md`).
- **Sin descargas después del build:** el proceso bloquea toda conexión no local (audit hook de
  Python, proxies anulados) y a RapidOCR se le pasan siempre las rutas de los modelos empaquetados
  (antes los descargaba de internet si faltaban). La autoprueba lo verifica.
- **Variantes de build explícitas:** RapidOCR sólo se incluye con `build.bat --ocr`
  (`BUNDLE_RAPIDOCR=1`); el build base lo excluye aunque esté instalado. El CI compila y prueba
  las variantes base, ocr y tesseract, con OCR real sin conexión.
- **Rendimiento:** la propagación de nombres, apellidos, términos personalizados e
  identificadores usa Aho-Corasick (`pyahocorasick`, BSD-3-Clause, ~115 KB) cuando hay 100 o
  más valores: ×12,9 más rápido con 2 000 pacientes (12,9 s → 1,0 s), sin cambios con pocos
  valores y con salida idéntica. Si falta la dependencia se usa la regex anterior.
  Benchmark: `scripts/bench.py`, resultados en `docs/benchmarks.md`.
- **Privacidad:** el OCR con Tesseract envía la imagen por stdin y lee el texto por stdout, sin
  archivos temporales (antes `pytesseract` escribía la página en `%TEMP%`). Se elimina la
  dependencia `pytesseract`.
- **Privacidad:** los logs ya no incluyen nombres de archivo ni mensajes de excepción (sólo el
  tipo y la pila); las librerías que leen el PDF quedan en WARNING incluso en modo desarrollo.
- **Privacidad:** los «términos adicionales a ocultar» ya no se guardan entre sesiones.
- `--dev` (DevTools) se ignora en el ejecutable distribuido.
- README: secciones de privacidad, limitaciones y matriz de identificadores por país.

### Corregido
- Datos pegados por el OCR a la palabra siguiente («21/08/1985Edad:», «778201Previsión:») quedaban
  visibles aunque se detectaban por su etiqueta. Encontrado con `scripts/eval_ocr.py`.
- Una dirección IP al final de una oración («ref 10.0.12.7.») no se detectaba.
- Con «Ocultar cualquier número largo» activo, un dato reconocido (p. ej. el N° de ficha) se
  marcaba como `[NUMERO]` en lugar de con su marcador específico.

## [1.0.0] - 2026-11-15

### Añadido
- Aplicación de escritorio (PyWebView + React/Tailwind) para anonimizar documentos médicos en
  español e inglés, con salida Markdown o texto plano.
- Detección por etiquetas y patrones, propagación de nombres insensible a tildes.
- Documentos de identidad por país/región con validación de dígito verificador, MRZ y palabras clave.
- Procesamiento por lotes en segundo plano, OCR local (Tesseract / RapidOCR), exportación a
  Markdown, texto, Word y JSON, y lista de excepciones.
- Licencia MIT.
