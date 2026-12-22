"""Temporary-copy edit and undo safety benchmarks."""

from __future__ import annotations

import json
import shutil
import tempfile
from pathlib import Path
from typing import Any

from ..corpus import source_paths_for_language
from ..models import CaptureResult
from ..process import (
    capture_failure_message,
    failed_row,
    finalize_timed_row,
    run_capture_once,
)

def benchmark_edit_undo(
    binary: Path,
    corpus_root: Path,
    corpus: dict[str, Any],
    runs: int,
    timeout: int,
) -> tuple[list[dict[str, Any]], dict[str, Any]]:
    rust_paths = source_paths_for_language(corpus_root, corpus, "rust")[:3]
    if not rust_paths:
        raise RuntimeError("no Rust source files available for edit benchmark")

    edit_case = {
        "id": "rs_edit",
        "tool": "ripseek",
        "mode": f"edit --stdin ({len(rust_paths)} files, checkpoint)",
        "command": [str(binary), "edit", "--stdin"],
        "commandLabel": f"edit --stdin <{len(rust_paths)} operations>",
        "family": "edit",
        "baseline": True,
        "note": "Validated atomic edits in a temporary workspace copy; creates an undo checkpoint.",
    }
    undo_case = {
        "id": "rs_undo",
        "tool": "ripseek",
        "mode": "undo (restore latest checkpoint)",
        "command": [str(binary), "undo"],
        "commandLabel": "undo",
        "family": "edit",
        "baseline": False,
        "compareTo": "rs_edit",
        "note": "Restores the checkpoint created by the edit row; files are verified byte-for-byte.",
    }

    originals: dict[str, bytes] = {}
    operations: list[dict[str, str]] = []
    for relative in rust_paths:
        data = (corpus_root / relative).read_bytes()
        originals[relative] = data
        text = data.decode("utf-8")
        lines = text.splitlines()
        line = next(
            (item for item in lines if item.startswith("pub const SERVICE_ID_")),
            None,
        )
        if line is None:
            line = next((item for item in lines if item.strip().startswith("pub const ")), None)
        if line is None:
            raise RuntimeError(f"could not find a unique constant line in {relative}")
        operations.append(
            {
                "file": relative,
                "search": line,
                "replace": f"{line} // benchmark edit",
            }
        )

    edit_payload = json.dumps(operations).encode("utf-8")

    with tempfile.TemporaryDirectory(prefix="ripseek-bench-edit-") as temp_dir:
        workspace = Path(temp_dir)

        def reset_workspace() -> None:
            state = workspace / ".ripseek"
            if state.exists():
                shutil.rmtree(state, ignore_errors=True)
            for relative, data in originals.items():
                target = workspace / relative
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(data)

        def checkpoint_stats() -> tuple[int, int, int]:
            undo_root = workspace / ".ripseek" / "undo"
            if not undo_root.exists():
                return 0, 0, 0
            directories = [path for path in undo_root.iterdir() if path.is_dir()]
            files = [path for path in undo_root.rglob("*") if path.is_file()]
            total_bytes = sum(path.stat().st_size for path in files)
            return len(directories), len(files), total_bytes

        def restored() -> bool:
            return all(
                (workspace / relative).read_bytes() == data
                for relative, data in originals.items()
            )

        edit_command = edit_case["command"]
        undo_command = undo_case["command"]

        def run_cycle() -> tuple[tuple[CaptureResult, CaptureResult, int, int, int] | None, str | None]:
            reset_workspace()
            edit_result = run_capture_once(
                edit_command, workspace, timeout, stdin_bytes=edit_payload
            )
            if not edit_result.ok or edit_result.code != 0:
                return None, capture_failure_message(edit_result, 0)
            dirs, files_count, checkpoint_bytes = checkpoint_stats()
            if dirs == 0 or files_count == 0:
                return None, "edit did not create an undo checkpoint directory"
            undo_result = run_capture_once(undo_command, workspace, timeout)
            if not undo_result.ok or undo_result.code != 0:
                return None, capture_failure_message(undo_result, 0)
            if not restored():
                return None, "undo did not restore the original file bytes"
            return (edit_result, undo_result, dirs, files_count, checkpoint_bytes), None

        warm_cycle, warm_error = run_cycle()
        if warm_cycle is None:
            message = warm_error or "edit/undo warmup failed"
            summary = {
                "filesEdited": len(rust_paths),
                "filePaths": rust_paths,
                "workspace": "temporary copy (corpus untouched)",
                "verifiedRestore": False,
                "error": message,
            }
            return [failed_row(edit_case, message), failed_row(undo_case, message)], summary

        edit_times: list[float] = []
        undo_times: list[float] = []
        edit_peaks: list[float] = []
        undo_peaks: list[float] = []
        edit_codes: list[int] = []
        undo_codes: list[int] = []
        edit_errors: list[str] = []
        undo_errors: list[str] = []
        last_cycle = warm_cycle

        for _ in range(runs):
            cycle, error = run_cycle()
            if cycle is None:
                message = error or "edit/undo cycle failed"
                edit_errors.append(message)
                undo_errors.append(message)
                continue
            edit_result, undo_result, dirs, files_count, checkpoint_bytes = cycle
            last_cycle = cycle
            edit_times.append(edit_result.elapsed_ms)
            undo_times.append(undo_result.elapsed_ms)
            if edit_result.peak_mb is not None:
                edit_peaks.append(edit_result.peak_mb)
            if undo_result.peak_mb is not None:
                undo_peaks.append(undo_result.peak_mb)
            edit_codes.append(edit_result.code)
            undo_codes.append(undo_result.code)

        _, _, dirs, files_count, checkpoint_bytes = last_cycle
        shared = {
            "filesEdited": len(rust_paths),
            "checkpointDirs": dirs,
            "checkpointFiles": files_count,
            "checkpointBytes": checkpoint_bytes,
            "restoredVerified": bool(edit_times and undo_times),
        }
        rows = [
            finalize_timed_row(
                edit_case, edit_times, edit_peaks, edit_codes, edit_errors, dict(shared)
            ),
            finalize_timed_row(
                undo_case, undo_times, undo_peaks, undo_codes, undo_errors, dict(shared)
            ),
        ]
        summary = {
            "filesEdited": len(rust_paths),
            "filePaths": rust_paths,
            "workspace": "temporary copy (corpus untouched)",
            "checkpointDirs": dirs,
            "checkpointFiles": files_count,
            "checkpointBytes": checkpoint_bytes,
            "verifiedRestore": bool(edit_times and undo_times),
        }
        return rows, summary
