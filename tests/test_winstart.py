"""Arranque en Windows: DLL bloqueadas por "descargado de internet" y mensaje de error legible."""

from __future__ import annotations

import os
import re
from pathlib import Path

import pytest

import main
import winstart

ROOT = Path(__file__).resolve().parent.parent


def test_unblock_removes_zone_identifier_streams(tmp_path, monkeypatch):
    """Quita la marca de los binarios (en Windows es un flujo `archivo:Zone.Identifier`)."""
    removed: list[str] = []

    def fake_remove(path: str) -> None:  # simula que todos los binarios traen la marca
        if not path.endswith(winstart.ZONE_STREAM):
            raise OSError("sólo se deben borrar flujos Zone.Identifier")
        removed.append(path)

    monkeypatch.setattr(winstart.os, "remove", fake_remove)
    (tmp_path / "_internal" / "pythonnet" / "runtime").mkdir(parents=True)
    for name in ("_internal/pythonnet/runtime/Python.Runtime.dll", "_internal/clr_loader/ffi/ClrLoader.dll",
                 "AnonimizeMedical.exe", "_internal/webview/lib/WebView2Loader.dll", "_internal/web/index.html"):
        path = tmp_path / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(b"x")
    assert winstart.unblock_own_files(tmp_path) == 4  # .dll/.exe, no el .html
    assert all(p.endswith(":Zone.Identifier") for p in removed)
    assert any("Python.Runtime.dll" in p for p in removed)


def test_unblock_ignores_files_without_mark_or_permission(tmp_path):
    (tmp_path / "a.dll").write_bytes(b"x")
    assert winstart.unblock_own_files(tmp_path) == 0  # sin marca: no falla ni toca el archivo
    assert (tmp_path / "a.dll").read_bytes() == b"x"


def test_unblock_can_be_disabled_for_ci_negative_control(tmp_path, monkeypatch):
    monkeypatch.setenv(winstart.ENV_SKIP_UNBLOCK, "1")
    monkeypatch.setattr(winstart.os, "remove", lambda p: pytest.fail("no debía desbloquear"))
    (tmp_path / "a.dll").write_bytes(b"x")
    assert winstart.unblock_own_files(tmp_path) == 0


@pytest.mark.skipif(os.name != "nt", reason="los flujos alternativos (ADS) sólo existen en NTFS")
def test_unblock_real_alternate_data_stream(tmp_path):
    dll = tmp_path / "x.dll"
    dll.write_bytes(b"x")
    Path(str(dll) + ":Zone.Identifier").write_text("[ZoneTransfer]\nZoneId=3\n")
    assert winstart.unblock_own_files(tmp_path) == 1
    assert not os.path.exists(str(dll) + ":Zone.Identifier")


def test_startup_error_explains_the_fix_in_spanish():
    text = winstart.startup_error_text(RuntimeError(
        "Failed to resolve Python.Runtime.Loader.Initialize from C:\\x\\Python.Runtime.dll"))
    assert "Unblock-File" in text and "Desbloquear" in text and "WebView2" in text
    assert "RuntimeError" in text and len(text) < 1200


def test_spec_writes_exe_config_allowing_own_dlls():
    spec = (ROOT / "anonimize.spec").read_text(encoding="utf-8")
    assert "AnonimizeMedical.exe.config" in spec
    assert re.search(r"loadFromRemoteSources enabled=\\?\"true\\?\"", spec)


def test_main_shows_friendly_error_when_window_fails(monkeypatch):
    shown: list[BaseException] = []
    monkeypatch.setattr(main, "is_frozen", lambda: True)
    monkeypatch.setattr(main, "run_window", lambda config: (_ for _ in ()).throw(RuntimeError("Python.Runtime")))
    monkeypatch.setattr(winstart, "show_startup_error", shown.append)
    monkeypatch.setattr(winstart, "unblock_own_files", lambda root: 0)
    assert main.main([]) == 1
    assert shown and "Python.Runtime" in str(shown[0])


def test_self_test_checks_webview_runtime_only_on_windows():
    source = (ROOT / "backend" / "main.py").read_text(encoding="utf-8")
    assert 'checks["webview_runtime"] = _webview_runtime_loads()' in source
    assert "import webview.platforms.winforms" in source
