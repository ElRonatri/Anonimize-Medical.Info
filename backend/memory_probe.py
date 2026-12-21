"""Sonda de memoria: la aplicación real (ventana WebView2 + OCR) medida en cada etapa.

Uso (CI de Windows, ejecutable congelado)::

    AnonimizeMedical.exe --memory-probe informe.json [--low-resources] [--probe-idle 70]

Mide la memoria de todo el árbol de procesos (aplicación, ventana WebView2 y procesos de
extracción) con la ventana abierta, el máximo durante un lote de PDF escaneados por OCR, al
terminarlo y tras ``--probe-idle`` segundos de reposo (cuando el OCR ya debió liberarse). Sólo
usa documentos sintéticos y el informe no contiene texto: números y nombres de procesos.
"""

from __future__ import annotations

import base64
import json
import logging
import os
import threading
import time
from collections.abc import Callable
from pathlib import Path
from typing import Any

log = logging.getLogger(__name__)

SCANNED_FILES = 4  # PDF escaneados del lote (para que se usen varios procesos en modo normal)


def run(config: Any, out_path: Path, run_window: Callable[..., None], idle: float = 70.0,
        deadline: float = 600.0, settle: float = 8.0) -> int:
    import appdata
    import resources
    from anonymizer import ocr
    from privacy_probe import _scanned_pdf

    out_path.parent.mkdir(parents=True, exist_ok=True)
    report: dict[str, Any] = {"stage": "esperando la ventana", "measurements": {}}
    measurements: dict[str, Any] = report["measurements"]

    def write() -> None:
        out_path.write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")

    def expire() -> None:
        report["error"] = f"plazo de {deadline:.0f} s agotado en la etapa: {report['stage']}"
        write()
        os._exit(4)

    watchdog = threading.Timer(deadline, expire)
    watchdog.daemon = True
    watchdog.start()

    def drive(window: Any, api: Any) -> None:
        try:
            report["low_resources"] = api.low_resources()
            report["webview2_args"] = list(appdata.webview2_args())
            report["ocr_engines"] = ocr.available_engines()
            report["stage"] = "ventana abierta"
            time.sleep(settle)  # la interfaz termina de cargar y WebView2 se estabiliza
            measurements["window_open"] = resources.process_tree_memory()

            report["stage"] = "OCR"
            pdf = base64.b64encode(_scanned_pdf("Zxqwerty Memoria Qwmzk")).decode()
            files = [{"name": f"escaneo_{n}.pdf", "data": pdf} for n in range(1, SCANNED_FILES + 1)]
            job = api.start_batch(files, {"ocr_mode": "force", "max_workers": "auto"})
            report["workers"] = api._jobs[job["job_id"]].workers
            peak: dict[str, Any] = {"working_set_mb": 0.0}
            started = time.monotonic()
            state = api.get_job(job["job_id"])
            while not state["done"] and time.monotonic() - started < 300:
                sample = resources.process_tree_memory()
                if sample["working_set_mb"] > peak["working_set_mb"]:
                    peak = sample
                time.sleep(0.5)
                state = api.get_job(job["job_id"])
            report["ocr_seconds"] = round(time.monotonic() - started, 1)
            report["ocr_statuses"] = [i["status"] for i in state["items"]]
            report["mode"] = state.get("mode")
            measurements["ocr_peak"] = peak
            measurements["after_ocr"] = resources.process_tree_memory()

            report["stage"] = "reposo"
            time.sleep(idle)
            measurements["idle"] = resources.process_tree_memory()
            report["idle_seconds"] = idle
            report["ok"] = all(s == "done" for s in report["ocr_statuses"])
        except Exception as exc:  # el informe debe escribirse igual
            report["error"] = type(exc).__name__
            log.warning("Sonda de memoria: %s", type(exc).__name__)
        finally:
            write()
            window.destroy()

    run_window(config, on_loaded=drive)
    watchdog.cancel()
    report["stage"] = "cerrada"
    write()
    return 0 if report.get("ok") and "error" not in report else 1
