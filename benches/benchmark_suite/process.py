"""Subprocess execution, peak-memory sampling, and row finalization."""

from __future__ import annotations

import ctypes
import json
import os
import statistics
import subprocess
import sys
import threading
import time
from pathlib import Path
from typing import Any, Sequence

from .models import CaptureResult, RunResult

class PROCESS_MEMORY_COUNTERS(ctypes.Structure):
    _fields_ = [
        ("cb", ctypes.c_ulong),
        ("PageFaultCount", ctypes.c_ulong),
        ("PeakWorkingSetSize", ctypes.c_size_t),
        ("WorkingSetSize", ctypes.c_size_t),
        ("QuotaPeakPagedPoolUsage", ctypes.c_size_t),
        ("QuotaPagedPoolUsage", ctypes.c_size_t),
        ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t),
        ("QuotaNonPagedPoolUsage", ctypes.c_size_t),
        ("PagefileUsage", ctypes.c_size_t),
        ("PeakPagefileUsage", ctypes.c_size_t),
    ]


def peak_working_set_windows(pid: int) -> float | None:
    if os.name != "nt":
        return None
    try:
        process_query_information = 0x0400
        process_vm_read = 0x0010
        kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
        psapi = ctypes.WinDLL("psapi", use_last_error=True)
        kernel32.OpenProcess.argtypes = [ctypes.c_ulong, ctypes.c_int, ctypes.c_ulong]
        kernel32.OpenProcess.restype = ctypes.c_void_p
        kernel32.CloseHandle.argtypes = [ctypes.c_void_p]
        kernel32.CloseHandle.restype = ctypes.c_int
        handle = kernel32.OpenProcess(
            process_query_information | process_vm_read, False, pid
        )
        if not handle:
            return None
        try:
            counters = PROCESS_MEMORY_COUNTERS()
            counters.cb = ctypes.sizeof(PROCESS_MEMORY_COUNTERS)
            psapi.GetProcessMemoryInfo.argtypes = [
                ctypes.c_void_p,
                ctypes.POINTER(PROCESS_MEMORY_COUNTERS),
                ctypes.c_ulong,
            ]
            psapi.GetProcessMemoryInfo.restype = ctypes.c_int
            if not psapi.GetProcessMemoryInfo(
                handle, ctypes.byref(counters), counters.cb
            ):
                return None
            return counters.PeakWorkingSetSize / (1024 * 1024)
        finally:
            kernel32.CloseHandle(handle)
    except Exception:
        return None


def normalize_ru_maxrss(value: int) -> float:
    if sys.platform == "darwin":
        return value / (1024 * 1024)
    return value / 1024


def run_once(cmd: Sequence[str], cwd: Path, timeout: int) -> RunResult:
    started = time.perf_counter()
    try:
        process = subprocess.Popen(
            list(cmd),
            cwd=str(cwd),
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
    except OSError as error:
        return RunResult(0.0, None, 1, f"{cmd[0]}: {error}")

    peak_mb: float | None = None
    code = 1
    error: str | None = None
    try:
        if os.name == "nt":
            process.wait(timeout=timeout)
            code = process.returncode if process.returncode is not None else 1
            peak_mb = peak_working_set_windows(process.pid)
        else:
            pid, status, usage = os.wait4(process.pid, 0)
            if hasattr(os, "waitstatus_to_exitcode"):
                code = os.waitstatus_to_exitcode(status)
            else:  # pragma: no cover - Python < 3.9 fallback
                code = os.WEXITSTATUS(status) if os.WIFEXITED(status) else 128 + os.WTERMSIG(status)
            process.returncode = code
            peak_mb = normalize_ru_maxrss(usage.ru_maxrss)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait()
        error = f"timed out after {timeout}s"
    except OSError as caught:
        error = str(caught)
    elapsed_ms = (time.perf_counter() - started) * 1000.0
    return RunResult(elapsed_ms, peak_mb, code, error)


def process_peak_mb(pid: int) -> float | None:
    """Best-effort peak/current resident memory for a live process."""
    if os.name == "nt":
        return peak_working_set_windows(pid)
    if sys.platform.startswith("linux"):
        try:
            with open(f"/proc/{pid}/status", "r", encoding="utf-8", errors="replace") as handle:
                for line in handle:
                    if line.startswith("VmHWM:") or line.startswith("VmRSS:"):
                        parts = line.split()
                        if len(parts) >= 2:
                            return int(parts[1]) / 1024.0
        except (OSError, ValueError):
            return None
        return None
    if sys.platform == "darwin":
        try:
            output = subprocess.check_output(
                ["ps", "-o", "rss=", "-p", str(pid)],
                text=True,
                stderr=subprocess.DEVNULL,
                timeout=2,
            )
            value = output.strip()
            if value:
                return int(value.split()[0]) / 1024.0
        except Exception:
            return None
    return None


class PeakSampler:
    """Sample a child process's peak RSS while it runs (Unix only)."""

    def __init__(self, pid: int) -> None:
        self.pid = pid
        self.peak: float | None = None
        self._stop = threading.Event()
        self._thread: threading.Thread | None = None

    def start(self) -> None:
        if os.name == "nt":
            return
        # Linux reads /proc cheaply; macOS has to spawn ps, so sample less often
        # to keep the measurement thread from competing with the timed child.
        interval = 0.1 if sys.platform == "darwin" else 0.005

        def loop() -> None:
            while not self._stop.is_set():
                value = process_peak_mb(self.pid)
                if value is not None:
                    self.peak = value if self.peak is None else max(self.peak, value)
                self._stop.wait(interval)

        self._thread = threading.Thread(target=loop, daemon=True)
        self._thread.start()

    def stop(self) -> float | None:
        self._stop.set()
        if self._thread is not None:
            self._thread.join(timeout=1.0)
        return self.peak


def run_capture_once(
    cmd: Sequence[str],
    cwd: Path,
    timeout: int,
    stdin_bytes: bytes | None = None,
) -> CaptureResult:
    started = time.perf_counter()
    try:
        process = subprocess.Popen(
            list(cmd),
            cwd=str(cwd),
            stdin=subprocess.PIPE if stdin_bytes is not None else subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
    except OSError as error:
        return CaptureResult(0.0, None, 1, b"", b"", f"{cmd[0]}: {error}")

    sampler: PeakSampler | None = None
    if os.name != "nt":
        sampler = PeakSampler(process.pid)
        sampler.start()

    stdout = b""
    stderr = b""
    code = 1
    error: str | None = None
    try:
        stdout, stderr = process.communicate(input=stdin_bytes, timeout=timeout)
        code = process.returncode if process.returncode is not None else 1
    except subprocess.TimeoutExpired:
        process.kill()
        try:
            stdout, stderr = process.communicate(timeout=5)
        except Exception:
            pass
        error = f"timed out after {timeout}s"
    except OSError as caught:
        error = str(caught)
        try:
            process.kill()
            process.wait(timeout=5)
        except Exception:
            pass

    elapsed_ms = (time.perf_counter() - started) * 1000.0
    peak_mb: float | None = None
    if os.name == "nt":
        peak_mb = peak_working_set_windows(process.pid)
    elif sampler is not None:
        peak_mb = sampler.stop()
    return CaptureResult(
        elapsed_ms,
        peak_mb,
        code,
        stdout or b"",
        stderr or b"",
        error,
    )


def parse_json_stdout(text: str) -> dict[str, Any]:
    for line in reversed(text.splitlines()):
        candidate = line.strip()
        if not candidate:
            continue
        try:
            parsed = json.loads(candidate)
        except json.JSONDecodeError:
            continue
        if isinstance(parsed, dict):
            return parsed
    raise ValueError("no JSON object found in stdout")


def failed_row(case: dict[str, Any], error: str) -> dict[str, Any]:
    return {
        **case,
        "ok": False,
        "error": error,
        "medianMs": None,
        "peakMemoryMb": None,
        "runsMs": [],
    }


def finalize_timed_row(
    case: dict[str, Any],
    times: Sequence[float],
    peaks: Sequence[float],
    codes: Sequence[int],
    errors: Sequence[str],
    extra: dict[str, Any] | None = None,
) -> dict[str, Any]:
    row = {**case}
    if extra:
        row.update(extra)
    if not times:
        row.update(
            {
                "ok": False,
                "error": "; ".join(errors) or "no successful runs",
                "medianMs": None,
                "peakMemoryMb": None,
                "runsMs": [],
            }
        )
        return row
    row.update(
        {
            "ok": True,
            "medianMs": round(statistics.median(times), 2),
            "minMs": round(min(times), 2),
            "maxMs": round(max(times), 2),
            "runsMs": [round(value, 2) for value in times],
            "peakMemoryMb": round(max(peaks), 2) if peaks else None,
            "exitCode": codes[-1] if codes else None,
            "errors": list(errors),
        }
    )
    return row


def capture_failure_message(result: CaptureResult, expected_code: int | None) -> str:
    if not result.ok:
        return result.error or "unknown error"
    stderr = result.stderr_text.strip()
    tail = stderr.splitlines()[-1][:300] if stderr else ""
    if expected_code is not None and result.code != expected_code:
        return f"exit code {result.code} (expected {expected_code}){': ' + tail if tail else ''}"
    return tail or f"exit code {result.code}"
