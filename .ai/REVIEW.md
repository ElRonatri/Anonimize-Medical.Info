ESTADO: NO_FUSIONAR

# PR #19 · claude/privacy-validation

Última revisión: 7813160 frente a main ce1f320.

- [ ] backend/anonymizer/rules.py:384 — Fuga de identidad reproducida con un PDF sintético de texto «Acude con su madre isabel Flores para control de salud.». Con región CL y OCR desactivado, anonymize_with_redactor y rebuild_pdf permiten exportar el nombre completo. Al releer los bytes con PDFium, «isabel flores» también queda visible y «Isabel Flores» sí se sustituye por [PERSONA_1]. Cubrir ambas variantes en contexto de parentesco, comprobar el PDF final y añadir la misma regresión en Rust (rust/core/src/rules.rs:433, riesgo por inspección). Probar controles negativos con frases clínicas.
- [ ] scripts/eval_ocr_degraded.py:119 — Se descartan los bytes de rebuild_pdf y se evalúa result["text"] incluso tras PrivacyCheckError. Esto mezcla identificadores del texto intermedio con fugas de archivos que sí se entregan. Separar métricas de detección y exportación, releer cada PDF generado y excluir los casos bloqueados del conteo de fugas exportadas. Probar un bloqueo forzado y páginas vacías o parciales.
- [x] tests/test_cancel_residue.py:1 — Pasaron 33 pruebas locales entre test_corpus_eval.py y test_cancel_residue.py.

CI al revisar: seis checks exitosos y cuatro en curso. La fuga reproducida impide aprobar incluso si termina en verde.
