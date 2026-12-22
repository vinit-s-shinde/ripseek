"""Session and delta read benchmarks with byte/token savings."""

from __future__ import annotations

import re
from pathlib import Path
from typing import Any, Sequence

from ..common import remove_file
from ..corpus import read_session_path
from ..models import CaptureResult
from ..process import (
    capture_failure_message,
    failed_row,
    finalize_timed_row,
    run_capture_once,
)

def benchmark_delta_reads(
    binary: Path,
    corpus_root: Path,
    targets: Sequence[str],
    runs: int,
    timeout: int,
) -> tuple[list[dict[str, Any]], dict[str, Any]]:
    rows: list[dict[str, Any]] = []
    variants: dict[str, dict[str, Any] | None] = {}
    for label, use_delta in (("session", False), ("delta", True)):
        if use_delta:
            command = [str(binary), "read", "--delta", *targets]
            mode_flag = "--delta"
            session_path = read_session_path(corpus_root, "default")
            family = "delta_delta"
        else:
            session_id = "bench-delta"
            command = [str(binary), "read", "--session", session_id, *targets]
            mode_flag = f"--session {session_id}"
            session_path = read_session_path(corpus_root, session_id)
            family = "delta_session"

        first_id = f"rs_read_{label}_first"
        stub_id = f"rs_read_{label}_unchanged"
        first_case = {
            "id": first_id,
            "tool": "ripseek",
            "mode": f"read {mode_flag} <{len(targets)} targets> (first, full content)",
            "command": command,
            "commandLabel": " ".join(str(part) for part in command),
            "family": family,
            "baseline": True,
            "note": "Fresh session state; full line-numbered output.",
        }
        stub_case = {
            "id": stub_id,
            "tool": "ripseek",
            "mode": f"read {mode_flag} <{len(targets)} targets> (unchanged @hash stub)",
            "command": command,
            "commandLabel": " ".join(str(part) for part in command),
            "family": family,
            "baseline": False,
            "compareTo": first_id,
            "note": "Second and later reads in the same session emit only unchanged @<hash> stubs.",
        }

        def reset_session() -> None:
            remove_file(session_path)

        def attempt_pair() -> tuple[tuple[CaptureResult, CaptureResult] | None, str | None]:
            reset_session()
            first = run_capture_once(command, corpus_root, timeout)
            if not first.ok or first.code != 0:
                return None, capture_failure_message(first, 0)
            second = run_capture_once(command, corpus_root, timeout)
            if not second.ok or second.code != 0:
                return None, capture_failure_message(second, 0)
            second_text = second.stdout_text
            if "unchanged @" not in second_text:
                return None, "second read did not return an unchanged @<hash> stub"
            if first.stdout == second.stdout:
                return None, "unchanged read output matched the first full read"
            return (first, second), None

        warm_pair, warm_error = attempt_pair()
        if warm_pair is None:
            message = warm_error or "delta warmup failed"
            rows.append(failed_row(first_case, message))
            rows.append(failed_row(stub_case, message))
            variants[label] = None
            continue

        first_times: list[float] = []
        stub_times: list[float] = []
        first_peaks: list[float] = []
        stub_peaks: list[float] = []
        first_codes: list[int] = []
        stub_codes: list[int] = []
        first_errors: list[str] = []
        stub_errors: list[str] = []
        last_pair = warm_pair

        for _ in range(runs):
            pair, error = attempt_pair()
            if pair is None:
                message = error or "delta read failed"
                first_errors.append(message)
                stub_errors.append(message)
                continue
            first, second = pair
            last_pair = pair
            first_times.append(first.elapsed_ms)
            stub_times.append(second.elapsed_ms)
            if first.peak_mb is not None:
                first_peaks.append(first.peak_mb)
            if second.peak_mb is not None:
                stub_peaks.append(second.peak_mb)
            first_codes.append(first.code)
            stub_codes.append(second.code)

        first_result, stub_result = last_pair
        first_bytes = len(first_result.stdout)
        stub_bytes = len(stub_result.stdout)
        first_text = first_result.stdout_text
        stub_text = stub_result.stdout_text
        first_tokens = len(first_text) // 4
        stub_tokens = len(stub_text) // 4
        bytes_saved = max(0, first_bytes - stub_bytes)
        bytes_saved_pct = (
            round(bytes_saved / first_bytes * 100.0, 1) if first_bytes else 0.0
        )
        tokens_saved = max(0, first_tokens - stub_tokens)
        hashes = list(dict.fromkeys(re.findall(r"unchanged @([0-9a-fA-F]+)", stub_text)))
        shared = {
            "targetCount": len(targets),
            "firstBytes": first_bytes,
            "stubBytes": stub_bytes,
            "bytesSaved": bytes_saved,
            "bytesSavedPct": bytes_saved_pct,
            "firstTokensEst": first_tokens,
            "stubTokensEst": stub_tokens,
            "tokensSavedEst": tokens_saved,
            "stubHashes": hashes,
        }
        rows.append(
            finalize_timed_row(
                first_case,
                first_times,
                first_peaks,
                first_codes,
                first_errors,
                dict(shared),
            )
        )
        rows.append(
            finalize_timed_row(
                stub_case,
                stub_times,
                stub_peaks,
                stub_codes,
                stub_errors,
                dict(shared),
            )
        )
        variants[label] = shared

    summary = {
        "targetCount": len(targets),
        "targets": list(targets),
        "tokensEstimate": "UTF-8 characters // 4",
        "session": variants.get("session"),
        "delta": variants.get("delta"),
    }
    return rows, summary
