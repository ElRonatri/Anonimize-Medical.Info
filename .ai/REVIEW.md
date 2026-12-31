ESTADO: NO_FUSIONAR

# Revisión acumulativa de los PR #20 a #24

Última comprobación sobre main 4e0ad8f tras fusionar #22 y #23. Solo siguen abiertos #20 y #21, sin cambios desde la revisión anterior. Los diez checks activos de cada rama pasaron y se omitieron dos compilaciones Windows. Los checks corresponden a la base anterior.

- [ ] CHANGELOG.md:10 — Ambos PR tienen conflicto en la sección Agregado. Conservar las entradas de las fases integradas y repetir CI tras sincronizar con main.

Probé por separado los árboles de integración local de cada PR con main. Solo hubo conflicto en CHANGELOG.md. En cada rama las 16 combinaciones descritas abajo entregaron cinco nombres sintéticos por archivo. En #21 las cuatro variantes indicaron verde. Pasaron 118 pruebas locales de verificación, semáforo y métricas en el árbol combinado de #21. No se modificaron las ramas de implementación.

## PR #20 · Segunda capa de privacidad

Última revisión: b725596 frente a b4ade02. NO_FUSIONAR.

- [ ] backend/anonymizer/guard.py:237 — Fuga crítica en entregas de turno. Con fuzz_corpus.corpus(54)[53] del #22, probar por separado cuatro cambios en todas las filas: sustituir «, RUT» por « · RUT», usar columnas «| Cama 1 | nombre | RUT …», quitar desde «, RUT» hasta antes de «. Dg:» o sustituir cada espacio tras dos puntos por un salto de línea. Región CL, NER desactivado, sin edición ni excepciones. Api.process_text y Api.export_document entregan los cinco nombres en TXT en ambos PR. En #21 review_documents devuelve verde y al releer TXT, Markdown, JSON y DOCX aparecen los cinco nombres en las 16 combinaciones. La regla depende de un identificador posterior y de la posición de la etiqueta. Detectar el campo de nombre por registro, también sin RUT, delimitando por la cama siguiente o por campos clínicos. Probar filas sin nombre para evitar ocultar diagnósticos. Rust tiene una regla equivalente en rust/core/src/guard.rs:515 por inspección. Reproducción local en Python.
- [x] backend/anonymizer/guard.py:237 — Las viñetas y el salto antes del RUT del informe anterior ya bloquean la exportación. En #21 el semáforo marca rojo. Pasaron 111 pruebas locales de guard y review en #21.
- [x] backend/anonymizer/guard.py:236 — Ambos PR bloquean el TXT con coma, punto y coma, espacio, barra vertical o guion antes de RUT. El #21 marca rojo en los cinco casos. También se verificó el bloqueo con punto y coma en Markdown, JSON y DOCX. Pasaron 87 pruebas locales de guard y review en #21.
- [x] backend/anonymizer/guard.py:379 — REF137755130, 137755130@example.org y 775 ya no autorizan el RUT 13.775.513-0 en TXT ni en la verificación de copia. Pasaron las 68 pruebas locales de guard.

## PR #21 · Semáforo de privacidad

Última revisión: 5e293e7 frente a 9e27908. NO_FUSIONAR por la fuga heredada del #20.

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
