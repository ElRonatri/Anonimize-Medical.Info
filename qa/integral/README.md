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

## Controles clínicos

Añadir `--clinical` al comando anterior. Se generan 41 controles en seis
contextos, incluidos el control aislado, la calle seguida de un dato, el
domicilio en varias líneas, el campo incompleto, el paciente y la tabla.
Los controles distinguen signos relevantes (+ y -), toleran Markdown y
espacios, y comparan compatibilidad Unicode (también ₂ y 2). No garantizan
equivalencia semántica. Se conserva el texto sintético en el JSON de salida
local para la inspección de cada caso.

| Motor Python CL | Controles ausentes del texto / 246 | Fragmentos personales visibles / 246 |
|---|---:|---:|
| main 38e8a95 | 41 | 92 |
| #27 3421c1b | 30 | 92 |
| #27 b66551f | 27 | 85 |
| #33 81e4165 | 51 | 82 |
| #21 12c68ad | 68 | 54 |

El conjunto no está equilibrado y cada rama tiene funciones diferentes.
Sobre #21 los 41 casos sin información personal conservaron los controles en
el texto inicial. En el PDF reconstruido nueve de estos 41 perdieron caracteres
que WinAnsi sustituye por signos de interrogación. Se confirmó con PDFium.
No sumar todos los formatos como fallas de pacientes distintos.

| #21 en Python | Entregados | Control ausente | Fragmento personal visible |
|---|---:|---:|---:|
| TXT | 167 | 66 | 0 |
| MD | 167 | 66 | 0 |
| JSON | 167 | 66 | 0 |
| DOCX | 168 | 67 | 0 |
| PDF reconstruido | 167 | 87 | 0 |

Sobre #21 se observaron dos discrepancias del control de texto con Rust al
seguir a la numeración domiciliaria los controles HCO₃⁻ y Ca²⁺. Sobre #27
y #33 no hubo discrepancias en estos controles. La evaluación en Rust
corresponde al texto y su veredicto, sin exportar archivos.
