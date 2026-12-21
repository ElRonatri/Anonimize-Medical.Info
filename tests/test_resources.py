"""Ahorro de recursos: liberar el OCR en reposo, modo de un proceso y medición de memoria."""

from __future__ import annotations

import base64
import json
import subprocess
import sys
import time

import pytest

import appdata
import resources
from anonymizer import ocr


@pytest.fixture
def api(tmp_path, monkeypatch):
    from api import Api

    monkeypatch.setenv(appdata.ENV_DATA_DIR, str(tmp_path))
    instance = Api()
    yield instance
    instance.shutdown()


def text_pdf() -> str:
    from anonymizer.redact_pdf import synthetic_text_pdf

    return base64.b64encode(synthetic_text_pdf(["Paciente: Juan Perez Soto"])).decode()


def wait(api, job_id):
    state = api.get_job(job_id)
    while not state["done"]:
        time.sleep(0.05)
        state = api.get_job(job_id)
    return state


# --------------------------------------------------------------------------- preferencia y ventana

def test_low_resources_pref_only_accepts_booleans(tmp_path, monkeypatch):
    monkeypatch.setenv(appdata.ENV_DATA_DIR, str(tmp_path))
    store = appdata.PrefStore()
    assert store.set("lowResources", True) and store.load()["lowResources"] is True
    assert not store.set("lowResources", "si")


def test_webview2_args_follow_the_mode():
    try:
        appdata.set_low_resources(False)
        assert appdata.webview2_args() == appdata.WEBVIEW2_ARGS
        appdata.set_low_resources(True)
        args = appdata.webview2_args()
        assert set(appdata.WEBVIEW2_ARGS) <= set(args)  # privacidad: nunca se pierden
        assert "--renderer-process-limit=1" in args and "--disable-gpu" in args
        env: dict[str, str] = {}
        appdata.configure_webview2_environment(env)
        assert "--disable-gpu" in env[appdata.WEBVIEW2_ARGS_ENV]

        class Props:
            AdditionalBrowserArguments = "--pywebview"

        props = Props()
        appdata._append_args(props)
        assert "--renderer-process-limit=1" in props.AdditionalBrowserArguments
    finally:
        appdata.set_low_resources(False)


# --------------------------------------------------------------------------- API

def test_low_resources_uses_a_single_process(api):
    assert api.get_app_info()["low_resources"] is False
    api.set_pref("lowResources", True)
    assert api.get_app_info()["low_resources"] is True
    job = api.start_batch([{"name": "a.pdf", "data": text_pdf()}] * 2, {"max_workers": 4, "parallel": "force"})
    assert api._jobs[job["job_id"]].workers == 1
    state = wait(api, job["job_id"])
    assert state["mode"] == "sequential" and all(i["status"] == "done" for i in state["items"])


def test_ocr_is_released_after_idle(api, monkeypatch):
    released = []
    monkeypatch.setattr(resources, "IDLE_RELEASE_SECONDS", 0.2)
    monkeypatch.setattr(ocr, "release_engines", lambda: released.append(time.monotonic()) or True)
    wait(api, api.start_batch([{"name": "a.pdf", "data": text_pdf()}], {})["job_id"])
    deadline = time.monotonic() + 5
    while not released and time.monotonic() < deadline:
        time.sleep(0.05)
    assert released, "el motor de OCR no se liberó tras el reposo"
    time.sleep(0.5)
    assert len(released) == 1  # una sola vez por lote, no en cada espera


def test_parallel_pool_is_closed_after_idle(api, monkeypatch):
    monkeypatch.setattr(resources, "IDLE_RELEASE_SECONDS", 0.3)
    files = [{"name": f"{n}.pdf", "data": text_pdf()} for n in range(2)]
    state = wait(api, api.start_batch(files, {"parallel": "force", "max_workers": 2})["job_id"])
    if state["mode"] != "parallel":
        pytest.skip("un solo núcleo: sin procesos en paralelo")
    deadline = time.monotonic() + 10
    while api._pool is not None and time.monotonic() < deadline:
        time.sleep(0.05)
    assert api._pool is None
    # El siguiente lote vuelve a crear los procesos sin problemas.
    again = wait(api, api.start_batch(files, {"parallel": "force", "max_workers": 2})["job_id"])
    assert all(i["status"] == "done" for i in again["items"])


def test_release_engines_reports_what_it_freed(monkeypatch):
    monkeypatch.setattr(ocr, "_rapid_engine", object())
    assert ocr.release_engines() is True
    assert ocr._rapid_engine is None and ocr.release_engines() is False


# --------------------------------------------------------------------------- medición

def test_process_tree_memory_includes_children():
    child = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(5)"])
    try:
        time.sleep(0.3)
        tree = resources.process_tree_memory()
        assert tree["processes"] >= 2 and tree["working_set_mb"] > 5
        assert any("python" in name for name in tree["by_name"])
    finally:
        child.kill()
        child.wait()


@pytest.mark.skipif("tesseract" not in ocr.available_engines(), reason="Tesseract no disponible")
def test_memory_probe_report(tmp_path, monkeypatch):
    import main
    import memory_probe
    from api import Api

    monkeypatch.setenv(appdata.ENV_DATA_DIR, str(tmp_path / "datos"))
    monkeypatch.setattr(resources, "IDLE_RELEASE_SECONDS", 0.2)

    class Window:
        def destroy(self):
            pass

    def fake_window(config, on_loaded):
        api = Api(low_resources=config.low_resources)
        try:
            on_loaded(Window(), api)
        finally:
            api.shutdown()

    config = main.parse_args(["--memory-probe", str(tmp_path / "m.json"), "--low-resources", "--probe-idle", "1"])
    assert config.low_resources and config.probe_idle == 1
    code = memory_probe.run(config, tmp_path / "m.json", fake_window, idle=1, settle=0)
    report = json.loads((tmp_path / "m.json").read_text(encoding="utf-8"))
    assert code == 0, report
    assert report["low_resources"] is True and report["workers"] == 1
    assert set(report["measurements"]) == {"window_open", "ocr_peak", "after_ocr", "idle"}
    assert "Zxqwerty" not in json.dumps(report)
