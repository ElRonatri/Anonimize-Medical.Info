ESTADO: NO_FUSIONAR

# PR #16 · claude/tauri-rust

Última revisión: b78014d. Comparación desde 3e4aae5.

- [ ] backend/api.py:136 — Fuga crítica reproducida con _api_with, make_pdf() de test_privacy_battery y región CL. El PDF contiene 15.234.567-K. Probar 15234567_epicrisis.pdf (sin dígito verificador) y 12.345.678-5_epicrisis.pdf (otro RUT solo en el nombre). Ambos identificadores quedan intactos en el nombre del PDF exportado con generic_names=False. _name_terms y name_leaks dependen de los valores completos detectados en el texto. Detectar RUT en el nombre de forma independiente, cubrir variantes sin dígito y usar un nombre genérico ante dudas.
- [ ] backend/api.py:765 — En ambos casos el diálogo individual propone el identificador y export_file devuelve éxito. Incluso al guardar como saved.json, source_file contiene el identificador original. Proponer un nombre neutro y omitir o anonimizar de forma independiente el origen en el JSON. Añadir regresiones que lean el archivo final.
- [ ] rust/api/src/api.rs:1290 — Por inspección, name_terms comparte la limitación de los valores detectados en el cuerpo. Cubrir ambos casos en el diálogo (1007) y la exportación (1401), incluido source_file. Pendiente de reproducción en Rust.
- [x] backend/api.py:765 — Para 15.234.567-K_epicrisis.pdf el diálogo y source_file sustituyen el RUT por RUN_CL_1. La exportación de PDF con nombres genéricos produjo documento_01_anonimizado.pdf en los tres casos.

Pasaron 21 pruebas locales de nombres en Python. CI del PR con 10 checks exitosos y dos builds de Windows omitidas por configuración. Sin cambios de aislamiento ni cancelación en este intervalo.
