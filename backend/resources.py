"""Uso de recursos: modo «Ahorro de recursos» y medición de memoria (sonda del CI).

* Con el modo activado se usa un solo proceso de OCR, la memoria del OCR se libera apenas
  termina cada lote y la ventana (WebView2) arranca con menos procesos y sin GPU.
* Sin el modo, los procesos de OCR y el motor se liberan tras ``IDLE_RELEASE_SECONDS`` sin uso.

La medición recorre el árbol de procesos de la aplicación (ventana WebView2 y procesos de
extracción incluidos) con la API de Windows o ``/proc``; no agrega dependencias.
"""

from __future__ import annotations

import os
import sys
from typing import Any

PREF_KEY = "lowResources"
IDLE_RELEASE_SECONDS = 60.0  # sin el modo: margen para el siguiente lote antes de liberar
LOW_IDLE_RELEASE_SECONDS = 0.5  # con el modo: se libera al terminar


def idle_release_seconds(low: bool) -> float:
    return LOW_IDLE_RELEASE_SECONDS if low else IDLE_RELEASE_SECONDS


# --------------------------------------------------------------------------- medición

def _windows_processes() -> dict[int, tuple[int, str]]:
    """pid -> (pid del padre, nombre del ejecutable)."""
    import ctypes
    from ctypes import wintypes

    class PROCESSENTRY32W(ctypes.Structure):
        _fields_ = [("dwSize", wintypes.DWORD), ("cntUsage", wintypes.DWORD),
                    ("th32ProcessID", wintypes.DWORD), ("th32DefaultHeapID", ctypes.c_size_t),
                    ("th32ModuleID", wintypes.DWORD), ("cntThreads", wintypes.DWORD),
                    ("th32ParentProcessID", wintypes.DWORD), ("pcPriClassBase", ctypes.c_long),
                    ("dwFlags", wintypes.DWORD), ("szExeFile", ctypes.c_wchar * 260)]

    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)  # type: ignore[attr-defined]
    kernel32.CreateToolhelp32Snapshot.restype = wintypes.HANDLE
    snapshot = kernel32.CreateToolhelp32Snapshot(0x00000002, 0)  # TH32CS_SNAPPROCESS
    out: dict[int, tuple[int, str]] = {}
    entry = PROCESSENTRY32W()
    entry.dwSize = ctypes.sizeof(PROCESSENTRY32W)
    try:
        ok = kernel32.Process32FirstW(snapshot, ctypes.byref(entry))
        while ok:
            out[int(entry.th32ProcessID)] = (int(entry.th32ParentProcessID), str(entry.szExeFile))
            ok = kernel32.Process32NextW(snapshot, ctypes.byref(entry))
    finally:
        kernel32.CloseHandle(snapshot)
    return out


def _windows_memory(pid: int) -> tuple[int, int]:
    """(working set, memoria privada) en bytes."""
    import ctypes
    from ctypes import wintypes

    class PROCESS_MEMORY_COUNTERS_EX(ctypes.Structure):
        _fields_ = [("cb", wintypes.DWORD), ("PageFaultCount", wintypes.DWORD),
                    ("PeakWorkingSetSize", ctypes.c_size_t), ("WorkingSetSize", ctypes.c_size_t),
                    ("QuotaPeakPagedPoolUsage", ctypes.c_size_t), ("QuotaPagedPoolUsage", ctypes.c_size_t),
                    ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t),
                    ("QuotaNonPagedPoolUsage", ctypes.c_size_t), ("PagefileUsage", ctypes.c_size_t),
                    ("PeakPagefileUsage", ctypes.c_size_t), ("PrivateUsage", ctypes.c_size_t)]

    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)  # type: ignore[attr-defined]
    psapi = ctypes.WinDLL("psapi", use_last_error=True)  # type: ignore[attr-defined]
    kernel32.OpenProcess.restype = wintypes.HANDLE
    handle = kernel32.OpenProcess(0x1000 | 0x0010, False, pid)  # QUERY_LIMITED_INFORMATION | VM_READ
    if not handle:
        return 0, 0
    try:
        counters = PROCESS_MEMORY_COUNTERS_EX()
        counters.cb = ctypes.sizeof(counters)
        if not psapi.GetProcessMemoryInfo(handle, ctypes.byref(counters), counters.cb):
            return 0, 0
        return int(counters.WorkingSetSize), int(counters.PrivateUsage)
    finally:
        kernel32.CloseHandle(handle)


def _linux_processes() -> dict[int, tuple[int, str]]:
    out: dict[int, tuple[int, str]] = {}
    for entry in os.listdir("/proc"):
        if not entry.isdigit():
            continue
        try:
            with open(f"/proc/{entry}/stat", encoding="utf-8", errors="replace") as fh:
                stat = fh.read()
        except OSError:
            continue
        name = stat[stat.find("(") + 1: stat.rfind(")")]
        parent = int(stat[stat.rfind(")") + 2:].split()[1])
        out[int(entry)] = (parent, name)
    return out


def _linux_memory(pid: int) -> tuple[int, int]:
    rss = private = 0
    try:
        with open(f"/proc/{pid}/status", encoding="utf-8") as fh:
            for line in fh:
                if line.startswith("VmRSS:"):
                    rss = int(line.split()[1]) * 1024
                elif line.startswith("RssAnon:"):
                    private = int(line.split()[1]) * 1024
    except OSError:
        pass
    return rss, private


def process_tree_memory(root: int | None = None) -> dict[str, Any]:
    """Memoria del proceso `root` (por defecto, éste) y de todos sus descendientes, en MB."""
    root = os.getpid() if root is None else root
    windows = sys.platform == "win32"
    table = _windows_processes() if windows else _linux_processes()
    memory = _windows_memory if windows else _linux_memory
    tree = {root}
    changed = True
    while changed:
        changed = False
        for pid, (parent, _) in table.items():
            if parent in tree and pid not in tree and pid != parent:
                tree.add(pid)
                changed = True
    by_name: dict[str, dict[str, float]] = {}
    total_ws = total_private = 0
    for pid in tree:
        ws, private = memory(pid)
        total_ws += ws
        total_private += private
        name = table.get(pid, (0, "?"))[1].lower()
        group = by_name.setdefault(name, {"processes": 0, "working_set_mb": 0.0})
        group["processes"] += 1
        group["working_set_mb"] += ws / 2**20
    return {
        "processes": len(tree),
        "working_set_mb": round(total_ws / 2**20, 1),
        "private_mb": round(total_private / 2**20, 1),
        "by_name": {k: {"processes": int(v["processes"]), "working_set_mb": round(v["working_set_mb"], 1)}
                    for k, v in sorted(by_name.items())},
    }
