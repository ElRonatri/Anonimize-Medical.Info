# Celulares chilenos sin signo más

Corrección parcial del punto 3 de [fuzzing de privacidad](fuzzing-privacidad.md).
Con Chile activo, Python y Rust reconocen el prefijo 56, el 9 y un bloque de
ocho dígitos separados por espacios o tabulaciones. Por ejemplo, en
«Contactar al 56 9 48142336, PA 120/80» se reemplaza el teléfono completo y
se conserva la presión arterial. Se excluyen saltos de línea, números incrustados
en otros valores y continuaciones decimales. El ruido OCR sigue pendiente.

## Comprobación

Ejecutar `python scripts/eval_fuzz.py -n 10000 --workers 2 --json metricas.json`
sobre main en `4e0ad8f` y sobre esta rama. Semilla 20270101, región CL, motor Python
sin NER. Estas cifras miden la primera capa, antes de exportar.

| Medida | Base | Con la regla |
|---|---:|---:|
| Teléfonos ocultos por completo de 4.000 | 3.235 | 3.585 |
| Teléfonos parcialmente ocultos | 68 | 68 |
| Teléfonos visibles según el evaluador | 697 | 347 |
| Documentos con alguna fuga de 10.000 | 2.881 | 2.606 |
| Falsos positivos | 563 | 563 |
| Datos clínicos conservados de 49.011 | 48.448 | 48.448 |

Se ocultaron 350 teléfonos adicionales. En 275 documentos desapareció la última
fuga detectada. Los conteos clínicos agregados se mantuvieron en este corpus
sintético. No se ha medido el corpus completo en Rust.

Pruebas de los dos motores para la regla y sus límites

- `python -m pytest tests/test_corpus_eval.py -k mobile_cl`
- Desde rust, `cargo test --locked -p anonimizer-core --test context_names`
