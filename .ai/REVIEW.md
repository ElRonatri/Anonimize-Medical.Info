ESTADO: NO_FUSIONAR

# PR #18 · claude/release-rust

Última revisión: 7cbb05a frente a main (18f108b).

- [ ] scripts/publish_release.sh:64 — Integridad de la publicación. El nuevo workflow Rust reutiliza un fallo preexistente del script compartido. Reproducción local con gh simulado desde main, sin release y con GITHUB_SHA=A. La primera consulta del tag devuelve HTTP 503 y tag_commit lo interpreta como ausencia. La segunda devuelve B, distinto de A. El script ejecuta release create --verify-tag sin comparar B con A. Esa opción solo comprueba existencia. Los ZIP de A podrían quedar asociados a B. Distinguir un 404 confirmado de errores de consulta, abortar ante errores y usar un único resultado validado para decidir la publicación. Añadir una regresión que exija salida fallida sin create, upload ni edit.
- [ ] scripts/publish_release.sh:58 — Al completar un borrador, --clobber reemplaza archivos homónimos pero conserva adjuntos adicionales. Un ZIP anterior con otro nombre quedaría publicado fuera de SHA256SUMS.txt. Comprobar la lista de adjuntos antes de publicar y bloquear el borrador si contiene archivos inesperados. Probar con un ZIP sobrante.
- [x] .github/workflows/release-rust.yml:107 — La publicación manual está desactivada por defecto. Sin cambios en el procesamiento clínico, OCR, aislamiento ni cancelación.

Pasaron 20 pruebas locales de publicación y los 10 checks activos del PR. Se omitieron ambas builds de Windows. La reproducción usó un doble local de gh sin publicar artefactos. El caso del borrador se identificó por inspección.
