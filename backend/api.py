"""API expuesta a la interfaz React a través de `window.pywebview.api`.

El trabajo pesado (lectura de PDF y OCR) se ejecuta en un hilo secundario que consume una
cola de lotes; la interfaz consulta el avance con `get_job` sin bloquearse. Re-anonimizar
con otras opciones usa los documentos ya extraídos en memoria y toma milisegundos.
"""

from __future__ import annotations

import base64
import logging
import os
import queue
import re
import threading
import time
import uuid
from concurrent.futures import FIRST_COMPLETED, Future, wait
from concurrent.futures.process import BrokenProcessPool
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

import resources
from anonymizer import (
    ExtractionError,
    __version__,
    anonymize_document,
    file_guard,
    guard,
    identifiers,
    load_text,
    ner,
    ocr,
    parallel,
    review,
)
from anonymizer.detector import compile_terms
from anonymizer.document import Document
from anonymizer.exporters import FORMATS, export_bytes
from anonymizer.pipeline import anonymize_combined, anonymize_with_redactor
from anonymizer.privacy import log_exception
from anonymizer.rebuild_pdf import PrivacyCheckError, rebuild_pdf
from anonymizer.redact_pdf import ALLOWED_DPI, DEFAULT_DPI, redact_pdf, redact_pdfs_combined
from appdata import PrefStore

# Respuestas y argumentos JSON intercambiados con la interfaz (PyWebView).
JSONDict = dict[str, Any]

log = logging.getLogger(__name__)

MAX_FILE_BYTES = 80 * 1024 * 1024  # 80 MB por archivo

# Formatos de exportación: los de texto (exporters.FORMATS) y el PDF censurado (página por página).
PDF_FORMAT = "pdf"
# PDF censurado: "rebuilt" (predeterminado, privacidad estricta) crea un PDF nuevo con el texto
# anonimizado; "original" recrea cada página como imagen con los datos tapados.
PDF_MODES = ("rebuilt", "original")
EXPORT_FORMATS: dict[str, tuple[str, str]] = {**FORMATS, PDF_FORMAT: ("PDF censurado", ".pdf")}
# Vista "todo junto": id del resultado combinado y nombre genérico de su archivo (nunca el de un
# documento: suele incluir el nombre del paciente).
COMBINED_ID = "combined"
COMBINED_NAME = "documentos_agrupados"
# Arrancar procesos cuesta ~0,2-0,4 s; con PDFs de texto livianos (KB) el lote entero tarda menos.
# Se usa paralelo con OCR forzado, con lotes grandes (los escaneos pesan cientos de KB por página)
# o si los procesos ya están activos. Medición en docs/benchmarks.md.
PARALLEL_MIN_BYTES = 1024 * 1024


_STOP = ""  # en la cola: termina el hilo de trabajo


def _dialog_type(name: str) -> Any:
    """Compatibilidad entre pywebview 4.x (OPEN_DIALOG) y 5.x+ (FileDialog.OPEN)."""
    import webview

    file_dialog = getattr(webview, "FileDialog", None)
    if file_dialog is not None:
        return getattr(file_dialog, name)
    return getattr(webview, f"{name}_DIALOG")


def _merge_pdf_reports(reports: list[JSONDict]) -> JSONDict:
    """Resumen de varios informes de PDF censurado (sin valores, sólo marcadores y conteos)."""
    return {
        "pages": sum(r.get("pages", 0) for r in reports),
        "redactions": sum(r.get("redactions", 0) for r in reports),
        "annotations_removed": sum(r.get("annotations_removed", 0) for r in reports),
        "unlocated": sorted({u for r in reports for u in r.get("unlocated", [])}),
        "page_errors": sum(len(r.get("page_errors", [])) for r in reports),
        "edited_ignored": any(r.get("edited_ignored") for r in reports),
        "pages_unverified": sum(len(r.get("pages_without_text", [])) + len(r.get("pages_unverified", []))
                                for r in reports),
        "manual_review": any(r.get("manual_review") for r in reports),
        "privacy_check": "passed" if reports and all(r.get("privacy_check") == "passed" for r in reports) else None,
        "mode": reports[0].get("mode") if reports else None,
    }


def _file_size(path: str | None) -> int:
    try:
        return max(1, os.path.getsize(path)) if path else 1
    except OSError:
        return 1


def _eta(job: Job, items: list[Any]) -> float | None:
    """Segundos restantes estimados, ponderando cada archivo por su tamaño."""
    if job.started is None or not items:
        return None
    elapsed = time.monotonic() - job.started
    total = sum(i.size for i in items)
    done = sum(i.size * i.fraction() for i in items)
    if elapsed < 1.0 or done <= 0 or total <= 0:
        return None
    return round(float(elapsed * (total - done) / done), 1)


def _error(code: str, detail: str = "") -> JSONDict:
    return {"ok": False, "error": code, "detail": detail}


_UNSAFE_NAME_RE = re.compile(r'[<>:"/\\|?*\x00-\x1f]+')


def _hidden_values(meta: JSONDict | None) -> dict[str, str]:
    """Valores ocultados del resultado (valor → marcador). Nunca se registran ni se devuelven."""
    return {v: e.get("placeholder", "") for e in (meta or {}).get("entities", []) or []
            for v in e.get("values", []) or [] if isinstance(v, str)}


# Los nombres de archivo originales no se reutilizan nunca (salida, diálogo ni `source_file` del
# .json): suelen llevar el nombre o el RUT del paciente, y lo que sólo está en el nombre no se puede
# detectar en el texto. Siempre un nombre genérico.
GENERIC_NAME = "documento"


def _export_text(fmt: str, data: bytes) -> str:
    """Texto que de verdad queda en el archivo exportado (en .docx, el de todas sus partes XML)."""
    if fmt != "docx":
        return data.decode("utf-8", "replace")
    import html
    import io
    import zipfile

    with zipfile.ZipFile(io.BytesIO(data)) as z:
        xml = "\n".join(z.read(n).decode("utf-8", "replace") for n in z.namelist() if n.endswith(".xml"))
    return html.unescape(re.sub(r"<[^>]+>", "", xml))


def leaked_values(text: str, meta: JSONDict | None, whitelist: list[str] | None = None) -> int:
    """Control final de una exportación: cuántos valores ocultados siguen en `text` (fuera de la
    lista de excepciones). Sólo un número: nunca los valores."""
    pattern = compile_terms(_hidden_values(meta))
    if pattern is None:
        return 0
    allowed_re = compile_terms(whitelist or [])
    allowed = [(m.start(), m.end()) for m in allowed_re.finditer(text)] if allowed_re else []
    return sum(1 for m in pattern.finditer(text) if not any(a <= m.start() and m.end() <= b for a, b in allowed))


def atomic_write(target: Path, data: bytes) -> None:
    """Escribe sólo un archivo ya verificado: primero en un temporal oculto de la misma carpeta y
    luego se renombra. Un corte o cierre abrupto no deja un archivo final a medias; si algo falla,
    el temporal se borra."""
    tmp = target.with_name(f".{target.name}.{uuid.uuid4().hex[:8]}.partial")
    try:
        with open(tmp, "wb") as fh:
            fh.write(data)
            fh.flush()
            os.fsync(fh.fileno())
        os.replace(tmp, target)
    except BaseException:
        try:
            tmp.unlink()
        except OSError:
            pass
        raise


def verify_output(fmt: str, data: bytes, meta: JSONDict | None, *, source: str | None, target: Path | None,
                  whitelist: list[str] | None = None, pdf_mode: str = "rebuilt") -> JSONDict:
    """Segunda capa (detector independiente + valores ocultados) sobre el archivo final en memoria.

    Devuelve el informe sin valores; `report["verdict"] == "block"` impide escribirlo."""
    inspection = file_guard.inspect(fmt, data, source=source, filename=target.name if target else None,
                                    pdf_mode=pdf_mode, whitelist=whitelist)
    report = inspection.public()
    if fmt != "pdf":
        report["leaked"] = leaked_values(_export_text(fmt, data), meta, whitelist)
    if report["leaked"]:
        report["verdict"] = "block"
    return report


REVIEW_REQUIRED = "privacy_review_required"


def _guard_blocked(report: JSONDict) -> JSONDict:
    """Error de una salida que no se entrega: «privacy_check_failed» (bloqueo) o
    «privacy_review_required» (alertas pendientes: el usuario debe ocultarlas o conservar ese valor)."""
    if report.get("verdict") == "review":
        log.warning("Exportación detenida: %s alertas de privacidad pendientes de revisión", report.get("review"))
        return {**_error(REVIEW_REQUIRED), "guard": report}
    log.warning("La verificación independiente bloqueó una exportación (%s críticos, %s sin revisar)",
                report.get("critical"), len(report.get("unverified") or []))
    return {**_error("privacy_check_failed"), "guard": report}


def _delivers(report: JSONDict) -> bool:
    return report.get("verdict") == "pass"


def safe_stem(name: str | None, fallback: str = "documento") -> str:
    stem = Path(name or "").stem
    stem = _UNSAFE_NAME_RE.sub("_", stem).strip(" ._")
    return stem[:120] or fallback


@dataclass
class Item:
    id: str
    name: str
    path: str | None = None
    data: bytes | None = None
    doc: Document | None = None
    status: str = "queued"  # queued | processing | done | error | cancelled
    stage: str = ""  # text | ocr | anonymize
    page: int = 0
    pages: int = 0
    error: str = ""
    detail: str = ""
    result: JSONDict | None = None
    size: int = 1  # bytes (peso para el tiempo estimado)
    worker: int | None = None  # pid del proceso que lo extrajo

    def public(self) -> JSONDict:
        return {"id": self.id, "name": self.name, "status": self.status, "stage": self.stage,
                "page": self.page, "pages": self.pages, "error": self.error, "detail": self.detail,
                "worker": self.worker}

    def fraction(self) -> float:
        if self.status in ("done", "error", "cancelled"):
            return 1.0
        if self.status == "processing" and self.pages:
            return 0.95 * min(self.page, self.pages) / self.pages
        return 0.0


@dataclass
class Job:
    id: str
    item_ids: list[str]
    options: JSONDict
    num: int = 0  # número para la cancelación compartida con los procesos
    workers: int = 1
    mode: str = "sequential"  # sequential | parallel
    cancelled: bool = False
    done: bool = False
    current: str | None = None
    started: float | None = None
    finished: set[str] = field(default_factory=set)


class Api:
    def __init__(self, prefs: PrefStore | None = None, low_resources: bool = False) -> None:
        self._prefs = prefs or PrefStore()
        self._force_low = low_resources  # --low-resources (CI); si no, la preferencia
        self._idle_pending = False  # hay procesos o modelos de OCR que liberar tras el lote
        self._window: Any | None = None  # webview.Window; privado: pywebview no expone atributos que empiezan con "_"
        self._lock = threading.RLock()
        self._items: dict[str, Item] = {}
        self._jobs: dict[str, Job] = {}
        self._queue: queue.Queue[str] = queue.Queue()
        self._worker: threading.Thread | None = None
        self._pool: parallel.ExtractionPool | None = None
        self._job_counter = 0

    def _set_window(self, window: Any) -> None:  # webview.Window
        self._window = window

    # ------------------------------------------------------------------ preferencias
    def get_prefs(self) -> JSONDict:
        """Preferencias guardadas (sólo claves y tipos permitidos; ver appdata.PREF_RULES)."""
        return {"ok": True, "prefs": self._prefs.load()}

    def set_pref(self, key: str, value: Any) -> JSONDict:
        try:
            saved = self._prefs.set(str(key), value)
        except OSError as exc:
            log_exception(log, "No se pudo guardar una preferencia", exc)
            return _error("write_error")
        return {"ok": saved} if saved else _error("invalid_pref")

    def low_resources(self) -> bool:
        """Modo «Ahorro de recursos» (preferencia del usuario o --low-resources)."""
        return self._force_low or self._prefs.load().get(resources.PREF_KEY) is True

    # ------------------------------------------------------------------ info
    def get_app_info(self) -> JSONDict:
        return {
            "version": __version__,
            "ocr": ocr.info(),
            "ocr_available": ocr.available(),
            "regions": {k: list(v) for k, v in identifiers.REGIONES.items()},
            "country_formats": identifiers.formatos_por_pais(),
            "export_formats": list(EXPORT_FORMATS),
            "pdf_dpi": {"allowed": list(ALLOWED_DPI), "default": DEFAULT_DPI},
            "ner": ner.info(),
            "cpu_count": parallel.cpu_count(),
            "default_workers": parallel.default_workers(),
            "low_resources": self.low_resources(),
        }

    # ------------------------------------------------------------------ selección de archivos
    def open_file_dialog(self) -> list[str]:
        if self._window is None:
            return []
        result = self._window.create_file_dialog(
            _dialog_type("OPEN"),
            allow_multiple=True,
            file_types=("Documentos (*.pdf;*.txt)", "PDF (*.pdf)", "Texto (*.txt)"),
        )
        if not result:
            return []
        return [str(p) for p in (result if isinstance(result, (list, tuple)) else [result])]

    # ------------------------------------------------------------------ lotes
    def start_batch(self, files: list[JSONDict], options: JSONDict | None = None) -> JSONDict:
        """Encola archivos para procesarlos en segundo plano.

        `files`: [{"path": "C:/..."} | {"name": "x.pdf", "data": "<base64 o data URL>"}]
        """
        items, rejected = [], []
        for f in files or []:
            name = f.get("name") or Path(f.get("path") or "documento").name
            item = Item(id=uuid.uuid4().hex[:12], name=name, path=f.get("path"))
            if f.get("data") is not None:
                try:
                    data = f["data"]
                    if "," in data[:100]:  # data URL "data:application/pdf;base64,...."
                        data = data.split(",", 1)[1]
                    item.data = base64.b64decode(data)
                except Exception as exc:
                    item.status, item.error, item.detail = "error", "read_error", str(exc)
            if item.data is not None and len(item.data) > MAX_FILE_BYTES:
                item.status, item.error, item.data = "error", "file_too_large", None
            if item.path is None and item.data is None and item.status != "error":
                item.status, item.error = "error", "file_not_found"
            item.size = len(item.data) if item.data is not None else _file_size(item.path)
            items.append(item)
            if item.status == "error":
                rejected.append(item.id)
        with self._lock:
            for item in items:
                self._items[item.id] = item
        job = self._enqueue([i.id for i in items if i.id not in rejected], options)
        return {"ok": True, "job_id": job.id, "items": [i.public() for i in items]}

    def reload_items(self, item_ids: list[str], options: JSONDict | None = None) -> JSONDict:
        """Vuelve a extraer (p. ej. tras cambiar el modo de OCR) documentos ya cargados."""
        with self._lock:
            ids = [i for i in item_ids or [] if i in self._items
                   and (self._items[i].path or self._items[i].data)]
            for i in ids:
                item = self._items[i]
                item.status, item.stage, item.page, item.error, item.detail = "queued", "", 0, "", ""
        job = self._enqueue(ids, options)
        return {"ok": True, "job_id": job.id, "items": [self._items[i].public() for i in ids]}

    def _enqueue(self, ids: list[str], options: JSONDict | None) -> Job:
        opts = dict(options or {})
        with self._lock:
            self._job_counter += 1
            num = self._job_counter
        # Ahorro de recursos: un solo proceso (el OCR corre en este mismo, sin procesos extra).
        workers = 1 if self.low_resources() else parallel.resolve_workers(opts.get("max_workers"))
        job = Job(id=uuid.uuid4().hex[:12], item_ids=ids, options=opts, num=num, workers=workers)
        with self._lock:
            self._jobs[job.id] = job
            if not ids:
                job.done = True
                return job
            if self._worker is None or not self._worker.is_alive():
                self._worker = threading.Thread(target=self._work, name="anonymizer-worker", daemon=True)
                self._worker.start()
        self._queue.put(job.id)
        return job

    def get_job(self, job_id: str, known: list[str] | None = None) -> JSONDict:
        """Estado del lote. Incluye el resultado de cada archivo terminado sólo una vez."""
        known_set = set(known or [])
        with self._lock:
            job = self._jobs.get(job_id)
            if job is None:
                return _error("no_job")
            items = [self._items[i] for i in job.item_ids if i in self._items]
            results = {i.id: i.result for i in items
                       if i.status == "done" and i.result and i.id not in known_set}
            active = [i.id for i in items if i.status == "processing"]
            return {
                "ok": True,
                "done": job.done,
                "cancelled": job.cancelled,
                "current": job.current or (active[0] if active else None),
                "active": active,
                "workers": job.workers,
                "mode": job.mode,
                "total": len(items),
                "completed": sum(1 for i in items if i.status in ("done", "error", "cancelled")),
                "eta_seconds": None if job.done else _eta(job, items),
                "items": [i.public() for i in items],
                "results": results,
            }

    def cancel_job(self, job_id: str) -> JSONDict:
        with self._lock:
            job = self._jobs.get(job_id)
            if job is None:
                return _error("no_job")
            job.cancelled = True
            pool = self._pool
        if pool is not None:
            pool.cancel_job(job.num)  # los procesos lo ven en la siguiente página
        return {"ok": True}

    def shutdown(self) -> None:
        """Detiene los procesos de extracción y el hilo de trabajo (al cerrar la aplicación)."""
        if self._worker is not None and self._worker.is_alive():
            self._queue.put(_STOP)
        with self._lock:
            pool, self._pool = self._pool, None
        if pool is not None:
            pool.shutdown()

    def remove_items(self, item_ids: list[str]) -> JSONDict:
        with self._lock:
            for i in item_ids or []:
                self._items.pop(i, None)
        return {"ok": True}

    def _release_idle(self) -> None:
        """Sin lotes pendientes: cierra los procesos de extracción y libera el motor de OCR."""
        self._idle_pending = False
        self._discard_pool()
        ocr.release_engines()

    def _work(self) -> None:
        while True:
            if self._idle_pending:
                try:
                    job_id = self._queue.get(timeout=resources.idle_release_seconds(self.low_resources()))
                except queue.Empty:
                    self._release_idle()
                    continue
            else:
                job_id = self._queue.get()
            if job_id == _STOP:
                return
            with self._lock:
                job = self._jobs.get(job_id)
            if job is None:
                continue
            job.started = time.monotonic()
            pending = [i for i in job.item_ids if i in self._items]
            try:
                if self._use_parallel(job, pending):
                    job.mode = "parallel"
                    self._run_parallel(job, pending)
                else:
                    self._run_sequential(job, pending)
            except Exception as exc:  # pragma: no cover - p. ej. no se pudo crear el pool
                log_exception(log, "Error en el lote %s", exc, job.id)
                with self._lock:
                    for item_id in pending:
                        item = self._items.get(item_id)
                        if item is not None and item.status in ("queued", "processing"):
                            item.status, item.error = "error", "process_error"
            with self._lock:
                job.current = None
                job.done = True
            self._idle_pending = True

    # ---------------------------------------------------------------- modo secuencial (1 proceso)
    def _run_sequential(self, job: Job, ids: list[str]) -> None:
        opts = job.options
        for item_id in ids:
            with self._lock:
                maybe = self._items.get(item_id)
                if maybe is None:
                    continue
                item = maybe
                if job.cancelled:
                    item.status = "cancelled"
                    continue
                job.current = item_id
                item.status, item.stage, item.page, item.worker = "processing", "text", 0, os.getpid()

            def progress(page: int, total: int, stage: str, item: Item = item) -> None:
                if job.cancelled:
                    raise parallel.Cancelled  # se abandona el documento en la página actual
                with self._lock:
                    item.page, item.pages, item.stage = page, total, stage

            try:
                if item.data is None and item.path:
                    item.data = parallel.read_source(item.path, None)
                doc = parallel.extract_in_thread(item.name, item.path, item.data, opts.get("ocr_mode", "auto"),
                                                 opts.get("ocr_engine", "auto"), progress)
            except parallel.Cancelled:
                with self._lock:
                    item.status = "cancelled"
                continue
            except ExtractionError as exc:
                self._fail(item, str(exc))
                continue
            except Exception as exc:  # pragma: no cover - errores inesperados
                log_exception(log, "Error procesando el elemento %s", exc, item.id)
                self._fail(item, "process_error")
                continue
            self._finish(item, doc, opts)

    # ---------------------------------------------------------------- modo paralelo (procesos)
    def _ensure_pool(self, workers: int) -> parallel.ExtractionPool:
        with self._lock:
            pool = self._pool
        if pool is not None and pool.workers != workers:
            pool.shutdown()  # entre lotes el pool está libre: se ajusta al nuevo tamaño
            pool = None
        if pool is None:
            pool = parallel.ExtractionPool(workers, self._on_worker_progress)
            with self._lock:
                self._pool = pool
        return pool

    def _on_worker_progress(self, item_id: str, page: int, total: int, stage: str) -> None:
        with self._lock:
            item = self._items.get(item_id)
            if item is None or item.status not in ("queued", "processing"):
                return
            item.status = "processing"  # un proceso lo tomó (respeta el orden de la cola)
            item.page, item.stage = page, stage
            if total:
                item.pages = total

    def _use_parallel(self, job: Job, ids: list[str]) -> bool:
        if job.workers <= 1 or len(ids) <= 1:
            return False
        with self._lock:
            warm = self._pool is not None and self._pool.workers == job.workers
            total = sum(self._items[i].size for i in ids if i in self._items)
        forced = job.options.get("parallel") == "force"  # diagnóstico (autoprueba del .exe)
        return forced or warm or job.options.get("ocr_mode") == "force" or total >= PARALLEL_MIN_BYTES

    def _discard_pool(self) -> None:
        with self._lock:
            pool, self._pool = self._pool, None
        if pool is not None:
            try:
                pool.shutdown()
            except Exception as exc:  # pragma: no cover - pool ya roto
                log_exception(log, "Error cerrando un pool roto", exc)

    def _run_parallel(self, job: Job, ids: list[str]) -> None:
        opts = job.options
        futures: dict[Future[Any], Item] = {}
        try:
            pool = self._ensure_pool(job.workers)
            for item_id in ids:  # se envían en el orden de la cola
                with self._lock:
                    maybe = self._items.get(item_id)
                    if maybe is None:
                        continue
                    item = maybe
                    item.status, item.stage, item.page = "queued", "", 0
                future = pool.submit(item.id, job.num, item.name, item.path if item.data is None else None,
                                     item.data, opts.get("ocr_mode", "auto"), opts.get("ocr_engine", "auto"))
                futures[future] = item
        except (BrokenProcessPool, OSError) as exc:
            # Los procesos no pudieron arrancar: el lote se procesa en modo secuencial.
            log_exception(log, "Pool de procesos no disponible; se usa modo secuencial", exc)
            self._discard_pool()
            for future in futures:
                future.cancel()
            self._run_sequential(job, ids)
            return

        cancel_sent = False
        retry: list[str] = []
        remaining = set(futures)
        while remaining:
            done, remaining = wait(remaining, timeout=0.2, return_when=FIRST_COMPLETED)
            if job.cancelled and not cancel_sent:
                cancel_sent = True
                pool.cancel_job(job.num)
                for future in remaining:
                    future.cancel()  # los que aún no empezaron no llegan a ejecutarse
            for future in done:
                if not self._collect(futures[future], future, opts):
                    retry.append(futures[future].id)
        if retry:
            # Un proceso murió (p. ej. memoria insuficiente): el pool queda inservible. Se descarta
            # (el próximo lote crea uno nuevo) y los archivos afectados se reprocesan aquí mismo.
            self._discard_pool()
            self._run_sequential(job, retry)

    def _collect(self, item: Item, future: Future[Any], opts: JSONDict) -> bool:
        """Registra el resultado de un proceso. False si el pool se rompió (hay que reintentar)."""
        if future.cancelled():
            with self._lock:
                item.status = "cancelled"
            return True
        try:
            state, payload, pid = future.result()
        except BrokenProcessPool as exc:
            log_exception(log, "Un proceso de extracción terminó inesperadamente (%s)", exc, item.id)
            return False
        except Exception as exc:  # pragma: no cover - error inesperado del proceso
            log_exception(log, "Error en un proceso de extracción (%s)", exc, item.id)
            self._fail(item, "process_error")
            return True
        with self._lock:
            item.worker = pid
        if state == "ok":
            self._finish(item, payload, opts)
        elif state == "cancelled":
            with self._lock:
                item.status = "cancelled"
        else:
            self._fail(item, payload)
        return True

    # ---------------------------------------------------------------- resultados
    def _finish(self, item: Item, doc: Document, opts: JSONDict) -> None:
        with self._lock:
            item.stage = "anonymize"
        try:
            result = self._anonymize(doc, opts, item)
        except Exception as exc:  # pragma: no cover - errores inesperados
            log_exception(log, "Error procesando el elemento %s", exc, item.id)
            self._fail(item, "process_error")
            return
        with self._lock:
            item.doc, item.result, item.status, item.pages = doc, result, "done", result["pages"]

    def _fail(self, item: Item, code: str) -> None:
        with self._lock:
            item.status, item.error, item.detail = "error", code.split(":", 1)[0], code

    @staticmethod
    def _anonymize(doc: Document, options: JSONDict, item: Item) -> JSONDict:
        result = anonymize_document(doc, options)
        result["ok"] = True
        result["id"] = item.id
        result["file_name"] = item.name
        return result

    # ------------------------------------------------------------------ texto pegado
    def process_text(self, text: str, options: JSONDict | None = None) -> JSONDict:
        if not text or not text.strip():
            return _error("empty_text")
        item = Item(id=uuid.uuid4().hex[:12], name="texto", status="done")
        item.doc = load_text(text, name="texto")
        item.result = self._anonymize(item.doc, options or {}, item)
        item.pages = item.result["pages"]
        with self._lock:
            self._items[item.id] = item
        return {"ok": True, "item": item.public(), "result": item.result}

    # ------------------------------------------------------------------ re-anonimizar
    def reprocess(self, options: JSONDict | None = None, item_ids: list[str] | None = None) -> JSONDict:
        """Re-anonimiza documentos ya extraídos con nuevas opciones (sin releer los PDF)."""
        with self._lock:
            ids = item_ids if item_ids is not None else list(self._items)
            targets = [(self._items[i], self._items[i].doc) for i in ids if i in self._items]
        results = {}
        for item, doc in targets:
            if doc is None:
                continue
            try:
                result = self._anonymize(doc, options or {}, item)
            except Exception as exc:  # pragma: no cover
                log_exception(log, "Error re-anonimizando el elemento %s", exc, item.id)
                results[item.id] = _error("process_error", str(exc))
                continue
            with self._lock:
                item.result = result
            results[item.id] = result
        if not results and item_ids:
            return _error("no_document")
        return {"ok": True, "results": results}

    # ------------------------------------------------------------------ todo junto
    def _combined_docs(self, item_ids: list[str] | None) -> tuple[list[str], list[Document]]:
        """Documentos ya procesados, en el orden pedido (los demás se omiten)."""
        with self._lock:
            pairs = [(i, self._items[i].doc) for i in dict.fromkeys(item_ids or [])
                     if i in self._items and self._items[i].status == "done"]
        found = [(i, doc) for i, doc in pairs if doc is not None]
        return [i for i, _ in found], [doc for _, doc in found]

    def combine_items(self, item_ids: list[str], options: JSONDict | None = None) -> JSONDict:
        """Anonimiza varios documentos ya procesados como uno solo (vista "todo junto").

        Un único `Redactor` para todos: la misma persona lleva el mismo marcador en todos los
        documentos. No se guarda nada: el resultado vive en la interfaz mientras la opción esté activa.
        """
        ids, docs = self._combined_docs(item_ids)
        if not docs:
            return _error("no_document")
        try:
            result, _ = anonymize_combined(docs, options or {})
        except Exception as exc:  # pragma: no cover
            log_exception(log, "Error agrupando documentos", exc)
            return _error("process_error", str(exc))
        result.update(ok=True, id=COMBINED_ID, ids=ids, file_name=COMBINED_NAME)
        return {"ok": True, "result": result}

    # ------------------------------------------------------------------ revisión (semáforo)
    def _docs_of(self, document: JSONDict) -> list[Document]:
        """Documentos leídos (en memoria) detrás de un resultado o de la vista «todo junto»."""
        if document.get("ids") is not None:
            return self._combined_docs(document["ids"])[1]
        with self._lock:
            item = self._items.get(document.get("id") or "")
        return [item.doc] if item is not None and item.doc is not None else []

    def _accepted_of(self, document: JSONDict) -> list[str]:
        """Páginas sin verificar que el usuario aceptó. En «todo junto» cada una va ligada a su
        documento («<id>#<página>») y se traduce a la etiqueta de la posición actual («2:3»): una
        etiqueta por posición no vale, porque al quitar o reordenar documentos señalaría otra página."""
        raw = [str(p) for p in document.get("accept_incomplete") or []]
        if document.get("ids") is None:
            return raw
        ids, _ = self._combined_docs(document["ids"])
        position = {doc_id: n for n, doc_id in enumerate(ids, start=1)}
        out = []
        for entry in raw:
            doc_id, sep, page = entry.rpartition("#")
            if sep and doc_id in position and page.isdigit():
                out.append(review.page_label(position[doc_id] if len(ids) > 1 else None, int(page)))
        return out

    def review_documents(self, documents: list[JSONDict], options: JSONDict | None = None) -> JSONDict:
        """Semáforo de cada resultado (`{"id", "text", "ids"?, "accept_incomplete"?}`) sin valores."""
        whitelist = (options or {}).get("whitelist")
        reviews: JSONDict = {}
        for document in documents or []:
            try:
                reviews[str(document.get("id"))] = review.review(
                    document.get("text") or "", source=self._source_text(document), docs=self._docs_of(document),
                    whitelist=whitelist, accepted_incomplete=self._accepted_of(document))
            except Exception as exc:  # ante la duda, rojo: nunca verde por un error
                log_exception(log, "Error en la revisión de privacidad", exc)
                reviews[str(document.get("id"))] = {"status": review.RED, "alerts": [], "error": True}
        return {"ok": True, "reviews": reviews}

    def _incomplete_blocked(self, document: JSONDict) -> JSONDict | None:
        """Páginas sin verificar no aceptadas por el usuario en ese documento: no se entrega."""
        pending = review.incomplete_error(self._docs_of(document), self._accepted_of(document))
        if not pending:
            return None
        log.warning("Salida detenida: %s páginas sin verificar", len(pending))
        return {**_error("incomplete_pages"), "pages": pending}

    # ------------------------------------------------------------------ exportación
    def _source_text(self, document: JSONDict) -> str | None:
        """Texto original (sólo en memoria) para que la verificación cruce los nombres del original."""
        if document.get("ids") is not None:
            _, docs = self._combined_docs(document["ids"])
            return "\n".join(d.full_text() for d in docs) or None
        with self._lock:
            item = self._items.get(document.get("id") or "")
        return item.doc.full_text() if item is not None and item.doc is not None else None

    def _content(self, document: JSONDict, fmt: str, options: JSONDict | None) -> tuple[str, JSONDict]:
        """Texto y metadatos a exportar.

        Si el usuario no editó el resultado, se regenera en el formato más adecuado:
        texto plano para .txt y Markdown (estructura de títulos, listas y tablas) para .docx.
        Si lo editó, se respeta su versión tal cual.
        """
        text = document.get("text", "")
        meta = dict(document.get("meta") or {})
        if document.get("edited"):
            return text, meta
        want = {"txt": "text", "docx": "markdown"}.get(fmt)
        if document.get("ids") is not None:  # vista "todo junto"
            _, docs = self._combined_docs(document["ids"])
            if want and docs and meta.get("format") != want:
                result, _ = anonymize_combined(docs, {**(options or {}), "output_format": want})
                return result["text"], {**meta, **result}
            return text, meta
        with self._lock:
            item = self._items.get(document.get("id") or "")
        if want and item is not None and item.doc is not None and meta.get("format") != want:
            result = anonymize_document(item.doc, {**(options or {}), "output_format": want})
            return result["text"], {**meta, **result}
        return text, meta

    def export_file(self, document: JSONDict, fmt: str = "md", options: JSONDict | None = None) -> JSONDict:
        """Guarda un resultado. `document`: {"id", "name", "text", "edited", "meta"}."""
        if fmt not in EXPORT_FORMATS:
            return _error("unsupported_format", fmt)
        if self._window is None:
            return _error("no_window")
        combined = document.get("ids") is not None
        if fmt == PDF_FORMAT and not (self._combined_pdf_sources(document) if combined
                                      else self._pdf_source(document)):
            return _error("not_pdf")
        label, ext = EXPORT_FORMATS[fmt]
        name = COMBINED_NAME if combined else GENERIC_NAME
        result = self._window.create_file_dialog(
            _dialog_type("SAVE"),
            save_filename=f"{name}_anonimizado{ext}",
            file_types=(f"{label} (*{ext})",),
        )
        if not result:
            return {"ok": False, "cancelled": True}
        target = Path(result[0] if isinstance(result, (list, tuple)) else str(result))
        if target.suffix.lower() != ext:
            target = target.with_name(target.name + ext)
        return self.export_document(target, document, fmt, options)

    def export_document(self, target: Path, document: JSONDict, fmt: str,
                        options: JSONDict | None = None) -> JSONDict:
        """Escribe un resultado (o el resultado "todo junto", si trae `ids`) en `target`."""
        if (blocked := self._incomplete_blocked(document)) is not None:
            return blocked
        combined = document.get("ids") is not None
        if fmt == PDF_FORMAT:
            if combined:
                return self._write_combined_pdf(target, document, options)
            return self._write_redacted_pdf(target, document, options)
        text, meta = self._content(document, fmt, options)
        meta["name"] = COMBINED_NAME if combined else GENERIC_NAME  # nunca el nombre original
        return self._write(target, fmt, text, meta, options, self._source_text(document))

    def export_batch(self, documents: list[JSONDict], fmt: str = "md", options: JSONDict | None = None,
                     generic_names: bool = True) -> JSONDict:
        """Exporta varios resultados a una carpeta elegida por el usuario."""
        if fmt not in EXPORT_FORMATS:
            return _error("unsupported_format", fmt)
        if self._window is None:
            return _error("no_window")
        folder = self._window.create_file_dialog(_dialog_type("FOLDER"))
        if not folder:
            return {"ok": False, "cancelled": True}
        folder_path = Path(folder[0] if isinstance(folder, (list, tuple)) else str(folder))
        return self.export_to_folder(str(folder_path), documents, fmt, options, generic_names)

    def export_to_folder(self, folder: str, documents: list[JSONDict], fmt: str,
                         options: JSONDict | None = None, generic_names: bool = True) -> JSONDict:
        if fmt not in EXPORT_FORMATS:
            return _error("unsupported_format", fmt)
        folder_path = Path(folder)
        _, ext = EXPORT_FORMATS[fmt]
        written: list[str] = []
        used: set[str] = set()
        skipped = 0
        reports: list[JSONDict] = []
        pending: list[tuple[Path, bytes]] = []
        # 1) Todo se genera y se verifica en memoria; si un documento no pasa, no se escribe ninguno.
        for index, document in enumerate(documents or [], start=1):
            if (blocked := self._incomplete_blocked(document)) is not None:
                return {**blocked, "written": [], "failed_index": index}
            if fmt == PDF_FORMAT and self._pdf_source(document) is None:
                skipped += 1  # texto pegado o .txt: no hay PDF que recrear
                continue
            # Los nombres originales suelen incluir el nombre del paciente: opción genérica.
            # `generic_names` se mantiene por compatibilidad: el nombre original no se usa nunca.
            stem = f"{GENERIC_NAME}_{index:02d}"
            stem = f"{stem}_anonimizado"
            candidate, n = stem, 2
            while candidate.lower() in used or (folder_path / f"{candidate}{ext}").exists():
                candidate, n = f"{stem}_{n}", n + 1
            used.add(candidate.lower())
            target = folder_path / f"{candidate}{ext}"
            if fmt == PDF_FORMAT:
                data, res = self._redacted_pdf_bytes(target, document, options)
                if data is not None:
                    reports.append(res["report"])
            else:
                text, meta = self._content(document, fmt, options)
                meta["name"] = f"{candidate}{ext}"
                data, res = self._serialize(target, fmt, text, meta, options, self._source_text(document))
            if data is None:
                return {**res, "written": [], "failed_index": index}
            pending.append((target, data))
        # 2) Escritura atómica de cada archivo; ante un error se deshace lo ya escrito.
        for target, data in pending:
            try:
                atomic_write(target, data)
            except OSError as exc:
                for done in written:
                    try:
                        Path(done).unlink()
                    except OSError:
                        pass
                return {**_error("write_error", str(exc)), "written": []}
            written.append(str(target))
        out: JSONDict = {"ok": True, "folder": str(folder_path), "count": len(written), "written": written}
        if fmt == PDF_FORMAT:
            out["skipped"] = skipped
            out["report"] = _merge_pdf_reports(reports)
        return out

    # ------------------------------------------------------------------ PDF censurado
    def _pdf_source(self, document: JSONDict) -> tuple[Item, bytes] | None:
        """El elemento y los bytes del PDF original, si el documento proviene de un PDF."""
        with self._lock:
            item = self._items.get(document.get("id") or "")
        if item is None or item.doc is None or (item.data is None and not item.path):
            return None  # p. ej. texto pegado: no hay PDF original
        try:
            data = item.data if item.data is not None else parallel.read_source(item.path, None)
        except (OSError, ValueError, ExtractionError):
            return None
        return (item, data) if data[:5] == b"%PDF-" else None

    def _combined_pdf_sources(self, document: JSONDict) -> list[tuple[bytes, Document]]:
        """Los PDFs originales de la vista "todo junto", en su orden (sin el texto pegado ni .txt)."""
        sources = []
        for item_id in document.get("ids") or []:
            source = self._pdf_source({"id": item_id})
            if source is not None and source[0].doc is not None:
                sources.append((source[1], source[0].doc))
        return sources

    @staticmethod
    def _pdf_mode(options: JSONDict | None) -> str:
        mode = (options or {}).get("pdf_mode")
        return mode if mode in PDF_MODES else "rebuilt"

    @staticmethod
    def _rebuilt(docs: list[Any], options: JSONDict) -> tuple[bytes, JSONDict]:
        if len(docs) == 1:
            result, redactor = anonymize_with_redactor(docs[0], options)
        else:
            result, redactor = anonymize_combined(docs, options)
        return rebuild_pdf(docs, result, redactor)

    @staticmethod
    def _blocked(report: JSONDict) -> JSONDict | None:
        """Control final del modo "original": un dato detectado que no se ubicó en las páginas podría
        seguir visible, así que no se guarda (se sugiere el PDF reconstruido)."""
        if report.get("unlocated"):
            return {**_error("privacy_check_failed"), "report": {**report, "privacy_check": "failed"}}
        report["privacy_check"] = "passed"
        report["mode"] = "original"
        return None

    @staticmethod
    def _pdf_settings(options: JSONDict | None) -> tuple[JSONDict, int, bool]:
        opts = dict(options or {})
        try:
            dpi = int(opts.get("pdf_dpi", DEFAULT_DPI))
        except (TypeError, ValueError):
            dpi = DEFAULT_DPI
        return opts, dpi, bool(opts.get("pdf_labels", True))

    def _guard_pdf(self, target: Path, pdf: bytes, report: JSONDict, rebuilt: bool,
                   source: str | None, opts: JSONDict) -> JSONDict | None:
        """Verificación independiente del PDF final en memoria. Devuelve el error si se bloquea."""
        guard_report = verify_output("pdf", pdf, None, source=source, target=target,
                                     whitelist=opts.get("whitelist"), pdf_mode="rebuilt" if rebuilt else "original")
        report["guard"] = guard_report
        if not _delivers(guard_report):
            return {**_guard_blocked(guard_report), "report": {**report, "privacy_check": "failed"}}
        return None

    def _combined_pdf_bytes(self, target: Path, document: JSONDict,
                            options: JSONDict | None) -> tuple[bytes | None, JSONDict]:
        """Un único PDF censurado con las páginas de todos los PDFs agrupados, en orden (en memoria)."""
        sources = self._combined_pdf_sources(document)
        ids, docs = self._combined_docs(document.get("ids"))
        if not sources:
            return None, _error("not_pdf")
        opts, dpi, labels = self._pdf_settings(options)
        rebuilt = self._pdf_mode(opts) == "rebuilt"
        try:
            if rebuilt:  # incluye también el texto pegado y los .txt del grupo
                pdf, report = self._rebuilt(docs, opts)
            else:
                pdf, report = redact_pdfs_combined(sources, docs, opts, dpi=dpi, labels=labels)
        except PrivacyCheckError:
            log.warning("El control final de privacidad bloqueó un PDF agrupado")
            return None, _error("privacy_check_failed")
        except Exception as exc:
            log_exception(log, "Error generando el PDF censurado agrupado", exc)
            return None, _error("process_error", str(exc))
        if not rebuilt and (blocked := self._blocked(report)) is not None:
            return None, blocked
        report["edited_ignored"] = bool(document.get("edited"))
        # Modo original: el texto pegado o los .txt no tienen páginas que recrear.
        report["skipped"] = 0 if rebuilt else len(ids) - len(sources)
        source = "\n".join(d.full_text() for d in docs)
        if (blocked := self._guard_pdf(target, pdf, report, rebuilt, source, opts)) is not None:
            return None, blocked
        return pdf, {"ok": True, "report": report}

    def _redacted_pdf_bytes(self, target: Path, document: JSONDict,
                            options: JSONDict | None) -> tuple[bytes | None, JSONDict]:
        source = self._pdf_source(document)
        if source is None:
            return None, _error("not_pdf")
        item, data = source
        assert item.doc is not None
        opts, dpi, labels = self._pdf_settings(options)
        rebuilt = self._pdf_mode(opts) == "rebuilt"
        try:
            if rebuilt:
                pdf, report = self._rebuilt([item.doc], opts)
            else:
                pdf, report = redact_pdf(data, item.doc, opts, dpi=dpi, labels=labels)
        except PrivacyCheckError:
            log.warning("El control final de privacidad bloqueó un PDF")
            return None, _error("privacy_check_failed")
        except Exception as exc:
            log_exception(log, "Error generando el PDF censurado", exc)
            return None, _error("process_error", str(exc))
        if not rebuilt and (blocked := self._blocked(report)) is not None:
            return None, blocked
        # Las ediciones manuales del texto no se pueden trasladar al PDF: se avisa.
        report["edited_ignored"] = bool(document.get("edited"))
        if (blocked := self._guard_pdf(target, pdf, report, rebuilt, item.doc.full_text(), opts)) is not None:
            return None, blocked
        return pdf, {"ok": True, "report": report}

    @staticmethod
    def _commit(target: Path, data: bytes | None, res: JSONDict) -> JSONDict:
        if data is None:
            return res
        try:
            atomic_write(target, data)
        except OSError as exc:
            return _error("write_error", str(exc))
        return {**res, "path": str(target)}

    def _write_combined_pdf(self, target: Path, document: JSONDict, options: JSONDict | None) -> JSONDict:
        return self._commit(target, *self._combined_pdf_bytes(target, document, options))

    def _write_redacted_pdf(self, target: Path, document: JSONDict, options: JSONDict | None) -> JSONDict:
        return self._commit(target, *self._redacted_pdf_bytes(target, document, options))

    @staticmethod
    def _serialize(target: Path, fmt: str, content: str, meta: JSONDict | None, options: JSONDict | None = None,
                   source: str | None = None) -> tuple[bytes | None, JSONDict]:
        """Archivo final en memoria y su verificación. (None, error) si no se puede entregar."""
        name = str((meta or {}).get("name") or "")
        if meta is not None and not (name == COMBINED_NAME or name.startswith(GENERIC_NAME)):
            meta = {**meta, "name": GENERIC_NAME}  # sólo nombres genéricos llegan al archivo
        try:
            data = export_bytes(fmt, content, meta)
        except ImportError as exc:
            return None, _error("missing_dependency", str(exc))
        report = verify_output(fmt, data, meta, source=source, target=target,
                               whitelist=(options or {}).get("whitelist"))
        if not _delivers(report):
            return None, _guard_blocked(report)
        return data, {"ok": True, "guard": report}

    @staticmethod
    def _write(target: Path, fmt: str, content: str, meta: JSONDict | None,
               options: JSONDict | None = None, source: str | None = None) -> JSONDict:
        return Api._commit(target, *Api._serialize(target, fmt, content, meta, options, source))

    def copy_to_clipboard(self, text: str, options: JSONDict | None = None,
                          document: JSONDict | None = None) -> JSONDict:
        """El portapapeles también es una salida: la misma verificación, y sólo si pasa se copia.

        `copied`: el backend lo copió. `approved` sin `copied`: no hay portapapeles nativo y la interfaz
        puede copiar ese mismo texto. Bloqueo, alerta pendiente, páginas sin verificar (si se indica el
        `document`) o error: no se copia nada. Con `document` (o `options["document"]`), el texto se
        cruza además con los nombres del original de ese documento."""
        if document is None and isinstance((options or {}).get("document"), dict):
            document = (options or {})["document"]
        if document is not None and (blocked := self._incomplete_blocked(document)) is not None:
            return blocked
        source = self._source_text(document) if isinstance(document, dict) else None
        findings = guard.scan(text or "", source, whitelist=(options or {}).get("whitelist"))
        if guard.verdict(findings) != "pass":
            return _guard_blocked({**guard.summary(findings), "where": ["clipboard"],
                                   "alerts": [f.public() for f in findings]})
        try:
            import pyperclip
        except ImportError:
            return {"ok": True, "approved": True, "copied": False}
        try:
            pyperclip.copy(text)
            return {"ok": True, "approved": True, "copied": True}
        except Exception:
            # pyperclip sin portapapeles del sistema (Linux sin xclip/xsel): el texto ya pasó el
            # control, así que la interfaz puede copiarlo ella misma (revisión de Claude sobre f4e6f21)
            return {"ok": True, "approved": True, "copied": False}
