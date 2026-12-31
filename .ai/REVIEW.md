ESTADO: NO_FUSIONAR

# PR #20 · Segunda capa de privacidad

Última revisión: f627fa0 frente a 9d94502.

- [x] backend/anonymizer/guard.py:363 — Las excepciones parciales 775, org y 1377551300 ya no autorizan los identificadores del informe anterior. El TXT previo quedó intacto y se denegó la copia.
- [ ] backend/anonymizer/guard.py:374 — Cualquier excepción con dígitos se reduce a números y K. Con whitelist=["REF137755130"] o ["137755130@example.org"], Api._write sobre TXT y copy_to_clipboard sin portapapeles nativo autorizan «RUT: 13.775.513-0». El TXT anterior se sobrescribe. Sin la excepción el control bloquea ese RUT. Normalizar separadores solo para excepciones íntegramente numéricas o con formato de identificador válido. Comparar referencias y correos completos sin descartar letras. Añadir controles cruzados por categoría.
- [ ] rust/core/src/guard.rs:660 — Por inspección, Rust aplica la misma reducción de valores alfanuméricos. Cubrir los mismos casos en copia y exportación.

64 pruebas locales de guard superadas.

# PR #21 · Semáforo de privacidad

Última revisión: 33f557c frente a f627fa0. Incluye el problema de excepciones del PR #20.

- [ ] frontend/src/App.jsx:398 — La aceptación de páginas incompletas se guarda en acceptedPages.combined por posición. Al retirar B, la línea 323 elimina solo su clave individual. La línea 405 tampoco incluye los IDs en el token. En «todo junto», aceptar 2:2 de A+B, retirar B y añadir C con otra página 2 ilegible transfiere la aceptación a C. Reproducción en la API Python con A de texto y B y C creados con _pdf_with_blank_page de test_review.py, OCR desactivado. A+C sin aceptación queda gris y bloquea TXT. Reutilizando ["2:2"] queda verde y permite exportar. Flujo de interfaz comprobado por inspección. Vincular la aceptación al documento, versión y página, invalidarla al cambiar el conjunto y probar sustitución y reordenamiento en E2E.

74 pruebas locales de revisión y guard superadas. En ambos PR pasaron 10 checks de CI y se omitieron las dos compilaciones Windows.

## Seguimiento de #20 y #21 con el corpus de #22

Sin cambios en f627fa0 ni 33f557c. Siguen abiertos los pendientes anteriores.

- [ ] backend/anonymizer/guard.py:212 — Fuga crítica reproducida en ambos PR. Generar fuzz_corpus.corpus(200)[53] del PR #22 (fuzz-00053), pasar pages[0] a Api.process_text con región CL y exportar mediante Api.export_document a TXT sin editar ni autorizar excepciones. Al releer el archivo aparecen cinco nombres completos en minúsculas junto a sus diagnósticos, aunque los RUT se ocultaron. En #21 review_documents devuelve green. Detectar la estructura «Cama N: nombre, RUT [RUN_CL_N]» y añadir una regresión en ambos motores que compruebe las cinco identidades y la conservación de los diagnósticos. Verificado localmente en Python.

# PR #22 · Corpus sintético y métricas

Última revisión: 4ee02d7. El PR parte de una base sin la segunda capa. El fallo de anonimización anterior corresponde a los motores evaluados.

- [ ] scripts/eval_fuzz.py:250 — delivered_with_leak cuenta como entregas los resultados de texto con fuga que pasan guard.scan en la línea 171. El evaluador no llama a la exportación ni relee archivos. Etiquetar los 972 casos de docs/fuzzing-privacidad.md como estimación sobre texto y reservar la cifra de entregas verificadas para archivos efectivamente escritos y releídos por formato. Separar errores, bloqueos y alertas pendientes.
- [x] tests/test_fuzz_metrics.py:1 — Pasaron las seis pruebas locales. Se usó una muestra del corpus para verificar la salida TXT de #20 y #21. No se repitió la campaña completa de 10 000 casos.

CI de #20, #21 y #22: diez checks exitosos y dos compilaciones Windows omitidas por PR. Los pendientes se conservan para la revisión final.

# Revisión acumulativa de los PR #20 a #24

ESTADO: NO_FUSIONAR para el conjunto. El PR #24 se evaluó por separado.

Los PR #20 (f627fa0), #21 (33f557c) y #22 (4ee02d7) siguen en los commits anteriores. Continúan abiertos los puntos de excepciones alfanuméricas, transferencia de aceptación de páginas, nombres de la entrega de turno y distinción entre estimaciones y archivos entregados. El #21 incluye el #20 y el #23 incluye el #22.

## PR #23 · NER local

Última revisión: 0a8f9e7 frente a 4ee02d7. NO_FUSIONAR.

- [ ] backend/anonymizer/data/clinical_terms.txt:36 — Regresión confirmada sin NER. La línea «bloqueo rama» agrega dos palabras independientes a _context_rejects (backend/anonymizer/detector.py:616). Con región CL, ner=False y «Acude con su madre renata rama para control.», Api.process_text y export_document sin editar producen un TXT con [PERSONA_1] en 4ee02d7 y con el nombre completo en 0a8f9e7. También queda visible «rama flores». Limitar la exclusión al contexto clínico «bloqueo de rama» y probar ambos nombres y el diagnóstico en Python y Rust. Rust lee el mismo archivo en rust/core/src/detector.rs:425, pendiente de reproducción allí.

Pasaron 30 pruebas locales de NER y métricas. Nueve se omitieron por falta del modelo opcional. El job NER de CI pasó. La regresión se reprodujo con la configuración sin modelo.

## PR #24 · Rendimiento de RapidOCR

ESTADO: APROBADO_PARA_FUSION

Última revisión: bf294e3 frente a main f097870. Aprobación exclusiva de este cambio independiente.

- [x] rust/ocr/src/rapid.rs:127 — Desactiva memory pattern al crear sesiones sin cambiar el motor, el aislamiento ni la cancelación. Pasó el CI con OCR requerido y pruebas doradas. No se repitió localmente la medición de RAM ni se validó el ahorro en Windows.

Los cinco PR tienen diez checks exitosos y dos compilaciones de Windows omitidas por configuración en cada uno.
