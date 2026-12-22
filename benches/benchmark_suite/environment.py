"""Host environment detection and benchmark binary resolution."""

from __future__ import annotations

import os
import platform
import shutil
import subprocess
from pathlib import Path
from typing import Any

from .common import utc_now

def resolve_binary(raw: str) -> Path:
    path = Path(raw)
    if not path.is_absolute():
        path = (Path.cwd() / path).resolve()
    if not path.exists():
        raise SystemExit(f"ripseek binary not found: {path}")
    return path


def host_os() -> str:
    system = platform.system().lower()
    if system.startswith("win"):
        return "windows"
    if system == "darwin":
        return "macos"
    return "linux"


def runner_label() -> str:
    return os.environ.get("ImageOS") or os.environ.get("RUNNER_OS") or platform.platform()


def cpu_label() -> str:
    system = platform.system()
    try:
        if system == "Linux":
            with open("/proc/cpuinfo", "r", encoding="utf-8", errors="replace") as handle:
                for line in handle:
                    if line.lower().startswith("model name"):
                        return line.split(":", 1)[1].strip()
        elif system == "Darwin":
            output = subprocess.check_output(
                ["sysctl", "-n", "machdep.cpu.brand_string"],
                text=True,
                stderr=subprocess.DEVNULL,
            )
            return output.strip()
        elif system == "Windows":
            output = subprocess.check_output(
                [
                    "powershell",
                    "-NoLogo",
                    "-NoProfile",
                    "-Command",
                    "(Get-CimInstance Win32_Processor | Select-Object -First 1).Name",
                ],
                text=True,
                stderr=subprocess.DEVNULL,
                timeout=20,
            )
            if output.strip():
                return output.strip()
    except Exception:
        pass
    return platform.processor() or platform.machine() or "unknown CPU"


def rust_version() -> str:
    try:
        return subprocess.check_output(
            ["rustc", "--version"], text=True, stderr=subprocess.DEVNULL
        ).strip()
    except Exception:
        return "unknown"


def ripseek_version(binary: Path) -> str:
    try:
        return subprocess.check_output(
            [str(binary), "--version"], text=True, stderr=subprocess.DEVNULL
        ).strip()
    except Exception:
        return "unknown"


def powershell_command() -> list[str] | None:
    pwsh = shutil.which("pwsh")
    if pwsh:
        return [pwsh, "-NoLogo", "-NoProfile", "-Command"]
    powershell = shutil.which("powershell")
    if powershell:
        return [powershell, "-NoLogo", "-NoProfile", "-Command"]
    return None

def environment_info(binary: Path) -> dict[str, Any]:
    return {
        "os": host_os(),
        "runner": runner_label(),
        "platform": platform.platform(),
        "machine": platform.machine(),
        "cpu": cpu_label(),
        "cpuCount": os.cpu_count(),
        "rustc": rust_version(),
        "ripseek": ripseek_version(binary),
        "python": platform.python_version(),
        "generatedAt": utc_now(),
        "runUrl": os.environ.get("BENCHMARK_RUN_URL"),
        "commit": os.environ.get("GITHUB_SHA"),
    }
