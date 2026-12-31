# RapidOCR a 200 y 150 ppp

Comparación emparejada de la ruta Python de [eval_ocr_degraded.py](https://github.com/ElRonatri/Anonimize-Medical.Info/blob/4e0ad8f2e7a44ac5475ad03c54a73741172f7b7e/scripts/eval_ocr_degraded.py). La prueba usa la revisión de main indicada, sin la segunda capa de los PR #20 y #21.

## Reproducción

En una copia limpia de 4e0ad8f2e7a44ac5475ad03c54a73741172f7b7e con las dependencias del proyecto, Python 3.12 sobre Linux y DejaVu Sans, copiar los tres scripts de esta carpeta a la raíz de esa copia. Ejecutar en un entorno virtual aislado y sin un archivo resultados.jsonl previo.

```bash
python -m pip install rapidocr==3.10.1 onnxruntime==1.29.0 rapidfuzz==4.0.1 numpy==2.6.0 opencv-python-headless==5.1.0.95 pillow==13.0.0 pdfplumber==0.11.11 pypdfium2==5.16.1
export OPENBLAS_NUM_THREADS=1
python comparar.py
python resumen.py
python contrastar.py
```

## Método y límites

- El evaluador no recibe ppp por CLI. El adaptador temporal pasa la resolución a _ocr_rapid en memoria. Cada par usa los mismos bytes del PDF de entrada. Se mantienen el escaneo sintético de 144 ppp, las seis degradaciones y las semillas 1000 + índice. El cambio afecta al renderizado para leer el PDF. No añade detalle al escaneo original.
- Una pasada de calentamiento por resolución, luego una medición por par, alternando el orden. Dos hilos intraoperación de ONNX Runtime, uno de OpenCV. El tiempo abarca evaluate_case, incluida la captura de texto para las métricas. Excluye generación de las imágenes, calentamiento y cálculo de CER. No se midió RAM.
- OCR: CER = suma de distancias de Levenshtein por página / caracteres de referencia, con minúsculas y espacios normalizados. Incluye errores de orden y puntuación.
- Privacidad: se separan detección intermedia y PDF reconstruido releído por PDFium. Un acierto exacto usa la normalización del proyecto. Las coincidencias aproximadas son palabras de nombres de cinco letras o más a una edición de distancia. No sumar ambas métricas como personas distintas.
- Conservación clínica: presencia normalizada de cada cadena anotada en el texto final con present de eval_corpus. Una ausencia puede deberse a errores de reconocimiento, formato o censura. No mide corrección clínica.
- El corpus repite los mismos ocho documentos sintéticos en cada escenario. El resultado no se extrapola a pacientes reales, Windows, Rust, Tesseract, PDF de apariencia original ni al flujo completo de la interfaz.
