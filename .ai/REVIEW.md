ESTADO: NO_FUSIONAR

# Revisión acumulativa de los PR #20 a #25

Base main 38e8a95 tras la fusión del #25. Los PR #20 y #21 están sin conflictos, con diez checks exitosos y dos compilaciones Windows omitidas por PR. Pruebas sintéticas CL, sin NER ni ediciones. En Python se releyeron TXT, MD, JSON, DOCX y PDF reconstruido. En Rust se comprobaron el texto y el veredicto del núcleo.

- [x] CHANGELOG.md:10 — El #21 incluye 9291a09 del #20.

## Medición de exportaciones y corrección para revisar

- [x] backend/anonymizer/detector.py:502 — fuzz-01234 ya oculta la dirección en los cinco formatos en ambos PR. En Rust la calle y el número también desaparecen del texto.
- [x] scripts/eval_corpus.py:43 — present detecta la dirección partida por el encabezado Markdown de fuzz-01234 en ambos PR.
- [x] scripts/eval_fuzz_exports.py:27 — [Medición y método](https://github.com/ElRonatri/Anonimize-Medical.Info/blob/da6a1a63b329abcaae1bc97dcd5f5413202f90a1/docs/fuzzing-privacidad.md). Por 10.000 intentos de cada formato, se detectaron fugas en 407 TXT, 407 MD, 407 JSON, 383 DOCX y 402 PDF. Se releyó el cuerpo visible. La medición excluye OCR y metadatos.
- [ ] backend/anonymizer/rules.py:299 — Revisar por separado [la regla de móviles chilenos](https://github.com/ElRonatri/Anonimize-Medical.Info/compare/4e0ad8f...c70dc2c) antes de integrarla. Sobre main, la primera capa de Python pasó de 697 a 347 teléfonos visibles sin aumentar los falsos positivos ni el daño clínico medido. Las pruebas específicas pasaron en ambos motores. El cambio no está incluido en las cifras de exportación. Queda pendiente el ruido OCR.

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
- [ ] scripts/synth_corpus.py:209 — A 150 ppp, escenario todo, sint-003 y sint-007 conservan nombre y primer apellido en «Se adjuntan antecedentes…» de la página 2. Comprobar propagación entre páginas frente a errores de OCR en la primera. Añadir regresiones en ambas resoluciones antes de ajustar la configuración.
- [x] scripts/eval_ocr_degraded.py:108 — Se repitieron las siete combinaciones con alerta y se confirmó el texto en los PDF mediante PDFium. Sin cambios de configuración ni código de la aplicación.

**QA pendiente de Codex:** repetir las siete entradas en Windows con los motores Python y Rust y la segunda capa activa. Separar PDF bloqueados, entregados y enviados a revisión. Verificar visualmente la página 2 y el semáforo.

[Método y scripts](experimentos/rapidocr-4e0ad8f/) · [Resumen por escenario](experimentos/rapidocr-4e0ad8f/resumen.csv) · [96 mediciones](experimentos/rapidocr-4e0ad8f/resultados.jsonl) · [Repetición de alertas](experimentos/rapidocr-4e0ad8f/contrastes.txt)

## PR #20 · Segunda capa de privacidad

Última revisión: 9291a09 frente a f4e6f21. NO_FUSIONAR. Los tres casos siguientes afectan también al #21.

- [ ] backend/anonymizer/guard.py:240 — Fuga crítica. Con «DOMICILIO : AV.\n\nBRASIL 1234», la línea vacía impide detectar la continuación y el verificador exige al menos dos palabras aunque haya número. Los cinco archivos contienen BRASIL 1234. Rust devuelve pass (rust/core/src/guard.rs:435).
- [ ] backend/anonymizer/guard.py:213 — Fuga crítica. Con «DOMICILIO : AV. PEDRO\nDE VALDIVIA 2552, BLOCK 1, PUENTE ALTO» solo se oculta la primera parte. Quedan calle, número y comuna en los cinco formatos. Rust también devuelve pass. Revisar continuaciones tras un marcador de dirección.
- [ ] backend/anonymizer/detector.py:502 — Regresión clínica. «DOMICILIO : AV.\nDiagnóstico: Neumonía» reemplaza el diagnóstico entero por [DIRECCION_1] en los cinco formatos. En TXT también desaparecen Glucosa 92 mg/dL, PA 120/80 mmHg o Atorvastatina 20 mg en la noche al sustituir la segunda línea. dddc2d3 conservaba los cuatro. Rust reproduce la pérdida del diagnóstico y la glucosa (rust/core/src/detector.rs:689). Preservar campos clínicos y exigir revisión si la continuación es ambigua.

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

Última revisión: 5353e2e frente a dddc2d3. NO_FUSIONAR por los hallazgos del #20. Pasaron 493 pruebas locales de guard, review, fuzz_metrics y corpus_eval.

- [x] backend/api.py:962 — Repetí el recorrido start_batch → review_documents → export_document con RapidOCR a 200 ppp y un trabajador. Los cinco PDF de sint-001 (limpio, inclinado y bajo contraste) y sint-005 (limpio y bajo contraste) salieron en verde. Al releerlos con PDFium no aparecieron los apellidos «Núñez» ni «Espinoza» que motivaron la revisión.
- [x] backend/api.py:744 — Los 24 órdenes con varios códigos dieron rojo. La prueba de regresión también verifica que se conserven los cuatro códigos clínicos.
- [x] backend/api.py:825 — A 150 ppp, sint-003 y sint-007 con degradación combinada continúan en amarillo. No se escribió ningún PDF sin aceptar las alertas. Sigue pendiente la anonimización antes de la revisión manual.
- [ ] backend/api.py:744 — El semáforo deja en verde ambas fugas nuevas y la pérdida de datos clínicos descritas en #20. Añadir regresiones sobre el resultado y la autorización de entrega.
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
