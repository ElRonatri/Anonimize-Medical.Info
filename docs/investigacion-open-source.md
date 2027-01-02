# Investigación: técnicas de anonimización de código abierto

Fase 1 de la integración selectiva. Se leyó el código fuente real de cada proyecto y se comparó
con lo que ya hace Anonimize Medical (Python y Rust). El objetivo es adoptar técnicas con beneficio
claro, no copiar código.

## Método y límites

- Se clonó cada repositorio (`git clone --depth 1`) en una carpeta temporal, solo para leerlo.
  No se ejecutó código de ellos ni se instaló ninguna dependencia.
- No se envió ningún documento ni dato a servicios externos.
- **AGPL-3.0** (doc_redaction, anonimizador): solo estudio conceptual. No se copió código, ni
  siquiera fragmentos. Las ideas que se adopten se implementan desde cero.
- **MEDDOCAN**: solo se revisó la estructura y el esquema de anotación. El benchmark es tarea de
  Codex; no se duplicó ni se tocó su corpus.
- Las cifras de impacto son mediciones propias sobre el corpus sintético del proyecto
  (`scripts/eval_fuzz.py`, 10 000 documentos, semilla fija) o estimaciones marcadas como tales.
  No son una validación clínica.

| Proyecto | Licencia | Commit examinado | Fecha | Versión |
|---|---|---|---|---|
| [Presidio](https://github.com/data-privacy-stack/presidio) | MIT | `8d2bd1cb802031550ef73502b30124f381d63272` | 2026-12-31 | analyzer 2.2.366 |
| [Philter UCSF](https://github.com/BCHSI/philter-ucsf) | BSD-3-Clause | `4da3cf31c9bfbfd66c66b141c45ba7a47628dd0a` | 2023-09-29 | — |
| [anonimizacion-trauma](https://github.com/hoseStr/anonimizacion-trauma) | MIT | `c9b5d666f00b6f92e377f3bc8c06d4cbba832371` | 2026-10-16 | — |
| [doc_redaction](https://github.com/seanpedrick-case/doc_redaction) | AGPL-3.0 | `5a5a46ac8003a434d2ec969e8cfc5ee8aab393fa` | 2026-12-27 | — |
| [anonimizador](https://github.com/xabimr/anonimizador) | AGPL-3.0 | `482b6d5d8a64d22b6277d243b29e4f981c3c5acb` | 2026-11-07 | — |
| [SPACCC_MEDDOCAN](https://github.com/PlanTL-GOB-ES/SPACCC_MEDDOCAN) | CC BY 4.0 (corpus) | `783a6df385c975b328c99bcffb54196a9ba4078a` | 2019-10-10 | — |

## 1. Presidio (Microsoft, MIT)

**Arquitectura.** Dos servicios: `presidio-analyzer` encuentra entidades y `presidio-anonymizer`
las reemplaza. Aparte está `presidio-image-redactor` (OCR con Tesseract y cajas). El analizador
reúne *recognizers*: patrones regex con puntuación, listas, NER de spaCy o transformers, y
validadores (checksum).

**Técnicas, con archivos de referencia.**

| Técnica | Dónde |
|---|---|
| Patrón con puntuación fija; `validate_result` sube a 1,0 o baja a 0 según checksum | `presidio_analyzer/pattern_recognizer.py` (`analyze`, `validate_result`, `invalidate_result`) |
| Mejora por contexto: palabras clave antes de la entidad suman 0,35 y fijan un mínimo de 0,4 | `context_aware_enhancers/lemma_context_aware_enhancer.py` (`enhance_using_context`) |
| Duplicados: se descarta un resultado contenido en otro del mismo tipo con puntuación igual o mayor | `entity_recognizer.py` (`remove_duplicates`) |
| Conflictos entre tipos: fusionar los contenidos o recortar el de menor puntuación | `presidio_anonymizer/anonymizer_engine.py` (`_remove_conflicts_and_get_text_manipulation_data`), `entities/conflict_resolution_strategy.py` |
| Normalizador: pliega el ancho completo y quita invisibles, conservando el mapa de posiciones | `text_normalizers/full_width_and_invisible_chars_normalizer.py` |
| Lista de permitidos exacta o por regex | `analyzer_engine.py` (`_remove_allow_list`) |
| Imagen: preprocesado (bilateral, umbral adaptativo por segmentos, reescalado, contraste), OCR y verificación dibujando las cajas | `presidio_image_redactor/image_processing_engine.py`, `image_pii_verify_engine.py` |
| Reconocedores de España: NIF y NIE con letra de control | `predefined_recognizers/country_specific/spain/` |

**Pros.** Diseño modular y probado. La puntuación por contexto es simple y explicable. El
normalizador conserva las posiciones, que es lo difícil.

**Contras.** Sin NER de spaCy el recall en nombres es bajo. Los modelos pesan cientos de MB
(`es_core_news_lg`, unos 560 MB). La puntuación **no es una probabilidad calibrada**, aunque se
presenta en [0, 1]. No tiene reconocedores de Chile (RUT).

**Compatibilidad.** Python puro con spaCy. El ejecutable Rust no puede depender de él. Integrarlo
entero duplicaría lo que ya hacemos y añadiría cientos de MB.

**Qué ya tenemos.** Patrones con checksum (RUT módulo 11, DNI/NIE), contexto por etiquetas y
frases («derivo a…»), lista de excepciones valor por valor, resolución de solapes en `Redactor`
y NER local opcional (`xx_ent_wiki_sm`, 11 MB, `docs/ner-local.md`).

**Adoptar.**
- *Normalización de invisibles y ancho completo con mapa de posiciones.* Implementación propia.
  Hecho en **#28** (detector y PDF) y en **#20** (verificador, lectura propia e independiente).
  Medido: antes, 6 de 9 casos dejaban datos a la vista (RUT con espacio de ancho cero, nombre en
  prosa, correo); ahora 0.
- *Puntuación por evidencia* como base de la mejora B (ver «Propuestas»), sin presentarla como
  probabilidad.

**Descartar.** Integrar Presidio o spaCy `es_core_news_*` en el ejecutable (tamaño; y la licencia
de esos modelos debe verificarse en su ficha antes de cualquier uso, porque no es la misma que la
de spaCy). El preprocesado de imagen de Presidio depende de OpenCV; se evalúa en E con medios
propios.

## 2. Philter UCSF (BSD-3-Clause)

**Arquitectura.** Un archivo de configuración (`configs/philter_delta.json`, 313 filtros) ordena
filtros `regex`, `regex_context`, `set` (listas) y `pos_matcher` (NLTK). Cada filtro marca
«excluir» (es PHI) o «incluir» (es seguro).

**Técnicas.**
- *Precedencia excluir/incluir por coordenadas.* Un tramo ya marcado como seguro no se marca como
  PHI, y al revés, salvo los filtros `regex_context`, que mandan sobre ambos
  (`philter_ucsf/philter.py`, `get_exclude_include_maps`).
- *Salida por defecto cerrada.* En `transform_text_asterisk` todo carácter alfanumérico que **no**
  esté en el mapa de incluidos se reemplaza por «*». Lo desconocido se oculta.
- *Listas grandes.* Lista blanca de 195 253 palabras (3,2 MB) y listas negras de nombres y
  apellidos (3,5 MB), con los falsos positivos ya quitados (`filters/whitelists`,
  `filters/blacklists`).
- *266 regex «safe»* para términos clínicos frecuentes (`filters/regex/safe/`).

**Pros.** Recall muy alto por diseño: lo que no se reconoce como seguro se tapa.

**Contras.** Pierde mucha información clínica: todo término fuera de la lista blanca desaparece.
Listas en inglés (i2b2, UCSF). Depende de NLTK para POS. El código es de 2018–2023.

**Compatibilidad.** Las listas en inglés no sirven tal cual. La precedencia sí es aplicable.

**Qué ya tenemos.** Léxico clínico (`backend/anonymizer/data/clinical_terms.txt`, compartido con
Rust por `include_str!`) y una regla equivalente a la precedencia: dentro del valor de una
etiqueta de nombre manda la etiqueta sobre el léxico clínico.

**Adoptar.** La idea de que lo desconocido **no** se entrega en verde: ya la aplica el semáforo
(#21), que exige revisión para secuencias con mayúscula fuera del léxico. No se adopta el
reemplazo por defecto, porque destruye datos clínicos (prioridad 2).

**Descartar.** Listas en inglés y NLTK (tamaño y compatibilidad). No usar listas blancas
absolutas: una palabra de la lista puede ser un apellido real («Rosa», «Pastor»).

## 3. anonimizacion-trauma (MIT)

**Arquitectura.** Canal por lotes en Python para notas de urgencia de trauma en español
(`src/normalize.py`, `quality.py`, `anonymize.py`, `verify.py`, `ner_review.py`). Capa A regex,
capa B gazetteers con disparador, capa C NER de spaCy **solo para revisión manual**.

**Técnicas.**
- *Verificador independiente «tonto».* `src/verify.py` no importa nada de `anonymize.py`; sus
  detectores son otros, para no heredar los mismos puntos ciegos.
- *Exclusiones declaradas.* El residuo se clasifica en «esperado» (exclusión declarada en
  `config/gazetteers.yaml`) o «revisar» (`ClasificadorResiduo`).
- *Gazetteer con disparador.* Una institución solo se reemplaza tras «hospital», «clínica» o
  «fundación», y un médico solo tras «dr/dra».
- *Edad generalizada* en rangos, con ≥90 agrupado (Safe Harbor): `_rango_edad`.
- *Advertencia medida sobre el NER*: sin filtros, `es_core_news_lg` produjo 26 078 entidades
  únicas en 3 000 notas (HERIDA como ORG, TRAUMA como LOC).

**Pros.** Muy cercano a nuestro dominio. Pone la medición del residuo en el centro.

**Contras.** Pensado para lotes y RAG, no para documentos sueltos. Teléfonos y documentos de
Colombia.

**Qué ya tenemos.** Verificador independiente en ambos motores (#20), con controles que
demuestran que detectaría una fuga. Reglas de contexto para profesionales.

**Adoptar.**
- Reforzar la independencia del verificador (mejora D). Aplicado en #20: la lectura del texto
  visible es propia del verificador, no la del detector.
- *Edad ≥90.* Hoy «Paciente de 94 años» se conserva. Es un cuasi identificador en poblaciones
  pequeñas. **Se propone** como opción (desactivada por defecto), porque cambia la información
  clínica: decide la persona usuaria.

**Descartar.** Expansión de abreviaturas (fuera de alcance) y el NER de spaCy en español
(tamaño y falsos positivos en mayúsculas, según su propia medición).

## 4. doc_redaction (AGPL-3.0, solo conceptual)

**Arquitectura (descripción, sin código).** Aplicación Gradio para censurar PDF e imágenes. OCR
local (Tesseract o PaddleOCR) o en la nube (AWS Textract), detección con spaCy, GLiNER o AWS
Comprehend, y revisión manual de las cajas antes de aplicar.

**Conceptos.**
- *Revisión de cajas antes de aplicar.* La persona ve y corrige cada caja.
- *Eliminación del texto bajo la caja* al aplicar la censura (además del recuadro negro).
- *Páginas duplicadas* por similitud TF-IDF entre páginas, para censurar una vez.
- *Modelos opcionales pesados* (GLiNER, LLM con 24 GB de VRAM).

**Compatibilidad.** Licencia incompatible para copiar. Depende de servicios en la nube y modelos
grandes, que están prohibidos aquí.

**Qué ya tenemos.** El PDF censurado se rasteriza: la página final es una imagen ya tapada, sin
capa de texto, y el verificador lo comprueba (`rust/pdf/src/inspect.rs`, `file_guard.py`). Es
irreversible por construcción. También tenemos «quitar líneas repetidas» para encabezados.

**Adoptar.** Nada de código. Como concepto: revisar por zonas en la interfaz (ya existe el
resaltado sin valores en el semáforo).

**Descartar.** Servicios en la nube, GLiNER (pesos descargados de Hugging Face en el primer uso,
prohibido) y TF-IDF con scikit-learn (tamaño).

## 5. anonimizador (AGPL-3.0, solo conceptual)

**Arquitectura (descripción).** App de escritorio (pywebview) sobre Presidio, spaCy
`es_core_news_lg` y PyMuPDF, para manuscritos de investigación.

**Conceptos.**
- Marcadores coherentes en todo el lote.
- Listas «siempre» y «nunca».
- Limpieza de metadatos de Word y PDF.
- **Punto débil observado:** la censura de PDF no toca las imágenes, así que un PDF escaneado
  conserva el texto en la imagen.

**Qué ya tenemos.** Marcadores coherentes en «todo junto», términos personalizados y excepciones,
metadatos verificados en DOCX, JSON y PDF, e imágenes siempre tapadas o rasterizadas.

**Adoptar.** Nada nuevo.

**Descartar.** Dependencia de Presidio y spaCy (tamaño).

## 6. SPACCC_MEDDOCAN (CC BY 4.0)

**Qué es.** Corpus de 1 000 casos clínicos sintéticos en español, anotados con 22 tipos (21 en train) en
formato brat (`corpus/train/brat/*.ann`) y guías de anotación en PDF.

**Tipos más frecuentes (train):** TERRITORIO 1 875, FECHAS 1 231, EDAD_SUJETO_ASISTENCIA 1 035,
NOMBRE_SUJETO_ASISTENCIA 1 009, NOMBRE_PERSONAL_SANITARIO 1 000, SEXO 925, CALLE 862, PAÍS 713,
ID_SUJETO 567, ID_TITULACIÓN 471, CORREO 469, ID_ASEGURAMIENTO 391, HOSPITAL 255, FAMILIARES 243.

**Uso.** Benchmark de Codex; no se duplica. Notas para Codex:
- La licencia CC BY 4.0 exige atribución si se redistribuye. No se debe incorporar al ejecutable.
- La edad, el sexo, el país y el territorio son anotaciones que **no** ocultamos a propósito
  (información clínica). Comparar solo las categorías que el producto promete ocultar.

## Hallazgos propios durante la investigación

Al contrastar estas técnicas con nuestro motor aparecieron fugas reales. Se corrigieron en PR
pequeños, con pruebas que fallan con el código anterior:

| Hallazgo | Antes | Después | PR |
|---|---|---|---|
| Invisibles (ancho cero, guion suave, word joiner, NFD) | 6 de 9 casos con datos visibles | 0 | #28 |
| Verificador: texto con invisibles | nombre en prosa y RUT partido pasaban | bloquea | #20 |
| Verificador: restos pegados a un marcador («[ID_1]45.678-5», «juan[EMAIL_1]») | pasaban | bloquea (4+ dígitos) o revisa (2–3) | #20 |
| DOCX releído con huecos por las etiquetas XML | 35 DOCX pasaban o quedaban en revisión con lo que TXT bloqueaba (27 con fuga) | 0 | #20 |
| Nombres con letras latinas fuera del español («João Conceição», «Łukasz Wiśniewski») | visibles con etiqueta y en prosa (28 de 28 casos) | ocultos, epónimos clínicos intactos | #30 (detector), #20 (verificador) |

## Propuestas clasificadas

Escala: alto / medio / bajo. «Riesgo» es el riesgo de una regresión de privacidad o clínica.

| # | Propuesta | Impacto | Esfuerzo | Riesgo | Rendimiento | Beneficio clínico | Estado |
|---|---|---|---|---|---|---|---|
| 1 | Normalizar invisibles y ancho completo con mapa (detector, PDF, verificador) | alto | bajo | bajo | sin cambio medible | neutro | hecho (#28, #20) |
| 2 | Letras latinas extendidas en nombres y en la búsqueda literal | alto | bajo | bajo | sin cambio medible | neutro (epónimos probados) | hecho (#30, #20) |
| 3 | Verificador: restos pegados a un marcador | alto | bajo | bajo | — | neutro | hecho (#20) |
| 4 | Confianza por evidencia (etiqueta, checksum, contexto, léxico, NER) con tres niveles: confirmado, probable, ambiguo → revisión | alto | medio | medio | bajo costo | alto (menos falsos positivos en verde) | propuesto; se presenta antes de implementar |
| 5 | Edad ≥90 como opción | medio | bajo | bajo | — | pierde dato: opcional | propuesto |
| 6 | Reconocedores NIF/NIE como en Presidio | bajo | — | — | — | — | ya existe |
| 7 | Preprocesado OCR adaptativo (deskew, contraste por segmentos) | medio | alto | medio | más CPU | — | evaluar con medición en E |
| 8 | Páginas duplicadas (TF-IDF) | bajo | medio | bajo | más CPU | — | descartado por ahora |
| 9 | spaCy `es_core_news_lg`, GLiNER, Presidio completo, LLM | — | alto | alto | +100 MB a varios GB | — | descartado (tamaño, descargas, licencia por verificar) |
| 10 | Reemplazo por defecto de lo desconocido (Philter) | alto en recall | bajo | alto en pérdida clínica | — | negativo | descartado |

## Siguiente paso

- Esperar la revisión de Codex de #20, #21, #26, #27, #28, #29 y #30.
- Presentar la propuesta 4 (confianza por evidencia) con su diseño y una medición antes de
  implementarla, porque cambia la arquitectura del detector en ambos motores.
