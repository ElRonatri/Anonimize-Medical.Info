ESTADO: APROBADO_PARA_FUSION

# PR #16 · claude/tauri-rust

Última revisión: 3a75676. Comparación desde b78014d.

- [x] backend/api.py:746 — La exportación por carpeta genera nombres numerados incluso con generic_names=False. Verificados el RUT sin dígito verificador y el RUT presente solo en el nombre.
- [x] backend/api.py:692 — El diálogo individual propone un nombre genérico. La línea 714 sustituye el origen antes de escribir el JSON. Ninguno de los dos identificadores pasó a source_file.
- [x] rust/api/src/api.rs:1006 — El diálogo, los metadatos individuales (1031) y la carpeta (1059) usan nombres genéricos. Regresiones de rust/api/tests/api.rs:552 cubiertas por el CI de Rust.
- [x] tests/test_privacy_battery.py:339 — Pasaron localmente los 30 casos con seis nombres sintéticos y cinco formatos. Se comprobaron el diálogo, los nombres de salida y el contenido final.

Sin cambios en OCR, aislamiento de procesos ni cancelación en este intervalo. Diez checks exitosos y dos builds de Windows omitidas por configuración. Aprobación limitada al commit revisado.
