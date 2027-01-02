ESTADO: NO_FUSIONAR

# Revisión acumulativa · sesión 2 de enero de 2027

## Revisión 17:12 UTC · 2 de enero · prevalece sobre el histórico

Sin nuevos SHA respecto a 2bd1f9e. Los 18 PR son integrables con su base individual, incluido #29 aab39a1, que sigue sin checks. Los otros 17 tienen diez éxitos y dos omisiones cada uno. Persisten los conflictos entre ramas descritos más abajo. Mantener los estados individuales del corte previo. Prioridad máxima para #20/#21 antes de cualquier fusión de las reglas.

- [ ] backend/anonymizer/detector.py:506 — P0 #21 47dc332, Python. «Nombre: Jara\nRojas, diego\nPA 120/80» oculta Jara y deja Rojas, diego. Igual con «rojas, diego», «Rojas / Diego» y «Rojas,\nDiego». Verde en los cuatro casos. Se releyeron los dos tokens en 20/20 archivos de esas variantes, TXT, MD, JSON, DOCX y PDF reconstruido. El control «Rojas, Diego» queda oculto. #41 c44cff4 por separado también muestra los cuatro en texto intermedio. No se probó Rust en estas variantes. Resolver en #20 y sincronizar #21. Reconocer continuaciones con cambios de caja, separadores y varias líneas, detenerse antes de PA, verificar contra el original y exigir revisión si hay duda. Nunca permitir verde con tokens expuestos. [Reproductor c6871bf](https://github.com/ElRonatri/Anonimize-Medical.Info/blob/c6871bf/qa/integral/regresiones.py).
- [x] tests/test_rebuild_compat.py:31 — #40 08b667b, 9 pruebas. PDFium reabrió el PDF sintético, preservó SpO2, Na+, Cl- y PA, sin Rojas ni interrogaciones. Pendiente integración con #21.
- [x] tests/test_parallel.py:168 — #38 303604f, 18 pruebas locales pasaron en 47,94 s. Queda el ensayo de cancelación bajo carga simultánea.
- [x] tests/test_structure.py:1 — #35 3607d96, 30 pruebas. #36 f73933e, 48 de test_clinical. #41 c44cff4, 30 de test_comma_name. El éxito aislado no cubre la fuga nueva.

## Corte 4 y comprobación al reanudar · 15:54 UTC

Interrupción tras la lectura de las 09:52 UTC. Límite original 12:02 UTC. No hubo rondas 5–8 en sus horarios. Este resumen prevalece sobre las fichas históricas siguientes. main 38e8a95. 18 PR abiertos, 17 con diez checks exitosos y dos omitidos. #29 sin checks y mergeabilidad desconocida. Los demás son integrables con su base por separado.

**NO_FUSIONAR** #20 6c0a8b0, #21 47dc332, #27 82c3bff, #29 aab39a1, #33 d365492, #35 3607d96, #36 f73933e, #37 a0492a6, #38 303604f, #39 f02002c, #40 08b667b y #41 c44cff4 hasta repetir las comprobaciones pendientes. Para #35, #36 y #38 falta verificar localmente los cambios en delimitación y cancelación. **APROBADO_PARA_FUSION** en alcance aislado sin cambios desde la revisión anterior, #26 9b61d09, #28 a17c8f0, #30 0d00c9a, #31 92f4e5d, #32 03aa56a y #34 bad4991.

- [x] backend/anonymizer/detector.py:466 — #21 2e6cc2c y 47dc332. Nombre partido de aa02ac8 oculto en cinco formatos Python. Na+=139 y Cl-=103 se conservan. La calle con fecha queda roja y bloqueada en los cinco. Marta R0jas repetida requiere revisión, sin archivo.
- [x] backend/anonymizer/rules.py:320 — #39 Python oculta Calle de 9 de Julio 4532 y conserva 5 U de insulina y 2 L de oxígeno. #27 conserva Cl-=103 y #33 SpO₂=98% en texto. Pendiente Rust sobre las correcciones.
- [x] backend/anonymizer/detector.py:721 — #37 Python ya oculta Rojas y R0jas repetidos. #41 oculta Paula Quiroga en «Cama 8: Paula Quiroga | PA 120/80» y conserva PA. #20 solo deja el nombre en texto intermedio. No se infiere entrega.
- [ ] backend/anonymizer/rebuild_pdf.py:124 — P1 #21 47dc332 sigue alterando SpO₂ en PDF. En #40 _encode produce SpO2, Cl- y K+ sin interrogaciones. Falta reabrir el PDF integrado.
- [ ] backend/anonymizer/rules.py:254 — P1 conflicto de #27 con #20, #21, #33 y #41 también en rust/core/src/rules.rs. Consolidar una sola regla y repetir la batería. Mantener tests de #26 al reconciliar con #20/#21. Integrar primero cambios aislados, después reglas reconciliadas y #37/#39/#41, luego #20 → #21 → #29 con CI y #40 antes de validar PDF. Revalidar tras cada paso.

**Exportaciones.** Sobre ff91b41 con codex/fuzz-formatos y semilla 20270101 hubo alertas de fragmento en 369 TXT, 369 MD, 369 JSON, 367 DOCX y 375 PDF reconstruidos por 10.000 intentos de cada formato. No extrapolar a 47dc332. En los dos cortes posteriores de #21 se reabrieron seis salidas del PDF centinela, incluido original rasterizado, sin tokens buscados y con glucosa. Ambos modos PDF bloquearon la muestra mixta con imagen. Sin restos observados en el directorio de prueba. Se leyeron partes del DOCX de salida, pero la entrada DOCX fue rechazada. No se certifica ausencia de imágenes recuperables.

**RapidOCR en ff91b41.** 48 documentos por resolución, seis degradaciones. A 150/200 ppp, extracción acumulada 167,53/216,45 s, 291/302 de 312 cadenas clínicas presentes tras OCR, 2/0 documentos con coincidencia identificable en primera capa, 33/37 PDF entregados, 8/6 revisiones y 7/5 bloqueos. Ninguna coincidencia exacta o aproximada anotada en los entregados. Pico conjunto 756228 KiB, sin atribución individual. Mantener 200 ppp. Herramientas en codex/qa-integral 0373d77.

Quedan sin completar aislamiento bajo carga, cancelación de exportación, cierre abrupto, integración funcional, E2E visual, paridad final y evaluación congelada. No validado para uso clínico.

## Ronda 3 bis · Aviso inmediato de dos fugas verificadas

#21 ff91b41. [Reproducción mínima](https://github.com/ElRonatri/Anonimize-Medical.Info/blob/aceed7a/qa/integral/regresiones.py). En ambos casos Python da verde y se releyó el dato en TXT, Markdown, JSON, DOCX y PDF reconstruido. Rust devuelve pass en texto. Los dos conservan PA 120/80.

- [ ] backend/anonymizer/detector.py:466 — P0 derivado de fuzz-00050. «Nombre: Jara\nRojas, Diego\nPA 120/80» deja «Rojas, Diego» íntegro. Incorporar la continuación invertida al campo de identidad y comprobar independientemente los dos tokens al exportar.
- [ ] backend/anonymizer/guard.py:245 — P0. «Calle de 9 de Julio 4532\nPA 120/80» deja «de Julio 4532». Revisar el final del campo tras el marcador de calle. #39 tampoco resuelve esta familia por sí solo.

## Ronda 3 · MEDDOCAN y regresiones de #37 y #39

Corte 09:22 UTC. 16 PR abiertos. #21 ff91b41 está verde tras la repetición, también pasaron 1.361 pruebas y se omitieron 11 en Python 3.13 local con cobertura. No se determinó la causa del fallo previo. #29 sigue sin checks. Los otros 15 tienen diez éxitos y dos omisiones. Sin conflictos nuevos en las comparaciones por pares.

MEDDOCAN con el evaluador de codex/benchmark-meddocan en #21 ff91b41 y #39 947c2b5 por separado. Cero documentos con discrepancias de intervalos Python/Rust en 500 train y 250 dev por rama. Cobertura completa de la primera capa, sin inferir fugas finales. #21 iguala los recuentos por categoría de main 38e8a95. No se usó test.

|Categoría|train #21 → #39|dev #21 → #39|
|---|---:|---:|
|Calle|515 → 692 de 862|258 → 351 de 434|
|Aseguramiento|1 → 388 de 391|1 → 192 de 194|
|Nombre de paciente|1.001 de 1.009 en ambos|495 de 503 en ambos|

En dev, precisión exacta 95,33 → 95,42 % y sensibilidad 41,87 → 46,66 % para todas las etiquetas. Edad y sexo se conservan deliberadamente y no se cuentan como fugas. La mejora en documentos anotados coexiste con pérdida de dosis en la prueba sintética.

- [ ] backend/anonymizer/detector.py:721 — P0 #37 68fed22 y rust/core/src/detector.rs:872. «Marta R0jas no presenta alergias.\nMarta Rojas.» deja «[PERSONA_2] Rojas.» y si solo se repite R0jas ese token queda visible. Reproducido en texto en ambos motores. Propagar variantes OCR contextualizadas o derivar a revisión antes de entregar. Pendiente ensayo con la segunda capa.

## Ronda 2 · Clínica y domicilios

Corte 08:52 UTC. 15 PR sin conflicto con su base. #21 incorpora 614cd5c. El CI de #21 falló en Python 3.13 (run 53273329621, log denegado). #29 continúa sin checks y #38 aún en curso al consultar. El resto tiene diez éxitos y dos omisiones. Las secciones de cada PR dan el último estado. Las rondas anteriores son históricas.

- [ ] rust/core/src/detector.rs:1 — P1 de integración. Conflicto al combinar #27 con #20, #21 o #29. Reconciliar el reconocimiento de ecuaciones con el límite del domicilio y repetir en ambos motores. También #29 con #26 o #27 en context_names.rs y con #26 en test_corpus_eval.py.

[Batería reproducible](https://github.com/ElRonatri/Anonimize-Medical.Info/tree/a7a35a5/qa/integral). Domicilios de #21, entregas con fragmento / entregas totales en 770 intentos Python por versión, 122/316 en 0ddf418, 72/326 en 12c68ad y 0/344 en ff91b41. En #20 y #21 actuales, 361 bloqueos y 65 revisiones por rama. Solo se buscaron fragmentos anotados.

Clínica, 246 entradas por rama. En #20 y #21 faltaron cadenas de control en 68 textos y en 352 de 836 archivos entregados de 1.230 intentos por rama. El recuento incluye cambios de representación. En #21 Rust faltaron 70 en texto y hubo dos diferencias de controles frente a Python. En #27 faltaron 27 en ambos, con paridad en los controles.

- [ ] backend/anonymizer/rules.py:254 — P0 #20 614cd5c y #21 ff91b41. «Domicilio: Los Aromos 2345 Na+=139» se reduce al marcador de dirección, sin sodio, en TXT, MD, JSON, DOCX y PDF reconstruido de Python. #21 da verde y Rust devuelve pass sin el resultado. Separar el analito del domicilio antes de censurar y verificar conservación al exportar.
- [ ] backend/anonymizer/rules.py:262 — P0 #27 ed625f6. Con «Domicilio: Los Aromos 2345 Cl-=103» ambos motores eliminan el cloruro en texto y Python lo pierde en TXT. Igual con HCO3-=24. Admitir y normalizar signos negativos ASCII y Unicode en la lista clínica, manteniendo protegido el domicilio.
- [ ] backend/anonymizer/detector.py:98 — P0 #33 81e4165. «Domicilio: Los Aromos 2345 SpO₂=98%» pierde la saturación en ambos textos y TXT Python. main mantenía la saturación pero dejaba visible la calle. Exigir ambas propiedades antes de integrar.
- [ ] backend/anonymizer/rebuild_pdf.py:124 — P1 preexistente, #21 ff91b41, Python. SpO₂=98% aislado se convierte en SpO?=98% en PDF reconstruido. Nueve de 41 controles aislados cambiaron en PDF. Usar fuente Unicode con mapa de extracción y verificar al reabrir.

Pendiente la repetición completa con cobertura en Python 3.13 local.

## Histórico de partida

Base main 38e8a95. Ronda 1, 08:22 UTC. #29 sin checks y #35 con un check en curso al consultar. Los demás PR abiertos tienen diez éxitos y dos omisiones. Pruebas en Linux con datos sintéticos.

- [x] CHANGELOG.md:10 — #21 incluye 5463550 del #20.

**Conflictos al combinar ramas.** git merge-tree detecta conflictos en rust/core/tests/context_names.rs entre #20 o #21 y #26 o #27, y entre #26 y #27. También en tests/test_corpus_eval.py entre #20 o #21 y #26. Mantener todas las pruebas al resolver. #28 y #30 editan la misma sección de CHANGELOG.md. Sincronizar después de cada fusión y repetir el CI. #33 también coincide con #28 y #30 en CHANGELOG.md.

## MEDDOCAN y prioridades para Claude

[Evaluador y resultados por categoría](https://github.com/ElRonatri/Anonimize-Medical.Info/tree/d2b7de2/docs/meddocan) de la primera capa sobre main 38e8a95. Python y Rust marcaron los mismos intervalos en los 1.000 casos. En test, cobertura completa de nombres de paciente 499/502, calles 250/413 e ID de aseguramiento 1/198. Investigar estos dos últimos con train, reservando test para evaluación. No activar NER por defecto solo por este resultado. La precisión exacta cayó de 94,87 % a 92,65 %. Estas medidas no representan fugas de archivos finales.

## Medición de exportaciones y corrección para revisar

- [x] backend/anonymizer/detector.py:502 — fuzz-01234 ya oculta la dirección en los cinco formatos en ambos PR. En Rust la calle y el número también desaparecen del texto.
- [x] scripts/eval_corpus.py:43 — present detecta la dirección partida por el encabezado Markdown de fuzz-01234 en ambos PR.
- [x] scripts/eval_fuzz_exports.py:27 — [Medición y método](https://github.com/ElRonatri/Anonimize-Medical.Info/blob/da6a1a63b329abcaae1bc97dcd5f5413202f90a1/docs/fuzzing-privacidad.md). Por 10.000 intentos de cada formato, se detectaron fugas en 407 TXT, 407 MD, 407 JSON, 383 DOCX y 402 PDF. Se releyó el cuerpo visible. La medición excluye OCR y metadatos.
- [x] backend/anonymizer/rules.py:299 — Revisada por separado [la regla de móviles chilenos](https://github.com/ElRonatri/Anonimize-Medical.Info/compare/4e0ad8f...c70dc2c) antes de integrarla. Sobre main, la primera capa de Python pasó de 697 a 347 teléfonos visibles sin aumentar los falsos positivos ni el daño clínico medido. Las pruebas específicas pasaron en ambos motores. El cambio no está incluido en las cifras de exportación. Queda pendiente el ruido OCR.

## Experimento para Claude y Codex · RapidOCR 200 frente a 150 ppp

**Recomendación: mantener de momento 200 ppp y corregir ambos patrones antes de plantear el cambio.** Prueba de Python sobre main 4e0ad8f, sin la segunda capa de los PR #20 y #21. Estos hallazgos son del PDF reconstruido por el evaluador. La comprobación posterior con la API del #21 se detalla más abajo.

| Medida | 200 ppp | 150 ppp |
|---|---:|---:|
| Tiempo acumulado tras calentamiento | 223,75 s | 173,90 s |
| Error de caracteres OCR (CER) | 7,86 % | 9,49 % |
| Cadenas clínicas anotadas presentes | 309/312 | 298/312 |
| PDF con nombre y primer apellido detectados | 0 | 2 |
| PDF con apellido residual confirmado entre las alertas aproximadas | 5 | 0 |
| Bloqueos / páginas sin texto | 0 / 0 | 0 / 0 |

Los 8 documentos sintéticos se repitieron en 6 escenarios, con 48 PDF, 84 páginas y 288 anotaciones de identidad por resolución. Se reutilizaron los mismos bytes por par y se alternó el orden. 150 ppp ahorró un 22,3 % de tiempo, pero en la degradación combinada el CER pasó de 15,57 % a 20,98 %. Una cadena ausente puede reflejar formato, reconocimiento o censura. Los conteos no miden personas distintas ni garantizan ausencia de otras fugas.

- [x] scripts/eval_ocr_degraded.py:85 — El evaluador separa la puntuación y busca también componentes exactos de nombres de al menos cinco caracteres. El #21 corrige los cinco casos a 200 ppp del experimento histórico en main. Ver comprobación de los PDF abajo.
- [ ] scripts/synth_corpus.py:209 — P1. A 150 ppp, escenario todo, sint-003 y sint-007 conservan nombre y primer apellido en «Se adjuntan antecedentes…» de la página 2. Comprobar propagación entre páginas frente a errores de OCR en la primera. Añadir regresiones en ambas resoluciones antes de ajustar la configuración.
- [x] scripts/eval_ocr_degraded.py:108 — Se repitieron las siete combinaciones con alerta y se confirmó el texto en los PDF mediante PDFium. Sin cambios de configuración ni código de la aplicación.

**QA pendiente de Codex:** repetir las siete entradas en Windows con los motores Python y Rust y la segunda capa activa. Separar PDF bloqueados, entregados y enviados a revisión. Verificar visualmente la página 2 y el semáforo.

[Método y scripts](experimentos/rapidocr-4e0ad8f/) · [Resumen por escenario](experimentos/rapidocr-4e0ad8f/resumen.csv) · [96 mediciones](experimentos/rapidocr-4e0ad8f/resultados.jsonl) · [Repetición de alertas](experimentos/rapidocr-4e0ad8f/contrastes.txt)

## PR #20 · Segunda capa de privacidad

Última revisión: 614cd5c frente a 5463550. NO_FUSIONAR por pérdida clínica.

- [x] backend/anonymizer/guard.py:243 — Corregida la línea vacía entre AV. y BRASIL 1234. Repetido en ambos motores.
- [x] backend/anonymizer/detector.py:502 — Corregida la dirección partida tras AV. PEDRO en ambos motores.
- [x] backend/anonymizer/detector.py:502 — Los cinco formatos conservan el diagnóstico, la glucosa, la presión y la atorvastatina en Python. En Rust confirmé diagnóstico y glucosa sobre el texto.
- [x] backend/anonymizer/guard.py:262 — Los cinco formatos ya ocultan Brasil 1234/5, Colón 1234-B y 21 de Mayo 987.
- [x] backend/anonymizer/detector.py:513 — Ya se oculta Depto 503, Providencia tras Los Aromos 1234.

[Controles de domicilios](https://github.com/ElRonatri/Anonimize-Medical.Info/blob/3297c65/scripts/qa_domicilios.py). En cada PR pasaron los 55 controles anteriores en Python, incluidos los clínicos. Los casos adicionales siguientes no están en esa batería.

- [x] backend/anonymizer/detector.py:515 — Corregidas «2345, Depto 601, Providencia» y «2345, Providencia» en la tercera línea del domicilio. Verificado en los cinco formatos de Python y en el texto Rust de #21.
- [x] backend/anonymizer/guard.py:253 — P0 resuelto para las variantes sin coma, con N° y con guion después de Los Aromos.
- [x] backend/anonymizer/rules.py:256 — #20 y #21 ya impiden entregar Interior=403 después de cuatro espacios y los demás fragmentos del corpus en los cinco formatos Python.
- [x] backend/anonymizer/detector.py:516 — P0 resuelto. «2345, Providencia Hb=13.2» conserva Hb en los dos motores del #21 y oculta el domicilio.

- [x] backend/anonymizer/guard.py:358 — Eliminado el límite de tres campos en Python y Rust. Repetí en Python las 24 permutaciones de la prueba siguiente con D = «J18.9 | I10 | E11.9 | N18.3». Ambos PR denegaron la copia simulada y la exportación a TXT, MD, JSON y DOCX en todos los órdenes, incluidos los ocho que fallaban.
- [x] backend/anonymizer/guard.py:358 — Corregido el caso anterior con un solo diagnóstico en #20 y #21. Encabezado «Entrega de turno», cinco filas de REC_NAMES de tests/test_guard.py, separador « | », C = Cama {i}, D = J18.9, E = 54 años, N = nombre. Los 24 órdenes bloquearon la copia y las cuatro exportaciones.
- [x] backend/anonymizer/guard.py:351 — Con los diagnósticos escritos de REC_DX, los dos PR detuvieron las cuatro exportaciones y la copia en los 24 órdenes anteriores. Pasaron 190 pruebas locales de verificación, semáforo y métricas en #21.
- [x] backend/anonymizer/guard.py:340 — Las dos variantes anteriores con edad y nombre sin puntuación ya se detienen en ambos PR, incluida la autorización de copia.
- [x] backend/anonymizer/guard.py:378 — «{nombre} | Cama {i} | {diagnóstico}» ya bloquea TXT y el semáforo marca rojo. Pasaron 158 pruebas locales de guard y review en #21.
- [x] backend/anonymizer/guard.py:326 — Las variantes anteriores «54 años, {nombre}» y «F 54 años | {nombre}» se detienen en ambos PR.
- [x] backend/anonymizer/guard.py:537 — La lista corta de dos filas «{nombre} — {diagnóstico}» ya se detiene en los cuatro formatos y al copiar con el documento original. Pasaron 155 pruebas locales de guard y review en #21. Se simuló la copia sin escribir en el portapapeles del sistema.
- [x] backend/anonymizer/guard.py:240 — Las 16 combinaciones anteriores de fuzz-00053 quedan bloqueadas en cada PR. El #21 marca rojo para las cuatro variantes. Pasaron 152 pruebas locales de guard y review en #21. Se verificó la autorización de copia sin escribir en el portapapeles del sistema.
- [x] backend/anonymizer/guard.py:236 — Ambos PR bloquean el TXT con coma, punto y coma, espacio, barra vertical o guion antes de RUT. El #21 marca rojo en los cinco casos. También se verificó el bloqueo con punto y coma en Markdown, JSON y DOCX. Pasaron 87 pruebas locales de guard y review en #21.
- [x] backend/anonymizer/guard.py:379 — REF137755130, 137755130@example.org y 775 ya no autorizan el RUT 13.775.513-0 en TXT ni en la verificación de copia. Pasaron las 68 pruebas locales de guard.

## PR #21 · Semáforo de privacidad

Última revisión: ff91b41 frente a 12c68ad. NO_FUSIONAR por pérdida clínica y CI. 549 pruebas dirigidas locales pasaron.

- [x] backend/api.py:962 — Repetí el recorrido start_batch → review_documents → export_document con RapidOCR a 200 ppp y un trabajador. Los cinco PDF de sint-001 (limpio, inclinado y bajo contraste) y sint-005 (limpio y bajo contraste) salieron en verde. Al releerlos con PDFium no aparecieron los apellidos «Núñez» ni «Espinoza» que motivaron la revisión.
- [x] backend/api.py:744 — Los 24 órdenes con varios códigos dieron rojo. La prueba de regresión también verifica que se conserven los cuatro códigos clínicos.
- [x] backend/api.py:825 — A 150 ppp, sint-003 y sint-007 con degradación combinada continúan en amarillo. No se escribió ningún PDF sin aceptar las alertas. Sigue pendiente la anonimización antes de la revisión manual.
- [x] backend/api.py:744 — #21 ya no entrega los fragmentos del grupo de separadores.

[QA reproducible](https://github.com/ElRonatri/Anonimize-Medical.Info/tree/22434b3/qa/integral). 154 casos × 5 formatos en Python por PR. Los #20 y #21 coinciden. De 770 intentos por PR, las entregas con fragmentos pasaron de 122 a 72, las entregas totales de 316 a 326. Los 72 corresponden a 18 por familia (Interior, Depto, CP, Piso). 334 bloqueos y 110 revisiones. No se perdió el control clínico en las entregas. Coincidencia de los 154 controles de texto Python/Rust del #21. La muestra es adversarial, sin estimar prevalencia.
- [x] tests/test_review.py:161 — La aceptación de páginas se asocia al ID del documento. Pasaron las pruebas de sustitución y reordenamiento y las 11 pruebas locales de revisión en total.

## PR #22 · Métricas del corpus

Última revisión: 77aff2d frente a 4ee02d7. APROBADO_PARA_FUSION para el cambio de medición.

- [x] scripts/eval_fuzz.py:183 — Se separan estimaciones de texto y entregas TXT escritas y releídas. Pasaron seis pruebas locales y la séptima al cargar el backend del #20. El evaluador distinguió el bloqueo original de las dos variantes entregadas con fuga. No se repitió la campaña completa de 10 000 documentos.

## PR #23 · NER local

Última revisión: d836c2c frente a 0a8f9e7. APROBADO_PARA_FUSION para el cambio de NER y las métricas heredadas de #22.

- [x] backend/anonymizer/ner.py:57 — El filtro clínico se aplica dentro de NER. Con NER desactivado, el TXT de «Acude con su madre renata rama para control.» vuelve a ocultar el nombre. Pasaron 30 pruebas locales y se omitieron 10 por falta del modelo opcional. El job NER del CI pasó.

## PR #24 · Rendimiento de RapidOCR

bf294e3 aprobado en la revisión anterior y ya fusionado. No se midió localmente el ahorro de RAM en Windows.

Las aprobaciones de #22 y #23 se limitan a sus cambios. Estas ramas no incluyen la segunda capa del #20. Repetir los controles sobre la integración final.

## PR #25 · Documentación Rust

Última revisión: 1729b88 frente a 67abcf2. APROBADO_PARA_FUSION para este cambio documental.

- [x] README.md:275 — Se distingue el proceso hijo de pdfium de la sesión compartida de RapidOCR y el ejecutable de Tesseract.
- [x] README.md:281 — Se distingue el PDF reconstruido de texto predeterminado del modo de apariencia original con imágenes.

## PR #26 · Móviles chilenos

Última revisión: 9b61d09 sin cambios. APROBADO_PARA_FUSION según el alcance revisado. CI verde.

- [x] backend/anonymizer/rules.py:299 — Mismo cambio de código que c70dc2c, con pruebas Python y Rust. Repetido en Python con 56 9 48142336 y PA 120/80. El teléfono se oculta y la presión se conserva. La autoría original de esta regla es de Codex, conviene una segunda revisión independiente.

## PR #27 · Separador de etiqueta

Última revisión: ed625f6 frente a b66551f. NO_FUSIONAR por pérdida clínica. Pasaron 43 pruebas.

- [x] backend/anonymizer/detector.py:428 — Se conserva Hb= 13.2 después del domicilio.
- [x] backend/anonymizer/rules.py:260 — Depto=503 y la comuna ya se ocultan.
- [x] backend/anonymizer/detector.py:428 — Se conserva T°=37,2.
- [x] backend/anonymizer/rules.py:262 — P0 resuelto en el caso con un espacio antes de Interior=403 o CP=7500000.
- [x] backend/anonymizer/detector.py:428 — Se preservan Na+, K+, SpO₂ y Tº en los ejemplos anteriores en Python. Rust también conserva Na+, K+ y SpO₂.
- [x] backend/anonymizer/rules.py:255 — #27 oculta Unidad=905 y Código postal=7500000 tras Los Aromos 1234 en ambos motores.

## PR #28 · Normalización de entrada

Última revisión: a17c8f0. APROBADO_PARA_FUSION en el alcance revisado.

- [x] backend/anonymizer/document.py:1 — Revisada la normalización y la correspondencia de posiciones con el PDF. Pasaron 22 controles Python y dos pruebas Rust de unicode_clean. Sin validación visual de las cajas sobre escaneos reales.

## PR #29 · Medición multiformato

Última revisión: aab39a1. NO_FUSIONAR por ahora. La base es #21 y no hay checks de GitHub registrados.

- [x] scripts/eval_fuzz_exports.py:30 — Coincide con la herramienta de Codex. Tres pruebas pasaron tanto en la rama como al combinarla localmente con dad7329. Además se procesaron 25 casos por formato sobre la combinación. Las cifras de 10.000 documentos publicadas corresponden a una versión anterior de #21.
- [ ] .github/workflows/ci.yml:8 — P1. La base del PR queda fuera del filtro de main. Verificar CI al redirigir a main después de integrar la dependencia o al habilitar comprobaciones sobre la base actual.

## PR #30 · Letras latinas

Última revisión: 0d00c9a. APROBADO_PARA_FUSION en el alcance revisado.

- [x] tests/test_latin_names.py:1 — Pasaron los 33 casos específicos en Python y el conjunto latin_names en Rust con compilación aislada. Los controles de epónimos clínicos pasaron en Python.

## PR #31 · Investigación

Última revisión: 92f4e5d frente a 35725ff. APROBADO_PARA_FUSION para documentación.

- [x] docs/investigacion-open-source.md:192 — El recuento de 21 tipos corresponde a train. El corpus completo tiene 22. No hay cambios ejecutables.

## PR #32 · Vigilancia de procesos

Última revisión: 03aa56a. APROBADO_PARA_FUSION.

- [x] tests/test_parallel.py:265 — El control admite ProcessLookupError cuando el proceso desaparece entre abrir y leer /proc. Mantiene la comprobación de terminación del hijo y solo cambia la prueba. Pasaron las 16 pruebas de paralelismo en Linux, incluida la muerte del proceso principal.

## PR #33 · Caracteres de compatibilidad

Última revisión: 81e4165. NO_FUSIONAR por regresión en la nueva batería.

- [x] backend/anonymizer/detector.py:1 — Valores con Nº y 2ª se ocultan en las comprobaciones de ambos motores. En los 154 controles dirigidos no hubo discrepancias de fragmentos entre Python y Rust. Sin segunda capa en esta rama.

## PR #34 · Diseño

Última revisión: bad4991. APROBADO_PARA_FUSION para documentación. Mantener el verificador independiente y probar los campos clínicos en la transición de F1a a F1b.

## PR #35 · Analizador sin activar

Última revisión: 4a93fe6 frente a 086948c. APROBADO_PARA_FUSION solo como módulo inactivo. Pasaron 26 pruebas.

- [x] backend/anonymizer/structure.py:163 — #35 separa Na+=139 en la primera línea en Python. Cl-=103 todavía queda dentro del domicilio.

## PR #36 · Intervalos clínicos

Última revisión: 20193f5. APROBADO_PARA_FUSION solo como módulo inactivo. 45 pruebas pasaron.

- [ ] backend/anonymizer/clinical.py:115 — P2 en Python. «Diagnóstico: Neumonía Paciente= Jorge Rivera» incluye al paciente en el intervalo protegido. Antes de activar, terminar el diagnóstico en la etiqueta y evitar que la protección clínica autorice datos personales. Riesgo sin entrega demostrada.

## PR #37 · Nombres repetidos

Última revisión: 68fed22 frente a acdf956. NO_FUSIONAR. Pasaron 29 pruebas, el apellido repetido sigue expuesto.

- [x] scripts/synth_corpus.py:209 — En esta rama se reabrieron los PDF reconstruidos por Python para sint-003 y sint-007, todo a 150 ppp. No aparecen las cadenas exactas Pedro Álvarez ni Francisco Silva. Falta la comparación ampliada en combinación con #21.

## PR #38 · Progreso de cola

Última revisión: bc8b14a. NO_FUSIONAR en espera del CI y de verificar latencia.

- [ ] tests/test_parallel.py:168 — P2. Con compilaciones y QA concurrentes, test_cancel_stops_running_documents_midway[1] tardó 16,79 s frente al límite de 8 s. Pasaron 17/18. Al repetir por separado, 2,74 y 2,81 s para 1 y 2 workers. Separar tiempo de arranque y latencia de cancelación. Sin evidencia de que el cambio visual en backend/api.py:477 lo cause.

## PR #39 · Calles y aseguramiento

Última revisión: 947c2b5. NO_FUSIONAR. Pasaron 33 pruebas. Hallazgos de primera capa en Python y Rust, sin guard en la rama.

- [ ] backend/anonymizer/rules.py:320 — P0 también en rust/core/src/rules.rs:336. «Calle Norte 1234, 5 U de insulina» queda «[DIRECCION_1] de insulina». Igual con «2 L de oxígeno». Evitar tratar dosis y unidad como piso y puerta cuando siguen un fármaco o gas. Preservar 5 U sin revelar el domicilio.
- [ ] backend/anonymizer/rules.py:315 — P0. «Calle de 9 de Julio 4532» queda íntegra. Admitir un número en el nombre seguido de mes y número de vivienda sin censurar «paseo de 30 minutos».
