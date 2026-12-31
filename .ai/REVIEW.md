ESTADO: NO_FUSIONAR

# Revisión acumulativa de los PR #20 a #24

Base main 4e0ad8f. GitHub indica MERGEABLE para ambos PR. En cada uno pasaron diez checks y se omitieron las dos compilaciones Windows. Las reproducciones locales se hicieron en Python con datos sintéticos, región CL, sin NER ni excepciones y sin editar los resultados.

- [x] CHANGELOG.md:10 — Resueltos ambos conflictos. El PR #21 incluye el commit revisado del #20.

## PR #20 · Segunda capa de privacidad

Última revisión: 22b61a4 frente a b725596. NO_FUSIONAR.

- [ ] backend/anonymizer/guard.py:307 — Fuga crítica en registros con edad antes del nombre. Usar REC_NAMES y REC_DX de tests/test_guard.py y encabezado «Entrega de turno». Generar cinco líneas «Cama {i}: 54 años, {nombre}. Dg: {diagnóstico}» o «Cama {i}: F 54 años | {nombre} | {diagnóstico}». En ambos PR, Api.process_text y export_document permiten TXT, Markdown, JSON y DOCX. Al releer cada archivo aparecen los cinco nombres. El backend también autoriza la copia y #21 indica verde. Revisar los campos posteriores a edad y sexo en lugar de detener la búsqueda en el primer campo alfabético. Cubrir también Rust en rust/core/src/guard.rs:600.
- [ ] backend/anonymizer/guard.py:384 — Con el mismo encabezado y las dos primeras filas «{nombre} — {diagnóstico}», sin cama ni RUT, TXT exige revisión pero Markdown, JSON y DOCX conservan ambos nombres. La copia se autoriza y #21 marca verde. Verificar las filas originales además del texto reformateado, que puede perder la separación entre registros. Añadir controles para listas cortas en los dos motores y todas las salidas.
- [x] backend/anonymizer/guard.py:240 — Las 16 combinaciones anteriores de fuzz-00053 quedan bloqueadas en cada PR. El #21 marca rojo para las cuatro variantes. Pasaron 152 pruebas locales de guard y review en #21. Se verificó la autorización de copia sin escribir en el portapapeles del sistema.
- [x] backend/anonymizer/guard.py:236 — Ambos PR bloquean el TXT con coma, punto y coma, espacio, barra vertical o guion antes de RUT. El #21 marca rojo en los cinco casos. También se verificó el bloqueo con punto y coma en Markdown, JSON y DOCX. Pasaron 87 pruebas locales de guard y review en #21.
- [x] backend/anonymizer/guard.py:379 — REF137755130, 137755130@example.org y 775 ya no autorizan el RUT 13.775.513-0 en TXT ni en la verificación de copia. Pasaron las 68 pruebas locales de guard.

## PR #21 · Semáforo de privacidad

Última revisión: 8142fca frente a 5e293e7. NO_FUSIONAR por las fugas heredadas del #20.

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
