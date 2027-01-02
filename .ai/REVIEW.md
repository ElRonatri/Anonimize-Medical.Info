ESTADO: NO_FUSIONAR

# Revisión acumulativa · sesión 2 de enero de 2027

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

Última revisión: 5463550 frente a d36c9be. NO_FUSIONAR. También afecta a #21. Pasaron 470 pruebas locales del verificador.

- [x] backend/anonymizer/guard.py:243 — Corregida la línea vacía entre AV. y BRASIL 1234. Repetido en ambos motores.
- [x] backend/anonymizer/detector.py:502 — Corregida la dirección partida tras AV. PEDRO en ambos motores.
- [x] backend/anonymizer/detector.py:502 — Los cinco formatos conservan el diagnóstico, la glucosa, la presión y la atorvastatina en Python. En Rust confirmé diagnóstico y glucosa sobre el texto.
- [x] backend/anonymizer/guard.py:262 — Los cinco formatos ya ocultan Brasil 1234/5, Colón 1234-B y 21 de Mayo 987.
- [x] backend/anonymizer/detector.py:513 — Ya se oculta Depto 503, Providencia tras Los Aromos 1234.

[Controles de domicilios](https://github.com/ElRonatri/Anonimize-Medical.Info/blob/3297c65/scripts/qa_domicilios.py). En cada PR pasaron los 55 controles anteriores en Python, incluidos los clínicos. Los casos adicionales siguientes no están en esa batería.

- [x] backend/anonymizer/detector.py:515 — Corregidas «2345, Depto 601, Providencia» y «2345, Providencia» en la tercera línea del domicilio. Verificado en los cinco formatos de Python y en el texto Rust de #21.
- [x] backend/anonymizer/guard.py:253 — P0 resuelto para las variantes sin coma, con N° y con guion después de Los Aromos.
- [ ] backend/anonymizer/rules.py:256 — P0 en #20 y #21. «Domicilio: Los Aromos 2345    Interior=403\nPA 120/80» deja visible Interior=403. Los cuatro espacios detienen el campo. También se reproducen fragmentos de Depto, CP y Piso. TXT, MD, JSON, DOCX y PDF reconstruido de Python entregan el dato. Rust #21 conserva el fragmento y devuelve pass. Examinar el resto de la misma línea tras huecos o tabulaciones y bloquear o enviar a revisión si parece parte de la vivienda. Mantener PA 120/80.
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

Última revisión: 12c68ad frente a 0ddf418. NO_FUSIONAR. Pasaron 497 pruebas locales de guard y review.

- [x] backend/api.py:962 — Repetí el recorrido start_batch → review_documents → export_document con RapidOCR a 200 ppp y un trabajador. Los cinco PDF de sint-001 (limpio, inclinado y bajo contraste) y sint-005 (limpio y bajo contraste) salieron en verde. Al releerlos con PDFium no aparecieron los apellidos «Núñez» ni «Espinoza» que motivaron la revisión.
- [x] backend/api.py:744 — Los 24 órdenes con varios códigos dieron rojo. La prueba de regresión también verifica que se conserven los cuatro códigos clínicos.
- [x] backend/api.py:825 — A 150 ppp, sint-003 y sint-007 con degradación combinada continúan en amarillo. No se escribió ningún PDF sin aceptar las alertas. Sigue pendiente la anonimización antes de la revisión manual.
- [ ] backend/api.py:744 — P1. El semáforo da verde en los 16 casos de separadores con fuga del #20. Impedir la autorización automática si quedan fragmentos de la dirección.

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

Última revisión: b66551f frente a 3421c1b. NO_FUSIONAR. Pasaron 38 pruebas de test_anonymizer.

- [x] backend/anonymizer/detector.py:428 — Se conserva Hb= 13.2 después del domicilio.
- [x] backend/anonymizer/rules.py:260 — Depto=503 y la comuna ya se ocultan.
- [x] backend/anonymizer/detector.py:428 — Se conserva T°=37,2.
- [x] backend/anonymizer/rules.py:262 — P0 resuelto en el caso con un espacio antes de Interior=403 o CP=7500000.
- [x] backend/anonymizer/detector.py:428 — Se preservan Na+, K+, SpO₂ y Tº en los ejemplos anteriores en Python. Rust también conserva Na+, K+ y SpO₂.
- [ ] backend/anonymizer/rules.py:255 — P0. «Domicilio: Los Aromos 1234 Código postal=7500000» deja el código visible en ambos motores. También con «Unidad=905». NEXT_LABEL_RE interrumpe el valor y el segundo campo queda expuesto. Antes de introducir el separador igual, ambos valores se ocultaban. Tratar el segundo campo como parte sensible en este contexto. Verificación sobre texto, sin inferir entrega final.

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

Última revisión: 81e4165. APROBADO_PARA_FUSION para el cambio aislado. Seis pruebas Python exitosas.

- [x] backend/anonymizer/detector.py:1 — Valores con Nº y 2ª se ocultan en las comprobaciones de ambos motores. En los 154 controles dirigidos no hubo discrepancias de fragmentos entre Python y Rust. Sin segunda capa en esta rama.

## PR #34 · Diseño

Última revisión: bad4991. APROBADO_PARA_FUSION para documentación. Mantener el verificador independiente y probar los campos clínicos en la transición de F1a a F1b.

## PR #35 · Analizador sin activar

Última revisión: 086948c. NO_FUSIONAR hasta completar CI. Pasaron 23 pruebas Python y 3 de Rust. La comparación de estructura no encontró diferencias en 2.000 casos.

- [ ] backend/anonymizer/structure.py:163 — P2 antes de activar. analyze en Python considera «Av. Los Aromos 2345 Na+=139» un solo segmento de dirección no ambiguo tras «Domicilio: ». Separar el resultado también en la primera línea y añadir regresión en los dos motores. Riesgo de integración, sin pérdida de exportación atribuible a este PR todavía.
