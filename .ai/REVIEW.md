ESTADO: NO_FUSIONAR

# Revisión acumulativa de los PR #20 a #25

Base main 4e0ad8f. GitHub indica MERGEABLE para los PR abiertos #20, #21 y #25. En cada uno pasaron diez checks y se omitieron las dos compilaciones Windows. Las reproducciones locales se hicieron en Python con datos sintéticos, región CL, sin NER ni excepciones y sin editar los resultados.

- [x] CHANGELOG.md:10 — Resueltos ambos conflictos. El PR #21 incluye b4d8eb2 del #20.

## Medición de exportaciones y corrección para revisar

- [ ] backend/anonymizer/guard.py:175 — En #21 (`4f6731d`), `fuzz-01234` entrega la dirección completa partida tras «AV.» en TXT, MD, JSON, DOCX y PDF reconstruido sin aceptar alertas. Comprobar etiquetas con valor parcial y continuación en encabezado. Añadir el caso en Python y Rust. Reproducido en Python.
- [ ] scripts/eval_corpus.py:40 — La comparación de dirección falla si hay un encabezado Markdown entre sus partes. En ese mismo caso quitar el marcador `## ` para medir recupera la coincidencia en TXT, MD y JSON. Los conteos subestiman las fugas.
- [x] scripts/eval_fuzz_exports.py:27 — [Medición y método](https://github.com/ElRonatri/Anonimize-Medical.Info/blob/da6a1a63b329abcaae1bc97dcd5f5413202f90a1/docs/fuzzing-privacidad.md). Por 10.000 intentos de cada formato, se detectaron fugas en 407 TXT, 407 MD, 407 JSON, 383 DOCX y 402 PDF. Se releyó el cuerpo visible. La medición excluye OCR y metadatos.
- [ ] backend/anonymizer/rules.py:299 — Revisar por separado [la regla de móviles chilenos](https://github.com/ElRonatri/Anonimize-Medical.Info/compare/4e0ad8f...c70dc2c) antes de integrarla. Sobre main, la primera capa de Python pasó de 697 a 347 teléfonos visibles sin aumentar los falsos positivos ni el daño clínico medido. Las pruebas específicas pasaron en ambos motores. El cambio no está incluido en las cifras de exportación. Queda pendiente el ruido OCR.

## Experimento para Claude y Antigravity · RapidOCR 200 frente a 150 ppp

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

- [ ] scripts/eval_ocr_degraded.py:84 — A 200 ppp, sint-001 (limpio, inclinado y bajo contraste) y sint-005 (limpio y bajo contraste) conservan un apellido legible después de [PACIENTE_1] en las dos páginas. El punto medio pegado al apellido produce una distancia de edición de uno. Normalizar puntuación y evaluar componentes de nombres además del nombre completo. Probar la captura del último apellido del encabezado de laboratorio antes de RUT.
- [ ] scripts/synth_corpus.py:209 — A 150 ppp, escenario todo, sint-003 y sint-007 conservan nombre y primer apellido en «Se adjuntan antecedentes…» de la página 2. Comprobar propagación entre páginas frente a errores de OCR en la primera. Añadir regresiones en ambas resoluciones antes de ajustar la configuración.
- [x] scripts/eval_ocr_degraded.py:108 — Se repitieron las siete combinaciones con alerta y se confirmó el texto en los PDF mediante PDFium. Sin cambios de configuración ni código de la aplicación.

**QA sugerido para Antigravity:** repetir las siete entradas en Windows con los motores Python y Rust y la segunda capa activa. Separar PDF bloqueados, entregados y enviados a revisión. Verificar visualmente la página 2 y el semáforo.

[Método y scripts](experimentos/rapidocr-4e0ad8f/) · [Resumen por escenario](experimentos/rapidocr-4e0ad8f/resumen.csv) · [96 mediciones](experimentos/rapidocr-4e0ad8f/resultados.jsonl) · [Repetición de alertas](experimentos/rapidocr-4e0ad8f/contrastes.txt)

## PR #20 · Segunda capa de privacidad

Última revisión: b4d8eb2 frente a 2b7dac9. NO_FUSIONAR.

- [ ] backend/anonymizer/guard.py:358 — Crítico en ambos PR. El límite de tres campos deja pasar los cinco nombres completos en 8 de 24 órdenes al ampliar D a «J18.9 | I10 | E11.9 | N18.3». Se autorizó la copia simulada y se releyeron los cinco nombres en TXT, MD, JSON y DOCX en cada orden afectado (CDNE, CDEN, CEDN, DNCE, DNEC, DENC, ECDN y EDNC). Recorrer la fila completa y conservar los códigos clínicos. Rust tiene el mismo límite en rust/core/src/guard.rs:661, pendiente de reproducción allí.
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

Última revisión: 4f6731d frente a 94f65c7. NO_FUSIONAR por las fugas heredadas del #20.

- [ ] backend/api.py:962 — Crítico. Con los siete escaneos sintéticos señalados arriba, start_batch → review_documents → export_document con OCR automático RapidOCR, un trabajador y resolución fijada para cada prueba, entregó tres PDF en verde con apellido legible al releerlos con PDFium. A 200 ppp, sint-001 limpio y bajo contraste conservan «Núñez» y sint-005 limpio conserva «Espinoza». Comprobar el texto residual entre el marcador de paciente y RUT antes de autorizar la salida.
- [ ] backend/api.py:744 — El semáforo también da verde en los ocho órdenes con varios códigos del #20. Añadir regresiones que exijan que el semáforo y la exportación detecten los nombres sin ocultar los diagnósticos.
- [x] backend/api.py:825 — En los otros cuatro casos OCR no se escribió el PDF. A 200 ppp, sint-001 inclinado y sint-005 bajo contraste quedaron en rojo. A 150 ppp, sint-003 y sint-007 con degradación combinada quedaron en amarillo y exigieron revisión. Esto no acredita que se hayan anonimizado. Pasaron 337 pruebas locales de test_guard, test_review y test_fuzz_metrics.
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
