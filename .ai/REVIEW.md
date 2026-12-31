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
