"""Benchmark execution wrappers for CLI and capture-based cases."""

from __future__ import annotations

import statistics
from pathlib import Path
from typing import Any, Callable, Sequence

from .models import CaptureResult
from .process import (
    capture_failure_message,
    failed_row,
    finalize_timed_row,
    run_capture_once,
    run_once,
)

def benchmark_feature_case(
    case: dict[str, Any],
    cwd: Path,
    runs: int,
    timeout: int,
    warmups: int = 1,
    prepare: Callable[[], None] | None = None,
    stdin_bytes: bytes | Callable[[], bytes] | None = None,
    extract: Callable[[CaptureResult], dict[str, Any]] | None = None,
    expected_code: int | None = 0,
) -> dict[str, Any]:
    """Capture-based benchmark for feature rows with exit-code validation."""
    for _ in range(warmups):
        if prepare is not None:
            prepare()
        payload = stdin_bytes() if callable(stdin_bytes) else stdin_bytes
        warm = run_capture_once(case["command"], cwd, timeout, payload)
        if not warm.ok or (expected_code is not None and warm.code != expected_code):
            return failed_row(case, capture_failure_message(warm, expected_code))

    times: list[float] = []
    peaks: list[float] = []
    codes: list[int] = []
    errors: list[str] = []
    last_result: CaptureResult | None = None
    for _ in range(runs):
        if prepare is not None:
            prepare()
        payload = stdin_bytes() if callable(stdin_bytes) else stdin_bytes
        result = run_capture_once(case["command"], cwd, timeout, payload)
        if not result.ok or (expected_code is not None and result.code != expected_code):
            errors.append(capture_failure_message(result, expected_code))
            continue
        times.append(result.elapsed_ms)
        if result.peak_mb is not None:
            peaks.append(result.peak_mb)
        codes.append(result.code)
        last_result = result

    extra: dict[str, Any] | None = None
    if extract is not None and last_result is not None:
        try:
            extra = extract(last_result)
        except Exception as error:  # pragma: no cover - defensive
            errors.append(f"extract failed: {error}")
    return finalize_timed_row(case, times, peaks, codes, errors, extra)


def benchmark_case(
    case: dict[str, Any],
    cwd: Path,
    runs: int,
    timeout: int,
    warmups: int = 1,
) -> dict[str, Any]:
    for _ in range(warmups):
        warm = run_once(case["command"], cwd, timeout)
        if not warm.ok:
            return {
                **case,
                "ok": False,
                "error": warm.error,
                "medianMs": None,
                "peakMemoryMb": None,
                "runsMs": [],
            }

    times: list[float] = []
    peaks: list[float] = []
    codes: list[int] = []
    errors: list[str] = []
    for _ in range(runs):
        result = run_once(case["command"], cwd, timeout)
        if result.ok:
            times.append(result.elapsed_ms)
            if result.peak_mb is not None:
                peaks.append(result.peak_mb)
            codes.append(result.code)
        else:
            errors.append(result.error or "unknown error")

    if not times:
        return {
            **case,
            "ok": False,
            "error": "; ".join(errors) or "no successful runs",
            "medianMs": None,
            "peakMemoryMb": None,
            "runsMs": [],
        }

    return {
        **case,
        "ok": True,
        "medianMs": round(statistics.median(times), 2),
        "minMs": round(min(times), 2),
        "maxMs": round(max(times), 2),
        "runsMs": [round(value, 2) for value in times],
        "peakMemoryMb": round(max(peaks), 2) if peaks else None,
        "exitCode": codes[-1] if codes else None,
        "errors": errors,
    }

def output_bytes_extra(result: CaptureResult) -> dict[str, Any]:
    return {"outputBytes": len(result.stdout)}

def measure_feature_cases(
    cases: Sequence[dict[str, Any]],
    cwd: Path,
    runs: int,
    timeout: int,
    extract: Callable[[CaptureResult], dict[str, Any]] | None = output_bytes_extra,
) -> list[dict[str, Any]]:
    return [
        benchmark_feature_case(
            case,
            cwd,
            runs,
            timeout,
            warmups=1,
            extract=extract,
        )
        for case in cases
    ]
