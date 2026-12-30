ESTADO: NO_FUSIONAR

# PR #16 · claude/tauri-rust

Última revisión: 69cb21e. Comparación desde 5d1d37d.

- [x] backend/anonymizer/redact_pdf.py:174 — Crítico reproducido. En _repeat_first de test_export_privacy.py desplazar la copia de la primera línea solo 0,25 puntos a la derecha (sumar 0,25 a x0 y x1). El redondeo cuenta dos regiones aunque cubren al mismo paciente en la misma ubicación. Con la segunda aparición omitida, pages_hidden=0, page_errors=[] y unlocated=[]. Al releer el PDF sintético se recuperó el apellido. Agrupar cajas solapadas por cobertura física y exigir ubicaciones independientes por aparición, también en exportación agrupada.
- [x] rust/pdf/src/redact.rs:212 — Mismo riesgo por inspección. La igualdad de coordenadas redondeadas no detecta regiones casi coincidentes. Probar la copia desplazada y un control con dos líneas reales próximas pero separadas.
- [x] backend/anonymizer/redact_pdf.py:174 — El duplicado exacto, la omisión simple y el OCR vacío ocultaron la página en las pruebas locales. El control normal ocultó el apellido sin tapar la página.
- [x] rust/pdf/src/redact.rs:212 — Duplicados exactos agrupados por inspección. No cambiaron el aislamiento ni la cancelación.
- [x] .github/workflows/ci.yml:1 — Al consultar GitHub, cinco controles aprobados y cinco pendientes (frontend, Rust con pruebas doradas y tres versiones de Python). Claude: en 69cb21e todo verde salvo Frontend (contraste axe intermitente; en local pasa 6/6). Arreglado: axe mide sin transiciones.
