"""Index cold/incremental builds, sidecars, and fanout-cap benchmarks."""

from __future__ import annotations

import tempfile
from pathlib import Path
from typing import Any

from ..common import _int_value, write_text
from ..constants import FANOUT_CAP
from ..corpus import clean_corpus_state
from ..environment import ripseek_version
from ..models import CaptureResult
from ..process import capture_failure_message, parse_json_stdout, run_capture_once
from ..runner import benchmark_feature_case

def build_index_cases(binary: Path) -> list[dict[str, Any]]:
    b = str(binary)
    return [
        {
            "id": "index_rebuild",
            "tool": "ripseek",
            "mode": "index --rebuild (cold full build)",
            "command": [b, "index", "--rebuild", "--json", "."],
            "commandLabel": "index --rebuild --json .",
            "family": "index",
            "baseline": True,
            "note": "Ignores any existing .ripseek/index.bin and rebuilds every file.",
        },
        {
            "id": "index_incremental",
            "tool": "ripseek",
            "mode": "index (incremental reuse)",
            "command": [b, "index", "--json", "."],
            "commandLabel": "index --json .",
            "family": "index",
            "baseline": False,
            "compareTo": "index_rebuild",
            "note": "Fresh index present; expects all files reused and no re-indexing.",
        },
        {
            "id": "index_stats",
            "tool": "ripseek",
            "mode": "index --stats --json",
            "command": [b, "index", "--stats", "--json", "."],
            "commandLabel": "index --stats --json .",
            "family": "index",
            "baseline": False,
            "compareTo": "index_rebuild",
            "note": "Inspects counts, schema version, and size without rebuilding.",
        },
        {
            "id": "index_check",
            "tool": "ripseek",
            "mode": "index --check --json",
            "command": [b, "index", "--check", "--json", "."],
            "commandLabel": "index --check --json .",
            "family": "index",
            "baseline": False,
            "compareTo": "index_rebuild",
            "note": "Freshness check; exits 0 when index.bin, index.stamp, and index.meta are current.",
        },
    ]


def _index_row_extras(payload: dict[str, Any]) -> dict[str, Any]:
    extras: dict[str, Any] = {}
    mapping = {
        "reportedElapsedMs": "elapsed_ms",
        "filesIndexed": "files_indexed",
        "filesReused": "files_reused",
        "filesTotal": "files_total",
        "fullRebuild": "full_rebuild",
        "rebuilt": "rebuilt",
        "files": "files",
        "symbols": "symbols",
        "imports": "imports",
        "rawCalls": "raw_calls",
        "edges": "edges",
        "indexSizeBytes": "index_size",
        "schemaVersion": "schema_version",
        "status": "status",
        "message": "message",
    }
    for key, source in mapping.items():
        if source in payload:
            extras[key] = payload[source]
    return extras


def benchmark_index_suite(
    binary: Path, corpus_root: Path, runs: int, timeout: int
) -> tuple[list[dict[str, Any]], dict[str, dict[str, Any]]]:
    clean_corpus_state(corpus_root)
    cases = build_index_cases(binary)
    rows: list[dict[str, Any]] = []
    captured: dict[str, dict[str, Any]] = {}
    capture_keys = ["rebuild", "incremental", "stats", "check"]
    for key, case in zip(capture_keys, cases):
        captured[key] = {}

        def extract(result: CaptureResult, capture_key: str = key) -> dict[str, Any]:
            payload = parse_json_stdout(result.stdout_text)
            captured[capture_key] = payload
            return _index_row_extras(payload)

        rows.append(
            benchmark_feature_case(
                case,
                corpus_root,
                runs,
                timeout,
                warmups=1,
                extract=extract,
                expected_code=0,
            )
        )
    return rows, captured


def capture_fanout_baseline(
    baseline_binary: Path, corpus_root: Path, timeout: int
) -> dict[str, Any]:
    version = ripseek_version(baseline_binary)
    try:
        clean_corpus_state(corpus_root)
        rebuild = run_capture_once(
            [str(baseline_binary), "index", "--rebuild", "--json", "."],
            corpus_root,
            timeout,
        )
        if not rebuild.ok or rebuild.code != 0:
            return {
                "version": version,
                "error": capture_failure_message(rebuild, 0),
            }
        payload = parse_json_stdout(rebuild.stdout_text)
        stats: dict[str, Any] = {}
        stats_result = run_capture_once(
            [str(baseline_binary), "index", "--stats", "--json", "."],
            corpus_root,
            timeout,
        )
        if stats_result.ok and stats_result.code == 0:
            try:
                stats = parse_json_stdout(stats_result.stdout_text)
            except ValueError:
                stats = {}
        index_bin = corpus_root / ".ripseek" / "index.bin"
        size_bytes = (
            index_bin.stat().st_size
            if index_bin.exists()
            else _int_value(
                payload.get("index_size", stats.get("index_size", 0))
            )
        )
        return {
            "version": version,
            "schemaVersion": _int_value(
                stats.get("schema_version", payload.get("schema_version")), 1
            ),
            "files": _int_value(
                payload.get("files_total", stats.get("files", 0))
            ),
            "symbols": _int_value(payload.get("symbols", stats.get("symbols", 0))),
            "imports": _int_value(payload.get("imports", stats.get("imports", 0))),
            "rawCalls": _int_value(stats.get("raw_calls", payload.get("raw_calls", 0))),
            "edges": _int_value(payload.get("edges", stats.get("edges", 0))),
            "indexSizeBytes": size_bytes,
            "indexSizeMb": round(size_bytes / (1024 * 1024), 2),
        }
    except Exception as error:
        return {"version": version, "error": str(error)}
    finally:
        clean_corpus_state(corpus_root)


def _fanout_snapshot(binary: Path, root: Path, timeout: int) -> dict[str, Any]:
    clean_corpus_state(root)
    result = run_capture_once(
        [str(binary), "index", "--rebuild", "--json", "."], root, timeout
    )
    if not result.ok or result.code != 0:
        raise RuntimeError(capture_failure_message(result, 0))
    payload = parse_json_stdout(result.stdout_text)
    index_bin = root / ".ripseek" / "index.bin"
    size_bytes = (
        index_bin.stat().st_size
        if index_bin.exists()
        else _int_value(payload.get("index_size", 0))
    )
    return {
        "version": ripseek_version(binary),
        "files": _int_value(payload.get("files_total")),
        "symbols": _int_value(payload.get("symbols")),
        "rawCalls": _int_value(payload.get("raw_calls")),
        "edges": _int_value(payload.get("edges")),
        "indexSizeBytes": size_bytes,
        "indexSizeMb": round(size_bytes / (1024 * 1024), 2),
        "elapsedMs": round(result.elapsed_ms, 2),
    }


def capture_fanout_stress(
    baseline_binary: Path,
    current_binary: Path,
    timeout: int,
    definitions: int = 64,
) -> dict[str, Any]:
    """Measure the fanout cap on a tiny deterministic high-fanout corpus."""
    try:
        with tempfile.TemporaryDirectory(prefix="ripseek-bench-fanout-") as temp_dir:
            root = Path(temp_dir)
            src = root / "src"
            src.mkdir(parents=True, exist_ok=True)
            for index in range(definitions):
                write_text(
                    src / f"defs_{index:02d}.rs",
                    f"pub fn shared_target() -> usize {{ {index} }}\n",
                )
            calls = "\n".join(
                f"    let _value_{item} = shared_target();" for item in range(8)
            )
            write_text(src / "caller.rs", f"pub fn caller() {{\n{calls}\n}}\n")

            before = _fanout_snapshot(baseline_binary, root, timeout)
            after = _fanout_snapshot(current_binary, root, timeout)
            clean_corpus_state(root)
            before_edges = _int_value(before.get("edges"))
            before_size = _int_value(before.get("indexSizeBytes"))
            edge_reduction = (
                round((before_edges - after["edges"]) / before_edges * 100.0, 1)
                if before_edges
                else None
            )
            size_reduction = (
                round((before_size - after["indexSizeBytes"]) / before_size * 100.0, 1)
                if before_size
                else None
            )
            return {
                "definitions": definitions,
                "callerCount": 1,
                "before": before,
                "after": after,
                "edgeReductionPct": edge_reduction,
                "sizeReductionPct": size_reduction,
                "note": (
                    f"Deterministic stress corpus: {definitions} Rust files each define "
                    "shared_target(); one caller invokes it without importing any of them. "
                    "A pre-cap binary links every definition; binaries with "
                    f"MAX_CROSS_FILE_FANOUT = {FANOUT_CAP} treat more than {FANOUT_CAP} "
                    "cross-file candidates as ambiguous and link none."
                ),
            }
    except Exception as error:
        return {"definitions": definitions, "error": str(error)}


def build_index_summary(
    corpus_root: Path,
    environment: dict[str, Any],
    captured: dict[str, dict[str, Any]],
    fanout_before: dict[str, Any] | None,
    fanout_stress: dict[str, Any] | None = None,
) -> dict[str, Any]:
    rebuild = captured.get("rebuild") or {}
    stats = captured.get("stats") or {}
    schema_version = _int_value(
        stats.get("schema_version", rebuild.get("schema_version")), 1
    )
    files = _int_value(stats.get("files", rebuild.get("files_total", 0)))
    symbols = _int_value(stats.get("symbols", rebuild.get("symbols", 0)))
    imports = _int_value(stats.get("imports", rebuild.get("imports", 0)))
    raw_calls = _int_value(stats.get("raw_calls", rebuild.get("raw_calls", 0)))
    edges = _int_value(stats.get("edges", rebuild.get("edges", 0)))

    sidecars: list[dict[str, Any]] = []
    for name in ("index.bin", "index.stamp", "index.meta"):
        path = corpus_root / ".ripseek" / name
        exists = path.exists()
        sidecars.append(
            {
                "name": name,
                "bytes": path.stat().st_size if exists else 0,
                "exists": exists,
            }
        )
    index_bin_size = next(
        (item["bytes"] for item in sidecars if item["name"] == "index.bin"),
        _int_value(stats.get("index_size", rebuild.get("index_size", 0))),
    )
    after = {
        "version": environment.get("ripseek", "ripseek"),
        "schemaVersion": schema_version,
        "files": files,
        "symbols": symbols,
        "imports": imports,
        "rawCalls": raw_calls,
        "edges": edges,
        "indexSizeBytes": index_bin_size,
        "indexSizeMb": round(index_bin_size / (1024 * 1024), 2),
    }

    edge_reduction: float | None = None
    size_reduction: float | None = None
    if fanout_before and not fanout_before.get("error"):
        before_edges = _int_value(fanout_before.get("edges", 0))
        before_size = _int_value(fanout_before.get("indexSizeBytes", 0))
        if before_edges > 0:
            edge_reduction = round((before_edges - edges) / before_edges * 100.0, 1)
        if before_size > 0:
            size_reduction = round(
                (before_size - index_bin_size) / before_size * 100.0, 1
            )

    if fanout_before is None:
        fanout_note = (
            "Pass --fanout-baseline-binary <path> (for example a binary built from "
            "tag v1.1.1) to compare index edge count and index.bin size with "
            f"MAX_CROSS_FILE_FANOUT = {FANOUT_CAP} side by side."
        )
    elif fanout_before.get("error"):
        fanout_note = (
            "The supplied --fanout-baseline-binary could not index the corpus: "
            f"{fanout_before['error']}"
        )
    elif edge_reduction == 0.0 and fanout_stress is not None:
        before_version = fanout_before.get("version", "baseline binary")
        fanout_note = (
            f"Baseline rows use {before_version}; current rows use the current "
            f"binary with MAX_CROSS_FILE_FANOUT = {FANOUT_CAP}. Mixed-corpus edge "
            "counts match because the baseline already includes the cap or the "
            "corpus has no cross-file calls to names defined more than "
            f"{FANOUT_CAP} times; the high-fanout stress check below isolates the cap."
        )
    else:
        before_version = fanout_before.get("version", "baseline binary")
        fanout_note = (
            f"Baseline rows use {before_version}; current rows use the current "
            f"binary with MAX_CROSS_FILE_FANOUT = {FANOUT_CAP}."
        )

    return {
        "schemaVersion": schema_version,
        "files": files,
        "symbols": symbols,
        "imports": imports,
        "rawCalls": raw_calls,
        "edges": edges,
        "indexSizeBytes": index_bin_size,
        "indexSizeMb": round(index_bin_size / (1024 * 1024), 2),
        "sidecars": sidecars,
        "fanout": {
            "cap": FANOUT_CAP,
            "before": fanout_before,
            "after": after,
            "edgeReductionPct": edge_reduction,
            "sizeReductionPct": size_reduction,
            "note": fanout_note,
            "stress": fanout_stress,
        },
    }
