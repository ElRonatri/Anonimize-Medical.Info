ESTADO: NO_FUSIONAR

# Revisión acumulativa de los PR #20 a #24

Base main 4e0ad8f. GitHub indica MERGEABLE para ambos PR. En cada uno pasaron diez checks y se omitieron las dos compilaciones Windows. Las reproducciones locales se hicieron en Python con datos sintéticos, región CL, sin NER ni excepciones y sin editar los resultados.

- [x] CHANGELOG.md:10 — Resueltos ambos conflictos. El PR #21 incluye 4b70ee3 del #20.

## PR #20 · Segunda capa de privacidad

Última revisión: 4b70ee3 frente a 94eaf79. NO_FUSIONAR.

- [ ] backend/anonymizer/guard.py:343 — Fuga crítica cuando el diagnóstico precede al nombre dentro del segmento analizado. Reproducir con encabezado «Entrega de turno», cinco filas de REC_NAMES y REC_DX de tests/test_guard.py y las 24 permutaciones de C («Cama {i}»), N (nombre), D (diagnóstico) y E («54 años»), separadas por « | ». Fallan CDEN, CDNE, CEDN, DENC, DNCE, DNEC, ECDN y EDNC. En ambos PR se autorizó la copia con el documento original y se releyeron los cinco nombres en cada uno de los 32 archivos afectados por rama (TXT, Markdown, JSON y DOCX). En #21 las ocho variantes mostraron verde. _rec_candidate termina al rechazar un campo clínico antes de examinar los siguientes. Evaluar los campos restantes dentro del mismo registro, sin mezclar camas. Añadir las 24 permutaciones y controles sin nombres a Python y Rust (rust/core/src/guard.rs:611). No se usó el portapapeles real.
- [x] backend/anonymizer/guard.py:340 — Las dos variantes anteriores con edad y nombre sin puntuación ya se detienen en ambos PR, incluida la autorización de copia.
- [x] backend/anonymizer/guard.py:378 — «{nombre} | Cama {i} | {diagnóstico}» ya bloquea TXT y el semáforo marca rojo. Pasaron 158 pruebas locales de guard y review en #21.
- [x] backend/anonymizer/guard.py:326 — Las variantes anteriores «54 años, {nombre}» y «F 54 años | {nombre}» se detienen en ambos PR.
- [x] backend/anonymizer/guard.py:537 — La lista corta de dos filas «{nombre} — {diagnóstico}» ya se detiene en los cuatro formatos y al copiar con el documento original. Pasaron 155 pruebas locales de guard y review en #21. Se simuló la copia sin escribir en el portapapeles del sistema.
- [x] backend/anonymizer/guard.py:240 — Las 16 combinaciones anteriores de fuzz-00053 quedan bloqueadas en cada PR. El #21 marca rojo para las cuatro variantes. Pasaron 152 pruebas locales de guard y review en #21. Se verificó la autorización de copia sin escribir en el portapapeles del sistema.
- [x] backend/anonymizer/guard.py:236 — Ambos PR bloquean el TXT con coma, punto y coma, espacio, barra vertical o guion antes de RUT. El #21 marca rojo en los cinco casos. También se verificó el bloqueo con punto y coma en Markdown, JSON y DOCX. Pasaron 87 pruebas locales de guard y review en #21.
- [x] backend/anonymizer/guard.py:379 — REF137755130, 137755130@example.org y 775 ya no autorizan el RUT 13.775.513-0 en TXT ni en la verificación de copia. Pasaron las 68 pruebas locales de guard.

## PR #21 · Semáforo de privacidad

Última revisión: 54d5981 frente a 425ac8d. NO_FUSIONAR por las fugas heredadas del #20.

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
