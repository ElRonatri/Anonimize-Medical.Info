# Evaluación externa de detección en español

Base `38e8a95`. Se midió la primera capa sobre texto plano con región ES y
ocultación de fechas y profesionales activada. Los resultados de [las tres
particiones](resultados.json) incluyen las 22 categorías originales. Los 500
casos de train y los 250 de dev se procesaron por separado. No se entrenó
ni ajustó ningún modelo. Se informa test por separado para futuras comparaciones.

## Test · 250 documentos, 5.661 anotaciones

| Motor | Precisión exacta | Sensibilidad exacta | F1 | F2 | Completas | Parciales | Omitidas |
|---|---:|---:|---:|---:|---:|---:|---:|
| Python | 94,87 % | 41,81 % | 58,04 % | 47,08 % | 2411 | 74 | 3176 |
| Rust | 94,87 % | 41,81 % | 58,04 % | 47,08 % | 2411 | 74 | 3176 |
| Python + NER | 92,65 % | 41,85 % | 57,65 % | 47,00 % | 2423 | 94 | 3144 |
| Presidio | 29,33 % | 34,80 % | 31,83 % | 33,55 % | 2433 | 246 | 2982 |

Los intervalos de Python y Rust coincidieron documento a documento en los
1.000 casos. Esto mide posiciones, sin comparar categorías ni marcadores.
Cada documento de test dejó al menos una anotación sin cubrir por completo
con cada motor. MEDDOCAN anota también edad, sexo y geografía, que la
aplicación puede conservar deliberadamente. La omisión de esas etiquetas no
equivale automáticamente a una fuga clínica. Tampoco se evaluó la entrega
final, el OCR o la población chilena con este conjunto.

| Cobertura completa en test | Python y Rust | Presidio |
|---|---:|---:|
| Nombres de pacientes | 499/502 | 315/502 |
| Nombres de profesionales | 491/501 | 357/501 |
| Calles | 250/413 | 10/413 |
| ID de paciente | 269/283 | 13/283 |
| ID de aseguramiento | 1/198 | 12/198 |
| Hospital | 0/130 | 89/130 |
| Territorio | 7/956 | 497/956 |

Priorizar identificadores de aseguramiento y direcciones. Revisar con
ejemplos de train qué identificadores se deben ocultar en el perfil ES.
Presidio detecta ubicaciones adicionales. Antes de usarlo como segunda
opinión habría que medir cuánto texto clínico inutiliza y revisar sus
alertas. El NER opcional cubrió 12 anotaciones completas adicionales en
términos netos y redujo la precisión exacta. Mantenerlo opcional.

El cálculo exacto exige igualdad de inicio y fin sin categoría. La cobertura
usa la unión de los intervalos y cuenta todos los caracteres de la anotación,
incluidos espacios. Ocultar un párrafo entero puede cubrir una entidad sin
acertar sus límites. Se incluye también precisión y sensibilidad por carácter.
Las posiciones BRAT se verificaron contra el texto original y se convirtieron
los índices UTF-8 de Rust a caracteres. Estas métricas son locales y difieren
de la evaluación oficial de la competición. Los tiempos incluyen carga del
motor y pueden variar según la carga concurrente.

## Reproducción

[SPACCC_MEDDOCAN](https://github.com/PlanTL-GOB-ES/SPACCC_MEDDOCAN/tree/783a6df385c975b328c99bcffb54196a9ba4078a)
© 2019 Secretaría de Estado para el Avance Digital (SEAD),
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
Se publican únicamente estadísticas agregadas del corpus sintético.

Desde la raíz, con el entorno de desarrollo Python y Cargo.

```bash
git clone https://github.com/PlanTL-GOB-ES/SPACCC_MEDDOCAN.git /tmp/medgold
git -C /tmp/medgold checkout 783a6df385c975b328c99bcffb54196a9ba4078a
(cd rust && cargo build --release --locked -p anonimizer-core --example meddocan)
python scripts/benchmark_meddocan.py /tmp/medgold/corpus --split dev --parity
python scripts/benchmark_meddocan.py /tmp/medgold/corpus --engine rust --split dev
```

Para comparar por separado, usar un entorno desechable con Python 3.12,
presidio-analyzer 2.2.366, tldextract 5.4.0, spaCy 3.8.21 y
[es_core_news_sm 3.8.0](https://github.com/explosion/spacy-models/releases/tag/es_core_news_sm-3.8.0)
(GPL-3.0). No se incorpora el modelo al producto. Instalar solo ese modelo
para evitar que el NER local seleccione otro. Presidio usa su configuración
española predeterminada con ese modelo. Se fuerza la lista de sufijos
incluida en tldextract para evitar solicitudes de actualización de dominios.

```bash
python scripts/benchmark_meddocan.py /tmp/medgold/corpus --engine ner --split dev
python scripts/benchmark_meddocan.py /tmp/medgold/corpus --engine presidio --split dev
```

Repetir con train y test para reproducir el informe. Reservar test para
medir versiones congeladas. Las pruebas de CI usan solo controles ficticios.

## Philter

El [código revisado](https://github.com/BCHSI/philter-ucsf/blob/4da3cf31c9bfbfd66c66b141c45ba7a47628dd0a/philter.py#L703)
mantiene mapas de intervalos conservados y excluidos, con precedencia entre
reglas. Conviene probar una protección explícita de valores clínicos con
unidades, enviando conflictos con datos identificables a revisión. Su perfil
UCSF usa vocabulario inglés y transform_text_asterisk conserva caracteres
fuera de ASCII como puntuación. No trasladar esa lógica literalmente a
nombres con tildes. No se atribuyen puntuaciones a Philter en español.
