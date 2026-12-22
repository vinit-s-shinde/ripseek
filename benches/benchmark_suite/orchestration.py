"""Top-level benchmark orchestration across all suites."""

from __future__ import annotations

from pathlib import Path
from typing import Any

from .common import utc_now
from .core_cases import map_cases, read_cases, search_cases, startup_cases
from .corpus import (
    clean_corpus_state,
    delta_read_targets,
    first_source_path,
)
from .environment import environment_info
from .runner import benchmark_case, measure_feature_cases
from .suites.analysis import build_impact_cases, build_pack_cases
from .suites.delta import benchmark_delta_reads
from .suites.edit import benchmark_edit_undo
from .suites.index import (
    benchmark_index_suite,
    build_index_summary,
    capture_fanout_baseline,
    capture_fanout_stress,
)
from .suites.indexed import build_indexed_cases
from .suites.mcp import benchmark_mcp_suite

def run_benchmarks(
    binary: Path,
    corpus_root: Path,
    corpus: dict[str, Any],
    runs: int,
    startup_runs: int,
    timeout: int,
    fanout_baseline_binary: Path | None = None,
) -> dict[str, Any]:
    environment = environment_info(binary)
    clean_corpus_state(corpus_root)

    # Core mixed-heavy-v1 baseline rows are measured while .ripseek is absent.
    startup = [
        benchmark_case(case, corpus_root, startup_runs, timeout)
        for case in startup_cases(binary)
    ]
    search = [
        benchmark_case(case, corpus_root, runs, timeout)
        for case in search_cases(binary)
    ]
    map_results = [
        benchmark_case(case, corpus_root, runs, timeout)
        for case in map_cases(binary)
    ]
    read_results = [
        benchmark_case(case, corpus_root, runs, timeout)
        for case in read_cases(binary, corpus["readTargets"])
    ]

    rust_file = first_source_path(corpus_root, corpus, "rust")
    typescript_file = first_source_path(corpus_root, corpus, "typescript")
    delta_targets = delta_read_targets(corpus)

    unindexed_feature_cases, indexed_feature_cases = build_indexed_cases(binary)
    unindexed_feature_rows = measure_feature_cases(
        unindexed_feature_cases, corpus_root, runs, timeout
    )

    fanout_before: dict[str, Any] | None = None
    fanout_stress: dict[str, Any] | None = None
    if fanout_baseline_binary is not None:
        fanout_before = capture_fanout_baseline(
            fanout_baseline_binary, corpus_root, timeout
        )
        fanout_stress = capture_fanout_stress(
            fanout_baseline_binary, binary, timeout
        )

    index_rows, captured_index = benchmark_index_suite(
        binary, corpus_root, runs, timeout
    )
    indexed_feature_rows = measure_feature_cases(
        indexed_feature_cases, corpus_root, runs, timeout
    )
    indexed_rows = unindexed_feature_rows + indexed_feature_rows

    impact_rows = measure_feature_cases(
        build_impact_cases(binary, rust_file, typescript_file),
        corpus_root,
        runs,
        timeout,
    )
    pack_rows = measure_feature_cases(
        build_pack_cases(binary), corpus_root, runs, timeout
    )
    delta_rows, delta_summary = benchmark_delta_reads(
        binary, corpus_root, delta_targets, runs, timeout
    )
    edit_rows, edit_summary = benchmark_edit_undo(
        binary, corpus_root, corpus, runs, timeout
    )
    mcp_rows, mcp_summary = benchmark_mcp_suite(
        binary,
        corpus_root,
        rust_file,
        delta_targets,
        runs,
        startup_runs,
        timeout,
    )
    index_summary = build_index_summary(
        corpus_root, environment, captured_index, fanout_before, fanout_stress
    )

    corpus_public = {
        key: value
        for key, value in corpus.items()
        if key not in {"sourceFilesList", "readTargets"}
    }
    return {
        "schemaVersion": 1,
        "os": environment["os"],
        "label": {"windows": "Windows", "macos": "macOS", "linux": "Linux"}[environment["os"]],
        "runner": environment["runner"],
        "environment": environment,
        "corpus": corpus_public,
        "startup": startup,
        "search": search,
        "map": map_results,
        "read": read_results,
        "index": index_rows,
        "indexed": indexed_rows,
        "impact": impact_rows,
        "pack": pack_rows,
        "delta": delta_rows,
        "edit": edit_rows,
        "mcp": mcp_rows,
        "indexSummary": index_summary,
        "deltaSummary": delta_summary,
        "editSummary": edit_summary,
        "mcpSummary": mcp_summary,
        "runs": runs,
        "startupRuns": startup_runs,
        "generatedAt": utc_now(),
    }
