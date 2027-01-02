# Arquitectura de detección v2

Propuesta de diseño, sin implementar. Se implementará por fases, en PR pequeños, comparando cada paso con el motor actual. El programa no está validado para uso clínico.

Este documento sigue la prioridad arquitectónica del 2027-01-02. Se apoya en estas fuentes:

- la investigación del PR #31 (`docs/investigacion-open-source.md`);
- la revisión de Codex en `codex/revision-automatica` (4a03f6c);
- el benchmark MEDDOCAN de Codex (`codex/benchmark-meddocan`, d2b7de2);
- los controles de domicilios (`codex/qa-domicilios`, 3297c65);
- la medición multiformato (`codex/fuzz-formatos`, da6a1a6).

Cada técnica se marca con su origen:

- **A**, técnica comprobada en un proyecto externo;
- **B**, adaptación propia;
- **C**, propuesta arquitectónica de Codex;
- **D**, hallazgo experimental de nuestro software.

## 1. Por qué ahora: la causa estructural de las fugas recientes (D)

Las revisiones de Codex de #20, #21 y #27 encontraron una variante nueva en cada ronda:

- direcciones en dos y tres líneas;
- numeración con o sin coma, con guion o con «N°»;
- «Depto», «Interior», «CP»;
- resultados tras un domicilio («Hb=13.2», «Na+=139», «SpO₂=98%», «Tº=37,2»).

Cada corrección fue puntual. Las causas comunes son cinco.

1. **El alcance del valor se decide línea a línea.** Cada regla tiene sus propias expresiones regulares y un número fijo de líneas: `_cut_value`, `_next_line`, `_continuation_kind`, `_house_part`. Ninguna estructura sabe que «AV.», «Los Aromos», «2345» y «Depto 601» forman un mismo campo.
2. **Un valor se oculta solo si se puede buscar como literal.** El detector registra el valor (`Knowledge.add_value`) y luego busca ese texto en todo el documento. Un fragmento que no sirve como literal, como un número solo («2345»), no se oculta ni siquiera en su posición: buscarlo en todo el texto borraría valores clínicos iguales. Hoy lo detiene la segunda capa, pero el documento queda bloqueado.
3. **No hay un modelo clínico.** Los límites clínicos son listas sueltas: `_CONT_UNIT_RE`, `EQUATION_RE` (#27) o las palabras de `_CLINICAL`. Cada fuga de la revisión de Codex (3421c1b) nació de una de esas listas: se perdía el dato clínico o se exponía el domicilio.
4. **La normalización del patrón no coincidía con el texto.** «Nº 1234» se buscaba como «no 1234» (#33). Un error de la capa común afecta a todas las reglas a la vez.
5. **Riesgo de errores compartidos.** Si el detector y el verificador usan la misma expresión, fallan en los mismos casos. Hoy el verificador de Python no importa nada del detector. El de Rust solo usa `strip_accents`. En el #20, la numeración de la tercera línea ya usa un criterio propio del verificador, más amplio.

## 2. Qué se toma de cada fuente

| Técnica | Origen | Fuente (commit, archivo, función) | Licencia | Adaptación |
|---|---|---|---|---|
| Mapas de inclusión y exclusión con precedencia | A | Philter UCSF 4da3cf3, `philter.py`, `get_exclude_include_maps` (l. 703): un intervalo de exclusión solo se agrega si no se superpone con uno de inclusión, y al revés. Los filtros se aplican en orden, y `regex_context` sobrescribe ambos mapas. | BSD-3 | Dos mapas por documento: protección clínica y evidencia de identidad. La precedencia depende de la **fuerza** de la evidencia, no del orden de los filtros (sección 5). |
| Reemplazo carácter a carácter conservando la puntuación | A | Philter, `transform_text_asterisk` (l. 817). Usa `[^a-zA-Z0-9*]` como puntuación. | BSD-3 | **No se copia.** Esa clase trata «á», «ñ» y «ü» como puntuación y los deja a la vista. Nuestro reemplazo sigue con marcadores por intervalo. |
| Reconocedores con validador y explicación | A | Presidio 8d2bd1c: `PatternRecognizer.validate_result` e `invalidate_result`, `AnalysisExplanation` | MIT | Cada candidato lleva la lista de reglas que lo respaldan (identificadores de regla y posiciones, nunca el texto). Los validadores de RUT y DNI ya existen (`validators.py`). |
| Contexto alrededor de la entidad | A | Presidio, `LemmaContextAwareEnhancer` (`context_similarity_factor` 0,35, prefijo y sufijo en palabras) | MIT | Sin puntajes continuos: el contexto sube o baja la evidencia de nivel (débil, media o fuerte). |
| Resolución de superposiciones | A, con cambio | Presidio, `remove_duplicates` (`entity_recognizer.py:277`) y `_remove_conflicts_and_get_text_manipulation_data` (`anonymizer_engine.py:133`). Con `REMOVE_INTERSECTIONS` recorta la entidad de menor puntaje. | MIT | **No recortar.** Recortar puede dejar a la vista un fragmento identificable. Los intervalos a ocultar se **unen**, y gana la categoría de mayor evidencia. |
| Verificador que no reutiliza el detector | A | anonimizacion-trauma c9b5d66, `src/verify.py` (no importa `anonymize.py`) | MIT | Ya aplicado (#20). Se mantiene y se audita en cada PR (sección 6). |
| Gazetteer con disparador | A | anonimizacion-trauma, `config/gazetteers.yaml` | MIT | Epónimos solo tras «síndrome», «signo», «enfermedad», «reflejo» o «maniobra de». |
| Revisión antes de aplicar | A (solo concepto, AGPL) | doc_redaction 5a5a46a (descripción) | AGPL-3.0 | Sin código. El caso ambiguo va a revisión en el semáforo. |
| Representación de campos, secciones y continuaciones | C | Síntesis de Codex a partir de sus revisiones | — | Sección 3 |
| Posiciones originales y coordenadas del PDF | B | `clean_with_map` (#28) y PageMap (`redact_pdf.py`, `rust/pdf/src/redact.rs`) | propia | El analizador trabaja sobre el texto ya limpio, que conserva el mapa a cada carácter y caja del PDF. |

No se incorpora ninguna dependencia, modelo ni diccionario externo. Las listas clínicas serán propias y breves, sin copiar diccionarios con licencia. MEDDOCAN solo se usa en train y dev para revisar ejemplos. Test queda reservado para la evaluación de Codex.

## 3. Fase 1: analizador estructural

Nuevo módulo `backend/anonymizer/structure.py` y su equivalente `rust/core/src/structure.rs`. Es una función pura, sin estado global:

```
analyze(text, page_starts) -> Layout
Layout  = lines[], sections[], records[], fields[]
Line    = (start, end, page, kind)      kind: blank | heading | label | table_row | record | text
Section = (start, end, title_span, kind) kind: personal | clinical | unknown
Record  = (start, end)                  una fila o un paciente de un listado
Field   = (label_span, kind, segments[(start, end)], closed_by, ambiguous)
          kind: name | address | id | date | phone | email | other
          closed_by: label | clinical | section | record | page | blank | limit | end
```

**Posiciones.** Todo se expresa en posiciones del texto que recibe el detector. Ese texto ya pasó por `clean_with_map` (#28), así que el PDF conserva la correspondencia carácter → caja. Ningún campo concatena texto: sus segmentos son intervalos del original.

**Clasificación de líneas.** Por rasgos propios de cada línea:

- encabezado Markdown o mayúsculas breves;
- etiqueta conocida seguida de «:», «=» o tabulación;
- fila de tabla (`|`, dos o más tabulaciones);
- inicio de registro («Cama N», «Cubículo N», una fila por paciente);
- línea en blanco.

**Alcance del valor.** Empieza tras el separador y termina en el primer límite que aparezca:

- otra etiqueta;
- separador fuerte (`VALUE_STOP_RE`);
- el comienzo de una expresión clínica, que da la fase 2;
- el fin de la línea.

**Continuación por gramática de campo, no por número de líneas.** Cada tipo de campo declara qué líneas acepta a continuación. Para un domicilio:

- calle (palabras, con número o sin él);
- numeración (número con letra o sufijo y, si hay, la comuna con mayúscula);
- unidad («Depto», «Block», «Casa», «Of.», «Interior» más número);
- comuna (hasta tres palabras con mayúscula y sin cabeza clínica).

El campo se cierra en el primer límite estructural:

- otra etiqueta o una expresión clínica;
- una sección clínica nueva («Diagnóstico», «Indicaciones»);
- un registro nuevo o una fila de tabla;
- más de dos líneas en blanco;
- un salto de página (ver abajo);
- el límite de recursos.

**Límites de recursos.** Como máximo 6 líneas y 240 caracteres por campo, y 64 etiquetas por línea. Si se llega al límite y la línea siguiente todavía tiene forma de domicilio, el campo queda `ambiguous`. No se extiende más ni se descarta en silencio.

**Pacientes y páginas.** Un campo nunca cruza un registro ni una sección. Puede seguir en la página siguiente solo si terminó en la última línea de la página y la primera línea de la página siguiente tiene forma de continuación. En ese caso se marca `ambiguous` y va a revisión.

**Cambio central: ocultar por posición.** El detector oculta los segmentos de un campo personal **en su posición**, además de registrarlos como literal cuando sirven para buscarse en el resto del texto. Un número solo dentro de un domicilio («2345») se oculta donde está sin afectar a un «2345» clínico en otro lugar. Esto resuelve la causa 2.

**Revisión.** Un campo ambiguo aparece en los avisos del resultado con su tipo, página y posición, sin el valor. El semáforo lo muestra en amarillo.

## 4. Fase 2: protección clínica contextual

Nuevo módulo `clinical.py` y `clinical.rs`:

```
find_clinical(text) -> ClinicalSpan[]
ClinicalSpan = (start, end, kind, rule)
kind: lab | vital | dose | drug | dx | icd10 | unit | eponym | procedure
```

Reconocedores estructurados, no palabras sueltas:

- **Resultado:** nombre de análisis conocido, signo o subíndice normalizado (`Na+`, `SpO₂`, `Tº`, `T°`), «=» o «:», número y unidad opcional: «Na+=139», «K+=4,1», «SpO₂=98%», «Hb: 13,2 g/dL».
- **Signo vital:** «PA 120/80 mmHg», «FC 88 lpm», «T° 37,2 °C», «Sat 98 %».
- **Dosis:** número, unidad y frecuencia opcional: «850 mg», «1 comp c/8 h», «20 mg en la noche».
- **Fármaco:** principio activo de una lista propia breve, seguido de una dosis o precedido de «Rp:»: «Metformina 850 mg».
- **Diagnóstico:** tras «Diagnóstico:», «Dg:» o «Hipótesis diagnóstica», o una frase de la lista propia: «Diabetes mellitus tipo 2».
- **CIE-10:** `[A-TV-Z]\d{2}(\.\d{1,2})?` en contexto de diagnóstico o de lista de códigos.
- **Epónimo:** solo tras un disparador («Síndrome de Sjögren», «signo de Babiński»).

**Normalización de nombres clínicos.** Se quitan «°», «º», «+» y «⁺», y los subíndices pasan a dígitos. Las letras latinas se conservan tal cual (Philter usa `[^a-zA-Z0-9]`, que aquí sería un error).

**Sin listas blancas absolutas.** Un intervalo clínico **nunca** protege evidencia fuerte de identidad. Por ejemplo, «Parkinson» como apellido del paciente registrado por etiqueta, dentro de «enfermedad de Parkinson», pasa a revisión (sección 5).

**Independencia.** El verificador **no** importa `clinical.py`. Conserva sus propias medidas (`_CONT_UNIT_RE`, `_CLINICAL`), más amplias y simples. Si ambos coincidieran, un error clínico del detector también se heredaría en la verificación.

## 5. Fase 3: evidencia y decisión

```
Evidence  = (rule, source, strength, polarity)
  source:   label | pattern | validator | context | dictionary | repetition | ner | clinical | ocr
  strength: fuerte | media | débil   (niveles discretos; no son probabilidades)
  polarity: identidad | clínica
Candidate = (start, end, category, evidence[])
Decision  = ocultar | conservar | revisar
```

**Niveles de ejemplo.**

- *Fuerte:* RUT con dígito verificador válido, correo, teléfono con forma de teléfono, segmento de un campo personal por etiqueta.
- *Media:* literal registrado que reaparece en otro lugar, nombre tras un contexto de persona.
- *Débil:* secuencia con mayúsculas sin contexto, coincidencia NER sin otra evidencia.
- La calidad OCR baja de la página hace que «conservar» pase a «revisar».

**Tabla de decisión**, fija y documentada. Codex calibrará los niveles con su corpus:

| Identidad \ Clínica | sin evidencia clínica | con evidencia clínica |
|---|---|---|
| fuerte | ocultar | ocultar y revisar |
| media | ocultar | revisar (oculto hasta aceptar) |
| débil | ocultar, como hoy | conservar |
| ninguna | conservar | conservar |

**Superposiciones.** Los intervalos a ocultar se unen y nunca se recortan. La categoría la da la evidencia más fuerte. Un intervalo clínico no parte uno a ocultar.

**Trazabilidad.** El resultado guarda, por decisión, la posición, la decisión y los identificadores de regla. No guarda texto. El registro solo recibe recuentos.

## 6. Qué no cambia

- Procesamiento local y sin descargas, el aislamiento de procesos y la cancelación.
- Los formatos de salida y los marcadores.
- La segunda capa como verificación final independiente. Cada PR de esta serie incluye la comprobación `grep -n "^from\|^import" backend/anonymizer/guard.py` y su equivalente en Rust: el verificador no debe importar `structure`, `clinical` ni `detector`.
- La paridad Python/Rust, comprobada con `check_engine_parity.py`, `check_guard_parity.py` y un nuevo `check_structure_parity.py`.
- `rust/golden` no se regenera. Si un cambio justifica editar un caso, se edita ese campo y se explica.

## 7. Plan de PR y dependencias

| PR | Contenido | Base | Cambio de comportamiento |
|---|---|---|---|
| F1a | `structure` en ambos motores, pruebas y paridad. Se calcula y se mide (tiempo y memoria), sin usarse todavía. | `main` | ninguno |
| F1b | El detector usa los campos de domicilio, con ocultación por posición y campos ambiguos a revisión. Reemplaza la cadena `_next_line` / `_house_part`. | tras #20 | sí, medido |
| F2a | `clinical` en ambos motores con los ejemplos críticos y controles negativos. Sin uso todavía. | `main` | ninguno |
| F2b | El alcance del valor y las continuaciones usan `clinical`. Reemplaza `EQUATION_RE`. | tras #27 | sí, medido |
| F3a | `Evidence` y trazabilidad sobre los intervalos actuales, con la misma salida. | tras F1b y F2b | ninguno |
| F3b | Tabla de decisión y casos «revisar» en el semáforo | tras #21 y F3a | sí, medido |

Orden de fusión sugerido para los PR abiertos, sujeto a la aprobación de Codex y a tu autorización: #32, #28, #30, #26, #33, #31, #27, #20, #21, #29. Después de cada fusión hay que sincronizar y volver a correr el CI, porque hay conflictos conocidos en `context_names.rs`, `test_corpus_eval.py` y `CHANGELOG.md`.

## 8. Medición en cada paso

Se compara cada PR con el motor anterior con las mismas herramientas y los mismos corpus:

- `eval_fuzz.py`: 10 000 documentos; sensibilidad, precisión, documentos con fuga, falsos positivos y clínico conservado.
- `eval_fuzz_exports.py`: entregas con fuga por formato.
- `qa_domicilios.py` de Codex, sin modificarlo.
- MEDDOCAN train y dev, con la herramienta de Codex, sin usar test para diseñar.
- Tiempo por documento y memoria máxima con el corpus sintético grande.
- Diferencias de salida entre el motor anterior y el nuevo, caso por caso, revisadas a mano antes del PR.

**Punto de partida** (main, fuzz de 10 000 documentos): 2881 documentos con alguna fuga, 563 falsos positivos y 98,85 % de texto clínico conservado. Con la segunda capa del #20: 375 TXT entregados con fuga y 0 documentos limpios bloqueados.

## 9. Riesgos

- **Regresión oculta por un cambio estructural.** Se mitiga con pasos sin cambio de comportamiento (F1a, F2a y F3a), la comparación caso por caso y el golden.
- **Más «revisar» en verde clínico.** Se medirá; si los documentos limpios en revisión suben mucho, se ajustan las gramáticas, no los umbrales de las pruebas.
- **Errores compartidos con la segunda capa.** El verificador no importa los módulos nuevos; se audita en cada PR.
- **Costo de CPU.** El análisis es lineal en el número de líneas. Si supera un 10 % del tiempo del detector, se optimiza antes de activarlo.
