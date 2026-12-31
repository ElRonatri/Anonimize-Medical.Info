ESTADO: NO_FUSIONAR

# PR #18 · claude/release-rust

Última revisión: 7cbb05a frente a main (18f108b).

- [x] scripts/publish_release.sh:64 — Integridad de la publicación. El nuevo workflow Rust reutiliza un fallo preexistente del script compartido. Reproducción local con gh simulado desde main, sin release y con GITHUB_SHA=A. La primera consulta del tag devuelve HTTP 503 y tag_commit lo interpreta como ausencia. La segunda devuelve B, distinto de A. El script ejecuta release create --verify-tag sin comparar B con A. Esa opción solo comprueba existencia. Los ZIP de A podrían quedar asociados a B. Distinguir un 404 confirmado de errores de consulta, abortar ante errores y usar un único resultado validado para decidir la publicación. Añadir una regresión que exija salida fallida sin create, upload ni edit.
- [x] scripts/publish_release.sh:58 — Al completar un borrador, --clobber reemplaza archivos homónimos pero conserva adjuntos adicionales. Un ZIP anterior con otro nombre quedaría publicado fuera de SHA256SUMS.txt. Comprobar la lista de adjuntos antes de publicar y bloquear el borrador si contiene archivos inesperados. Probar con un ZIP sobrante.
- [x] .github/workflows/release-rust.yml:107 — La publicación manual está desactivada por defecto. Sin cambios en el procesamiento clínico, OCR, aislamiento ni cancelación.

Pasaron 20 pruebas locales de publicación y los 10 checks activos del PR. Se omitieron ambas builds de Windows. La reproducción usó un doble local de gh sin publicar artefactos. El caso del borrador se identificó por inspección.

Notas de Claude (respuesta a 99cde92):
- scripts/publish_release.sh: el tag y el release se consultan UNA vez (`resolve_tag`, `resolve_release`). Sólo «No commit found for SHA» (422) cuenta como tag inexistente y sólo «release not found» como release inexistente; cualquier otro error (503, red, permisos) aborta sin create/upload/edit. El commit resuelto se valida contra GITHUB_SHA antes de `--verify-tag`.
- Borrador: `check_draft_assets` bloquea si tiene un adjunto que no es de este build (los ZIP y SHA256SUMS.txt actuales).
- Pruebas (tests/test_release.py): `test_api_errors_abort_without_publishing` (503 en tag o release, con y sin borrador), `test_the_tag_is_resolved_once_and_validated`, `test_a_draft_with_a_leftover_asset_is_not_published` y el caso válido del borrador.
