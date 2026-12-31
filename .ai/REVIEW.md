ESTADO: NO_FUSIONAR

# Revisión acumulativa de los PR #20 a #24

El estado global corresponde a las ramas que incluyen el bloqueo pendiente. Los cuatro PR abiertos tienen diez checks exitosos y dos compilaciones de Windows omitidas por PR.

## PR #20 · Segunda capa de privacidad

Última revisión: b4ade02 frente a 99c072f. NO_FUSIONAR.

- [ ] backend/anonymizer/guard.py:233 — Fuga crítica en entregas de turno con salto de línea o viñetas. En fuzz_corpus.corpus(54)[53] del #22 cambiar «, RUT» por coma y salto de línea antes de RUT en las cinco filas. Con Api.process_text, región CL, NER desactivado y sin editar, Api.export_document permite TXT en ambos PR. En #21 review_documents marca verde y al releer TXT, Markdown, JSON y DOCX aparecen los cinco nombres completos con sus diagnósticos. Anteponer «- » a cada «Cama» también permite TXT, Markdown y JSON, aunque DOCX se bloquea. Normalizar prefijos de lista y continuaciones dentro de cada registro, evitando unir camas diferentes. Verificar cada salida y el semáforo. Rust usa el mismo patrón en rust/core/src/guard.rs:515 por inspección.
- [x] backend/anonymizer/guard.py:236 — Ambos PR bloquean el TXT con coma, punto y coma, espacio, barra vertical o guion antes de RUT. El #21 marca rojo en los cinco casos. También se verificó el bloqueo con punto y coma en Markdown, JSON y DOCX. Pasaron 87 pruebas locales de guard y review en #21.
- [x] backend/anonymizer/guard.py:379 — REF137755130, 137755130@example.org y 775 ya no autorizan el RUT 13.775.513-0 en TXT ni en la verificación de copia. Pasaron las 68 pruebas locales de guard.

## PR #21 · Semáforo de privacidad

Última revisión: 9e27908 frente a 0e05b7c. NO_FUSIONAR por la fuga heredada del #20.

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
