"""Cancelar un lote con OCR en curso (procesos en paralelo) no deja datos del documento en disco.

El escaneo lleva un dato centinela sintético. Tras cancelar y cerrar, se revisan las carpetas
temporales (aisladas para la prueba) y la de datos de la aplicación, en UTF-8 y UTF-16. Un control
positivo demuestra que la búsqueda encontraría el centinela si quedara.
"""

from __future__ import annotations

import base64
import sys
import tempfile
import time
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))

TOKEN = "Vadremkuz"
PAGE = f"EPICRISIS\nPaciente: Zxqwerty Centinela {TOKEN}\nRUT: 13.775.513-0\nHemoglobina 13.1 g/dL"


def _hits(roots: list[Path]) -> list[str]:
    needles = [TOKEN.encode(), TOKEN.encode("utf-16-le"), TOKEN.lower().encode()]
    found = []
    for root in roots:
        for path in root.rglob("*"):
            if path.is_file():
                data = path.read_bytes()
                if any(n in data for n in needles):
                    found.append(path.name)
    return found


@pytest.fixture
def isolated(tmp_path, monkeypatch):
    import appdata

    temp = tmp_path / "temp"
    temp.mkdir()
    for var in ("TMPDIR", "TEMP", "TMP"):
        monkeypatch.setenv(var, str(temp))
    monkeypatch.setattr(tempfile, "tempdir", str(temp))
    monkeypatch.setenv(appdata.ENV_DATA_DIR, str(tmp_path / "datos"))
    return [temp, tmp_path / "datos"]


def test_the_scanner_finds_a_leftover(isolated):
    leftover = isolated[0] / "resto.bin"
    leftover.write_bytes(f"x {TOKEN} y".encode("utf-16-le"))
    assert _hits(isolated) == ["resto.bin"]


def test_cancelling_an_ocr_batch_leaves_nothing_on_disk(isolated, monkeypatch):
    from anonymizer import ocr

    if "tesseract" not in ocr.available_engines():
        pytest.skip("Tesseract no está instalado")
    import api as api_module
    from api import Api
    from eval_ocr_degraded import scanned_pdf

    monkeypatch.setattr(api_module, "PARALLEL_MIN_BYTES", 0)  # forzar procesos en paralelo
    data = base64.b64encode(scanned_pdf([PAGE] * 3, "limpio", 7)).decode()
    api = Api()
    try:
        job = api.start_batch([{"name": f"escaneo_{n}.pdf", "data": data} for n in range(4)],
                              {"max_workers": 2, "ocr_mode": "force", "ocr_engine": "tesseract"})
        cancelled = False
        deadline = time.monotonic() + 180
        while time.monotonic() < deadline:
            state = api.get_job(job["job_id"])
            if not cancelled and any(i["status"] == "processing" and i["stage"] == "ocr" for i in state["items"]):
                assert api.cancel_job(job["job_id"])["ok"]
                cancelled = True
            if state["done"]:
                break
            time.sleep(0.05)
        assert cancelled and state["done"] and state["cancelled"], state
    finally:
        api.shutdown()
    time.sleep(0.5)  # los procesos de extracción ya terminaron (shutdown espera)
    assert _hits(isolated) == []
