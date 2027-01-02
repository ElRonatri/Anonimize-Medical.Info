"""Repetir hallazgos por la API Python con las cinco salidas de la batería."""
import json
import os
import tempfile
from pathlib import Path

import appdata
from api import Api
from familias import run_case

CASES = [
    ("corte", "Nombre: Jara\nRojas, Diego\nPA 120/80", ("Rojas", "Diego"), "PA 120/80"),
    ("ocr", "Marta R0jas no presenta alergias.\nMarta Rojas.", ("Marta", "Rojas"), "alergias"),
    ("dosis", "Calle Norte 1234, 5 U de insulina", ("Norte", "1234"), "5 U de insulina"),
    ("calle", "Calle de 9 de Julio 4532\nPA 120/80", ("Julio", "4532"), "PA 120/80"),
    ("sodio", "Domicilio: Los Aromos 2345 Na+=139", ("Aromos", "2345"), "Na+=139"),
    ("cloro", "Domicilio: Los Aromos 2345 Cl-=103", ("Aromos", "2345"), "Cl-=103"),
    ("sat", "Domicilio: Los Aromos 2345 SpO₂=98%", ("Aromos", "2345"), "SpO₂=98%"),
    ("cp", "Domicilio: Los Aromos 1234 Unidad=905\nPA 120/80", ("Aromos", "905"), "PA 120/80"),
]


for variant in ("Rojas Diego", "Rojas, diego", "rojas, diego", "Rojas / Diego", "Rojas,\nDiego"):
    CASES.append(("continuacion", f"Nombre: Jara\n{variant}\nPA 120/80", ("Rojas", "Diego"), "PA 120/80"))


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        os.environ[appdata.ENV_DATA_DIR] = tmp
        api = Api()
        try:
            for case in CASES:
                row = run_case(api, case, ["txt", "md", "json", "docx", "pdf"], Path(tmp))
                print(json.dumps(row, ensure_ascii=False))
        finally:
            api.shutdown()
