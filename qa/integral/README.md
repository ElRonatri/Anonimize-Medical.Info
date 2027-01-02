# Controles independientes de privacidad y conservación clínica

Trabajar con un checkout limpio del SHA evaluado, separado de esta rama de QA.
La sonda de Rust compila desde un archivo Git local en un directorio nuevo.
Requiere Cargo con dependencias en caché y el entorno Python de desarrollo
con PDFium y DOCX. El conjunto de entradas es exclusivamente sintético.

```bash
bash qa/integral/build.sh /ruta/al/checkout /tmp/sonda
python qa/integral/familias.py /ruta/al/checkout /tmp/resultados.json --rust /tmp/sonda --formats txt md json docx pdf
python -m pytest -q qa/integral/test_familias.py
```

Para ramas sin verificador se puede omitir --formats (solo TXT).
La columna pre mide la salida del detector. La comparación Rust usa el
texto y, si existe, el veredicto del núcleo. diff_checks cuenta diferencias
en los fragmentos y controles clínicos, sin exigir idéntico formato de salida.
Python usa Api.process_text, review_documents si existe, y export_document
para texto, JSON y Word. El PDF reconstruido se genera mediante _rebuilt,
_guard_pdf y _commit. Solo se cuentan como entregas los archivos releídos.
Un archivo tras bloqueo, o la falta del archivo tras éxito, abortan la prueba.

Se busca cada fragmento señalado por caso con NFKC, sin distinción de
mayúsculas, espacios, asteriscos ni dos invisibles. Se cuenta una vez por
archivo aunque coincidan varios. La pérdida clínica exige que falte la
cadena de control según esa misma normalización. Una coincidencia requiere
revisión contextual. El indicador no detecta toda fuga posible ni examina
los metadatos. No sumar formatos como documentos independientes.

## Inicio · #21 0ddf418 y #20 d36c9be

154 casos por PR, cinco formatos, motor Python CL sin NER. Los totales de
ambos PR coinciden. 204 bloqueos, 250 revisiones requeridas, 316 entregas.
En #21 todas las coincidencias entregadas tenían semáforo verde.

| Familia | Casos | Archivos escritos | Con fragmento |
|---|---:|---:|---:|
| Una línea | 18 | 40 | 0 |
| Dos líneas | 18 | 40 | 0 |
| Tres líneas | 18 | 20 | 0 |
| Cuatro líneas | 18 | 30 | 10 |
| Cinco líneas | 18 | 0 | 0 |
| Interior | 12 | 28 | 18 |
| Departamento | 12 | 43 | 18 |
| Código postal | 12 | 28 | 18 |
| Piso | 12 | 43 | 18 |
| Ruido sintético | 16 | 44 | 40 |

La familia de cinco líneas no entregó ningún archivo. No demuestra que se
ocultaran los datos. El ruido representa texto ya extraído, sin ejecutar OCR.
Todo resultado corresponde a una batería dirigida y no mide prevalencia.
