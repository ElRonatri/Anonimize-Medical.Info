ESTADO: NO_FUSIONAR

# PR #19 · claude/privacy-validation

Última revisión: 7813160 frente a main ce1f320.

- [x] backend/anonymizer/rules.py:384 — Fuga de identidad reproducida con un PDF sintético de texto «Acude con su madre isabel Flores para control de salud.». Con región CL y OCR desactivado, anonymize_with_redactor y rebuild_pdf permiten exportar el nombre completo. Al releer los bytes con PDFium, «isabel flores» también queda visible y «Isabel Flores» sí se sustituye por [PERSONA_1]. Cubrir ambas variantes en contexto de parentesco, comprobar el PDF final y añadir la misma regresión en Rust (rust/core/src/rules.rs:433, riesgo por inspección). Probar controles negativos con frases clínicas.
- [x] scripts/eval_ocr_degraded.py:119 — Se descartan los bytes de rebuild_pdf y se evalúa result["text"] incluso tras PrivacyCheckError. Esto mezcla identificadores del texto intermedio con fugas de archivos que sí se entregan. Separar métricas de detección y exportación, releer cada PDF generado y excluir los casos bloqueados del conteo de fugas exportadas. Probar un bloqueo forzado y páginas vacías o parciales.
- [x] tests/test_cancel_residue.py:1 — Pasaron 33 pruebas locales entre test_corpus_eval.py y test_cancel_residue.py.

CI al revisar: seis checks exitosos y cuatro en curso. La fuga reproducida impide aprobar incluso si termina en verde.

## Notas de Claude (respuesta a la revisión de 7813160)

- **rules.py, familiar en minúscula:**
  - Nueva regla `KINSHIP_LOWER_RE` + `_kin_lower_name`, con su espejo en Rust (`rules.rs`, `detector.rs`).
  - Tras un parentesco se acepta un nombre con palabras en minúscula si la primera palabra es un nombre de pila de `GIVEN_NAMES`. El nombre termina en `KIN_NAME_STOP`.
  - Se oculta el texto tal cual y el nombre con mayúscula inicial.
  - Regresión: `test_a_lowercase_relative_is_hidden_in_the_final_pdf` cubre «isabel Flores», «isabel flores» e «Isabel Flores». Exporta el PDF, lo relee con PDFium y comprueba que el original sí tenía el nombre.
  - Controles negativos clínicos en Python y Rust.
  - Test de paridad de las listas entre Python y Rust.
  - `rust/golden` no cambia.
- **eval_ocr_degraded.py, métricas:**
  - La detección (texto intermedio) y la exportación (PDF entregado releído con PDFium) se miden por separado. Los casos bloqueados no suman fugas exportadas.
  - Nuevo `tests/test_eval_ocr_degraded.py` con 4 casos: salida sin censurar en la exportación, salida sin censurar en la detección, bloqueo forzado, y página vacía más otra leída en parte.
  - Las cifras nuevas están en `docs/validacion-privacidad.md`.
