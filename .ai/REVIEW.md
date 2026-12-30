ESTADO: APROBADO_PARA_FUSION

# PR #18 · claude/release-rust

Última revisión: e90cf88. Comparación desde 7cbb05a.

- [x] scripts/publish_release.sh:35 — El script consulta el tag una vez, valida el SHA y aborta ante un 503 o un commit diferente antes de publicar.
- [x] scripts/publish_release.sh:72 — El script bloquea el borrador si hay adjuntos ajenos a la compilación antes de subir archivos o editar el release.

Pasaron 27 pruebas locales y tres simulaciones adicionales con la configuración Rust. Un 503 con y sin borrador y un ZIP antiguo en el borrador interrumpieron la publicación sin escrituras. Sin cambios en OCR, aislamiento ni cancelación.

CI de e90cf88 con 10 checks exitosos. Las dos compilaciones de Windows se omitieron por configuración. No se ejecutó una publicación real.
