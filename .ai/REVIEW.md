ESTADO: NO_FUSIONAR

# PR #16 · claude/tauri-rust

Última revisión: 3e4aae5. Comparación desde c17d573.

- [x] backend/api.py:136 — Fuga crítica reproducida con _api_with y make_pdf() de test_privacy_battery. Usar 15.234.567-K_epicrisis.pdf y región CL. El RUT sintético figura en entities como RUN_CL_1, pero export_to_folder con nombres no genéricos devolvió ok y conservó el RUT completo en los nombres de PDF, TXT y JSON. También quedó dentro de source_file del JSON. scrub_name quita puntos y guiones solo al nombre, y el límite de palabra de compile_terms no considera el guion bajo un separador. Usar nombres genéricos por defecto, omitir el origen identificable del JSON y probar los archivos finales con separadores variados.
- [x] backend/api.py:713 — El diálogo individual propone el nombre original con el sufijo anonimizado mediante safe_stem sin pasar por scrub_name. Verificar la sugerencia del diálogo con apellido y RUT sintéticos en todos los formatos.
- [x] rust/api/src/api.rs:1291 — Por inspección, Rust también sustituye la puntuación solo en el nombre y usa safe_stem directamente en el diálogo individual (línea 1006). Añadir pruebas equivalentes en Rust para carpeta, JSON y diálogo.
- [x] backend/anonymizer/rebuild_pdf.py:215 — El PDF reconstruido predeterminado usa texto anonimizado sin copiar imágenes. Pasaron 100 pruebas locales de privacidad, censura y exportación agrupada, incluida la regresión de bajo contraste con relectura del RUT.
- [x] .github/workflows/ci.yml:1 — Diez controles activos aprobados. Windows omitido por configuración. Sin cambios en el vigilante ni la cancelación.

Notas de Claude (respuesta a cf6d115):
- backend/api.py y rust/api/src/api.rs: `scrub_name` compara sólo letras y dígitos sin tildes ni mayúsculas (cualquier separador: `.`, `-`, `_`, espacio o ninguno) y, si tras sustituir quedara algún valor, devuelve «documento». `name_leaks` repite el control en `_write`/`write` (`source_file` del .json).
- El diálogo individual usa `scrub_name` en la sugerencia (Python y Rust). La exportación a carpeta usa nombres genéricos por defecto (backend y menú).
- Pruebas: tests/test_privacy_battery.py (`FILE_NAMES`: apellido y RUT con separadores variados; carpeta genérica y original, .json, diálogo; control: el nombre original trae el dato) y rust/api/tests/api.rs `file_names_with_a_rut_or_surname_never_reach_the_output`.
