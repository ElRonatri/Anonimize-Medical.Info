# Rendimiento de la versión Rust: mediciones

Mediciones reales, con datos inventados. Cada sección indica la máquina en la que se tomó.

## RapidOCR por proceso: resolución vs. hilos

**Cómo se midió.** `scripts/bench_ocr_rust.py` corre `rust/ocr/examples/ocr_memory.rs`:
- una página A4 con texto sintético;
- un proceso por medición, con 3 rondas y el orden de los hilos alternado en cada ronda;
- 3 imágenes por proceso;
- se reporta la mediana;
- la memoria es `VmHWM`/`VmRSS` de Linux, solo del proceso de OCR (sin WebView2).

**Máquina:** contenedor Linux de 4 núcleos, onnxruntime 1.29.0 y los modelos de la variante
`rust-ocr`.

| ppp | Hilos | 1.ª imagen (s) | Siguientes (s) | Pico (MB) | Tras liberar (MB) |
|---|---|---|---|---|---|
| 100 | 1 | 4,53 | 4,58 | 394 | 68 |
| 100 | 4 | 1,70 | 1,56 | 395 | 78 |
| 150 | 1 | 6,85 | 6,12 | 468 | 74 |
| 150 | 4 | 2,38 | 2,08 | 468 | 77 |
| 200 | 1 | 7,44 | 6,67 | 579 | 82 |
| 200 | 2 | 4,09 | 3,77 | 579 | 82 |
| 200 | 4 | 2,60 | 2,33 | 580 | 77 |

La aplicación usa 200 ppp (`RAPID_DPI`, igual que Python). Conclusiones:

- **Resolución:** el pico depende de la resolución de la imagen y no de los hilos. Bajar de 200 a
  150 ppp ahorraría unos 110 MB por proceso de OCR. Pero cambia lo que lee el OCR: rompería la
  equivalencia con Python (`rust/golden/ocr.jsonl`) y habría que medir de nuevo la precisión y las
  fugas con `scripts/eval_ocr_degraded.py`. **No se cambia** sin esa evaluación.
- **Hilos:** dan casi todo el tiempo (×2,9 con 4 hilos) y no agregan memoria.
- **Liberación:** al soltar los modelos el proceso vuelve a ~75–80 MB. La aplicación ya los libera
  cuando no hay lotes pendientes.
- **Carga diferida:** cargar los modelos tarda 0,15 s, así que cargarlos de forma diferida casi no
  cuesta. La aplicación ya los carga al primer uso.

## Cambio 1: sin «memory pattern» de ONNX Runtime

**Qué cambia.** ONNX Runtime, con el memory pattern, planifica y reserva de una vez todos los
tensores intermedios desde la segunda inferencia. Se desactiva con `with_memory_pattern(false)`
en `rust/ocr/src/rapid.rs`. Solo cambia cómo se reserva la memoria; el cálculo es el mismo.

**Medición.** Misma página de 200 ppp y 4 hilos; `peak_mb` y `rss_after_runs_mb` de
`ocr_memory`.

| Páginas en el proceso | Pico antes | Pico después | Retenido antes | Retenido después |
|---|---|---|---|---|
| 1 | 505 MB | 505 MB | 117 MB | 117 MB |
| 2 | 569 MB | 509 MB | 152 MB | 118 MB |
| 3 | 580 MB | 505 MB | 152 MB | 119 MB |
| 6 | 580 MB | 509 MB | 152 MB | 118 MB |

**Resultado.** En un lote de más de una página, el pico baja unos 70 MB (−12 %) y lo retenido
entre páginas, unos 34 MB.

**Tiempo.** No se ve una diferencia mayor que el ruido del contenedor: mediana de 2,8 s contra
2,9 s por página.

**Equivalencia.** Se comparó un hash FNV de todas las detecciones (texto y coordenadas exactas en
`f64`) en 50 corridas: la página de 200 ppp más 4 casos del corpus con las 6 degradaciones, con 1
y 4 hilos. Las 50 son idénticas. `rust/ocr/tests/golden_ocr.rs` también pasa. No cambia lo que se
lee ni lo que se oculta.

## ¿Por qué «Ahorro de recursos» fue más rápido en el ensayo?

En el CI de Windows, la sonda de memoria corre primero en modo normal y después en ahorro, con 4
escaneos de una página cada uno.

| Ejecución | Normal | Ahorro |
|---|---|---|
| Ensayo (run 52881424464) | 9,7 s | 8,2 s |
| Publicación (run 52888247251) | 4,4 s | 4,4 s |

Mismo código y distintos runners: la diferencia del ensayo no se repitió. Además, el modo normal
siempre corre primero: carga los modelos y la DLL desde un disco frío y arranca varios procesos de
extracción para documentos muy pequeños. En este contenedor, con la misma imagen, 1 hilo nunca fue
más rápido que 4.

**Conclusión provisional:** fue ruido del runner y del orden de las pruebas, no una ventaja del modo
ahorro. Para confirmarlo en Windows haría falta repetir la sonda alternando el orden, lo que
requiere más ejecuciones del CI de Windows.
