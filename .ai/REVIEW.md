ESTADO: NO_FUSIONAR

# PR #16 · claude/tauri-rust

Última revisión: c664c84. Comparación desde 853c934.

- [x] backend/anonymizer/extract.py:136 — Fuga crítica reproducida con fallo parcial simulado. En la página 2 de 595×842, imagen de página completa con «Paciente: » más NAME sintético y pie nativo «Pagina 2». Hacer que ocr_page solo devuelva ["Pagina 2"] y que ocr_word_lines conserve solo la línea real del pie (top > 700). Cualquier texto activa ocr=True. El pie valida el mapa aunque la imagen principal queda sin verificar. Sin avisos, pages_hidden=0, page_errors=[] y unlocated=[]. Otro OCR del PDF recuperó el apellido. En un escaneo con texto residual, si OCR solo reproduce el pie nativo, ocultar o bloquear la página. Probar también el reconocimiento parcial en salida agrupada.
- [x] rust/pdf/src/extract.rs:251 — Riesgo equivalente por inspección. Una sola línea en el pie marca la página como reconocida y excluye ocr_failed. Comprobar que haya cobertura de la zona escaneada, no solo coincidencia de texto residual.
- [x] backend/anonymizer/redact_pdf.py:419 — El OCR inicial vacío ya oculta la segunda página tanto con pie nativo como sin él. Verificado al releer ambos PDF sintéticos.
- [x] rust/pdf/src/redact.rs:554 — Se conserva ocr_failed y se usa para ocultar el escaneo con OCR vacío o fallido. Sin cambios de aislamiento o cancelación.
- [x] .github/workflows/ci.yml:1 — Diez controles activos aprobados. Las dos compilaciones Windows se omitieron por configuración.
