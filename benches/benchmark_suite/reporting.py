"""Summarizing benchmark results and rendering Markdown reports."""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any, Sequence

from .common import utc_now
from .constants import FANOUT_CAP, LANGUAGE_ORDER, OS_ORDER, PACK_QUERY

def default_corpus() -> dict[str, Any]:
    return {
        "name": "mixed-heavy-v1",
        "sourceFiles": 601,
        "sourceLines": 1372000,
        "configFiles": 200,
        "ignoredFiles": 1100,
        "largeFiles": 4,
        "binaryFiles": 20,
        "totalFiles": 1925,
        "totalBytes": 100 * 1024 * 1024,
        "maxDepth": 20,
        "lineRange": "500–5,000",
        "largeFileSize": "5 MB",
        "languages": {
            "rust": {"files": 120, "lines": 274000, "bytes": 11 * 1024 * 1024},
            "java": {"files": 120, "lines": 274000, "bytes": 11 * 1024 * 1024},
            "python": {"files": 120, "lines": 274000, "bytes": 11 * 1024 * 1024},
            "typescript": {"files": 121, "lines": 274500, "bytes": 11 * 1024 * 1024},
            "javascript": {"files": 120, "lines": 274000, "bytes": 11 * 1024 * 1024},
        },
    }


def load_legacy() -> dict[str, Any] | None:
    candidates = [
        Path(__file__).resolve().parent.parent / "legacy-benchmarks.json",
        Path.cwd() / "benches" / "legacy-benchmarks.json",
    ]
    for candidate in candidates:
        if candidate.exists():
            try:
                return json.loads(candidate.read_text(encoding="utf-8"))
            except (OSError, json.JSONDecodeError):
                return None
    return None


def summarize(
    results: Sequence[dict[str, Any]],
    legacy: dict[str, Any] | None = None,
    include_pending: bool = True,
) -> dict[str, Any]:
    by_os: dict[str, dict[str, Any]] = {}
    for result in results:
        current = by_os.get(result["os"])
        if current is None or result.get("generatedAt", "") >= current.get("generatedAt", ""):
            by_os[result["os"]] = result

    environments: list[dict[str, Any]] = []
    for os_name in OS_ORDER:
        result = by_os.get(os_name)
        if result is None:
            if not include_pending:
                continue
            environments.append(
                {
                    "os": os_name,
                    "label": {"windows": "Windows", "macos": "macOS", "linux": "Linux"}[os_name],
                    "runner": {
                        "windows": "windows-latest",
                        "macos": "macos-latest",
                        "linux": "ubuntu-latest",
                    }[os_name],
                    "status": "pending",
                }
            )
        else:
            measured = {**result, "status": "measured"}
            for key in ("startup", "search", "map", "read"):
                rows = [dict(row) for row in measured.get(key, [])]
                for row in rows:
                    row["relative"] = relative_label(row, rows)
                measured[key] = rows
            for key in ("index", "indexed", "impact", "pack", "delta", "edit", "mcp"):
                if key not in measured:
                    continue
                rows = [dict(row) for row in measured.get(key, [])]
                for row in rows:
                    row["relative"] = relative_label(row, rows)
                measured[key] = rows
            environments.append(measured)

    measured = [env for env in environments if env["status"] == "measured"]
    corpus = measured[0]["corpus"] if measured else default_corpus()
    return {
        "schemaVersion": 1,
        "generatedAt": utc_now(),
        "corpus": corpus,
        "environments": environments,
        "legacy": legacy,
    }


def fmt_ms(value: float | None) -> str:
    if value is None:
        return "—"
    return f"{value:,.2f} ms"


def fmt_mb(value: float | None) -> str:
    if value is None:
        return "—"
    return f"{value:,.1f} MB"


def fmt_count(value: Any) -> str:
    if value is None:
        return "—"
    try:
        return f"{int(value):,}"
    except (TypeError, ValueError):
        return "—"


def fmt_bytes(value: Any) -> str:
    if value is None:
        return "—"
    try:
        numeric = float(value)
    except (TypeError, ValueError):
        return "—"
    if numeric >= 1024 * 1024:
        return f"{numeric / (1024 * 1024):,.2f} MB"
    if numeric >= 1024:
        return f"{numeric / 1024:,.1f} KB"
    return f"{numeric:,.0f} B"


def fmt_pct_change(value: float | None) -> str:
    if value is None:
        return "—"
    if value > 0:
        return f"-{value:,.1f}%"
    if value < 0:
        return f"+{abs(value):,.1f}%"
    return "0.0%"


def row_by_id(rows: Sequence[dict[str, Any]], row_id: str | None) -> dict[str, Any] | None:
    if not row_id:
        return None
    for row in rows:
        if row.get("id") == row_id:
            return row
    return None


def relative_label(row: dict[str, Any], rows: Sequence[dict[str, Any]]) -> str:
    target_id = row.get("compareTo")
    if not target_id and not row.get("baseline"):
        for candidate in rows:
            if candidate.get("baseline") and candidate.get("family") == row.get("family"):
                target_id = candidate.get("id")
                break
    if not target_id:
        return "baseline"
    target = row_by_id(rows, target_id)
    if not target or target.get("medianMs") is None or row.get("medianMs") is None:
        return "—"
    if row["medianMs"] <= 0:
        return "—"
    ratio = target["medianMs"] / row["medianMs"]
    if ratio >= 1:
        return f"{ratio:,.1f}× faster"
    return f"{1 / ratio:,.1f}× slower"


def command_label(row: dict[str, Any]) -> str:
    command = row.get("commandLabel")
    if command:
        return str(command)
    raw = row.get("command")
    if isinstance(raw, (list, tuple)):
        return " ".join(str(part) for part in raw)
    return str(raw or "")


def render_rows(rows: Sequence[dict[str, Any]], include_command: bool = False) -> list[str]:
    headers = ["Tool", "Mode", "Median", "Relative", "Peak memory"]
    if include_command:
        headers.insert(2, "Command")
    separator = ["---"] * len(headers)
    for index in range(len(headers) - 3, len(headers)):
        separator[index] = "---:"
    lines = [
        "| " + " | ".join(headers) + " |",
        "| " + " | ".join(separator) + " |",
    ]
    for row in rows:
        tool = f"**{row['tool']}**" if row.get("tool") == "ripseek" else row.get("tool", "?")
        mode = f"`{row.get('mode', '')}`"
        values = [tool, mode]
        if include_command:
            values.append(f"`{command_label(row)}`")
        values.extend(
            [
                fmt_ms(row.get("medianMs")),
                row.get("relative") or relative_label(row, rows),
                fmt_mb(row.get("peakMemoryMb")),
            ]
        )
        lines.append("| " + " | ".join(values) + " |")
    return lines


def render_environment(env: dict[str, Any]) -> list[str]:
    label = env.get("label", env.get("os", "?"))
    runner = env.get("runner", "unknown runner")
    if env.get("status") != "measured":
        return [
            f"## {label} (`{runner}`)",
            "",
            "Pending the first mixed-corpus workflow run. The workflow benchmarks this operating system on every run and uploads the JSON result.",
            "",
        ]

    environment = env.get("environment", {})
    lines = [
        f"## {label} (`{runner}`)",
        "",
        f"- **CPU:** {environment.get('cpu', 'unknown')} ({environment.get('cpuCount', '?')} logical cores)",
        f"- **Toolchain:** {environment.get('rustc', 'unknown')} · {environment.get('ripseek', 'ripseek')}",
        f"- **Measured:** {env.get('generatedAt', 'unknown')}",
        "",
        "### Startup and memory",
        "",
        "Ten warm runs of `ripseek --version` versus the host shell or `grep --version`. Median wall-clock time; peak memory is the OS-reported peak working set (Windows) or maximum RSS (Unix).",
        "",
    ]
    lines.extend(render_rows(env.get("startup", [])))
    lines.extend(["", "### Search", ""])
    lines.extend(render_rows(env.get("search", [])))
    lines.extend(
        [
            "",
            "> `ripseek` rows respect `.gitignore` unless `--no-ignore` is shown. The OS built-ins are not ignore-aware, so their timings include `node_modules/`, `target/`, and `dist/`. Agent mode (`-a`) stops after the default 100-result cap, so compare it with the full count row as a different workload.",
            "",
            "### Map",
            "",
        ]
    )
    lines.extend(render_rows(env.get("map", [])))
    lines.extend(
        [
            "",
            "> `map` output is capped at 300 lines/symbols. The line-oriented baselines find definitions but do not parse an AST, strip bodies, or emit signatures.",
            "",
            "### Read",
            "",
        ]
    )
    lines.extend(render_rows(env.get("read", [])))
    lines.extend(
        [
            "",
            "> `read` targets are multiple files and inclusive 1-indexed slices. The OS baselines use one shell process and one reader invocation per file.",
            "",
        ]
    )

    if env.get("index"):
        lines.extend(
            [
                "### Indexing and reuse",
                "",
                "Cold full build (`index --rebuild`), incremental reuse (`index`), stats inspection, and freshness checking on the same corpus. Sidecars live under `.ripseek/`.",
                "",
            ]
        )
        lines.extend(render_rows(env.get("index", [])))
        summary = env.get("indexSummary")
        if isinstance(summary, dict):
            lines.extend(
                [
                    "",
                    "| Index metric | Value |",
                    "| --- | ---: |",
                    f"| Indexed files | {fmt_count(summary.get('files'))} |",
                    f"| Symbols | {fmt_count(summary.get('symbols'))} |",
                    f"| Imports | {fmt_count(summary.get('imports'))} |",
                    f"| Raw calls | {fmt_count(summary.get('rawCalls'))} |",
                    f"| Stored call-graph edges | {fmt_count(summary.get('edges'))} |",
                    f"| `index.bin` size | {fmt_bytes(summary.get('indexSizeBytes'))} ({fmt_count(summary.get('indexSizeBytes'))} bytes) |",
                ]
            )
            for item in summary.get("sidecars", []):
                if not isinstance(item, dict) or item.get("name") == "index.bin":
                    continue
                lines.append(
                    f"| `{item.get('name')}` sidecar | {fmt_bytes(item.get('bytes'))} ({fmt_count(item.get('bytes'))} bytes) |"
                )
            fanout = summary.get("fanout")
            if isinstance(fanout, dict):
                before = (
                    fanout.get("before")
                    if isinstance(fanout.get("before"), dict)
                    else {}
                )
                after = (
                    fanout.get("after")
                    if isinstance(fanout.get("after"), dict)
                    else {}
                )
                lines.extend(
                    [
                        "",
                        f"#### Cross-file edge fanout cap (`MAX_CROSS_FILE_FANOUT = {fanout.get('cap', FANOUT_CAP)}`)",
                        "",
                        "| Metric | Before cap | After cap | Change |",
                        "| --- | ---: | ---: | ---: |",
                        f"| Call-graph edges | {fmt_count(before.get('edges'))} | {fmt_count(after.get('edges'))} | {fmt_pct_change(fanout.get('edgeReductionPct'))} |",
                        f"| `index.bin` size | {fmt_bytes(before.get('indexSizeBytes'))} | {fmt_bytes(after.get('indexSizeBytes'))} | {fmt_pct_change(fanout.get('sizeReductionPct'))} |",
                        "",
                    ]
                )
                before_version = before.get("version") if before else None
                after_version = after.get("version") if after else None
                if before and before_version and not before.get("error"):
                    lines.append(
                        f"> Before: `{before_version}`; after: `{after_version or 'current binary'}`. Negative percentages are reductions."
                    )
                if fanout.get("note"):
                    lines.append(f"> {fanout['note']}")
                lines.append("")
                stress = fanout.get("stress")
                if isinstance(stress, dict):
                    if stress.get("error"):
                        lines.extend(
                            [
                                f"> High-fanout stress check failed: {stress['error']}",
                                "",
                            ]
                        )
                    else:
                        stress_before = (
                            stress.get("before")
                            if isinstance(stress.get("before"), dict)
                            else {}
                        )
                        stress_after = (
                            stress.get("after")
                            if isinstance(stress.get("after"), dict)
                            else {}
                        )
                        lines.extend(
                            [
                                "#### High-fanout stress check",
                                "",
                                f"Deterministic micro-corpus: {fmt_count(stress.get('definitions'))} Rust files each define `shared_target()`, and one caller invokes it without importing any of them.",
                                "",
                                "| Metric | Before cap | After cap | Change |",
                                "| --- | ---: | ---: | ---: |",
                                f"| Call-graph edges | {fmt_count(stress_before.get('edges'))} | {fmt_count(stress_after.get('edges'))} | {fmt_pct_change(stress.get('edgeReductionPct'))} |",
                                f"| `index.bin` size | {fmt_bytes(stress_before.get('indexSizeBytes'))} | {fmt_bytes(stress_after.get('indexSizeBytes'))} | {fmt_pct_change(stress.get('sizeReductionPct'))} |",
                                "",
                            ]
                        )
                        if stress.get("note"):
                            lines.append(f"> {stress['note']}")
                        lines.append("")

    if env.get("indexed"):
        lines.extend(
            [
                "### Indexed vs unindexed",
                "",
                "Unindexed rows are measured with `.ripseek/index.bin` absent; indexed rows reuse the fresh index built above. Search `--shape` and `--dedup` use multiple paths (`src/rust`, `src/java`).",
                "",
            ]
        )
        lines.extend(render_rows(env.get("indexed", [])))

    if env.get("impact"):
        lines.extend(
            [
                "",
                "### Impact",
                "",
                "Blast-radius diffusion on representative Rust and TypeScript symbols at `--depth 2` and the default depth (4).",
                "",
            ]
        )
        lines.extend(render_rows(env.get("impact", [])))

    if env.get("pack"):
        lines.extend(
            [
                "",
                "### Pack",
                "",
                f"Token-budgeted context packing for query `{PACK_QUERY}` at 400, 1,500, and 4,000 token budgets.",
                "",
            ]
        )
        lines.extend(render_rows(env.get("pack", [])))

    if env.get("delta"):
        lines.extend(
            [
                "",
                "### Delta reads",
                "",
                "First read vs. unchanged `@<hash>` stub in the same session; session state is reset before each first-read iteration.",
                "",
            ]
        )
        lines.extend(render_rows(env.get("delta", [])))
        summary = env.get("deltaSummary")
        if isinstance(summary, dict):
            lines.extend(
                [
                    "",
                    "| Read mode | First read | Unchanged stub | Bytes saved | Tokens saved (est.) | Stub hashes |",
                    "| --- | ---: | ---: | ---: | ---: | --- |",
                ]
            )
            for key, label in (("session", "`--session`"), ("delta", "`--delta`")):
                variant = summary.get(key)
                if not isinstance(variant, dict):
                    continue
                hashes = variant.get("stubHashes") or []
                hash_text = ", ".join(f"`@{item}`" for item in hashes[:2])
                if len(hashes) > 2:
                    hash_text += f" (+{len(hashes) - 2} more)"
                if not hash_text:
                    hash_text = "—"
                saved_pct = float(variant.get("bytesSavedPct") or 0.0)
                lines.append(
                    f"| {label} | {fmt_bytes(variant.get('firstBytes'))} | {fmt_bytes(variant.get('stubBytes'))} | "
                    f"{fmt_bytes(variant.get('bytesSaved'))} ({saved_pct:.1f}%) | "
                    f"{fmt_count(variant.get('tokensSavedEst'))} | {hash_text} |"
                )
            lines.extend(
                [
                    "",
                    f"> Delta targets: {summary.get('targetCount', 0)} files (one per language). Token counts are approximate: `{summary.get('tokensEstimate', 'UTF-8 characters // 4')}` from decoded stdout.",
                    "",
                ]
            )

    if env.get("edit"):
        lines.extend(
            [
                "### Edit and undo safety",
                "",
                "`edit --stdin` and `undo` run against a temporary copy of three Rust files; the corpus is never modified and restored bytes are verified.",
                "",
            ]
        )
        lines.extend(render_rows(env.get("edit", [])))
        summary = env.get("editSummary")
        if isinstance(summary, dict):
            verified = "yes" if summary.get("verifiedRestore") else "no"
            lines.extend(
                [
                    "",
                    f"- **Edited files:** {summary.get('filesEdited', 0)} · **checkpoint artifacts:** {summary.get('checkpointFiles', 0)} files, {fmt_bytes(summary.get('checkpointBytes'))} · **restore verified:** {verified}",
                    "",
                ]
            )

    if env.get("mcp"):
        lines.extend(
            [
                "### Warm MCP (`serve --mcp`)",
                "",
                "MCP runs use newline-delimited JSON-RPC over stdio (`initialize` with protocol `2025-06-18`, then `tools/call`). First-call rows spawn a fresh server per run and include spawn + initialize + call; warm rows reuse one initialized server and measure call-only latency.",
                "",
            ]
        )
        lines.extend(render_rows(env.get("mcp", [])))
        lines.extend(
            [
                "",
                "> MCP first-call latency includes process spawn and initialize and is directly comparable to fresh CLI rows. Warm MCP latency excludes spawn/initialize. For `read --session`, warm MCP calls return only unchanged `@<hash>` stubs, so compare them with the CLI unchanged-stub row, not the fresh full read.",
                "",
            ]
        )
    return lines


def render_markdown(summary: dict[str, Any]) -> str:
    corpus = summary.get("corpus", default_corpus())
    languages = corpus.get("languages", {})
    total_mb = corpus.get("totalBytes", 0) / (1024 * 1024)
    source_lines = corpus.get("sourceLines", 0)
    lines = [
        "# ripseek Benchmarks",
        "",
        "Cross-platform, end-to-end benchmarks generated by [`benches/benchmark.py`](benches/benchmark.py) locally and on GitHub Actions runners. The same JSON summary drives this file and the [benchmarks page](site/src/pages/benchmarks/index.astro).",
        "",
        f"**Generated:** {summary.get('generatedAt', 'unknown')} · **Corpus:** `{corpus.get('name', 'mixed-heavy-v1')}`",
        "",
        "## Test corpus",
        "",
        "| Metric | Value |",
        "| --- | ---: |",
        f"| Source files | {corpus.get('sourceFiles', 0):,} |",
        f"| Source lines | {source_lines:,} |",
        f"| Config files (50 lines each) | {corpus.get('configFiles', 0):,} |",
        f"| Ignored dependency files | {corpus.get('ignoredFiles', 0):,} |",
        f"| Large generated/minified files | {corpus.get('largeFiles', 0):,} × {corpus.get('largeFileSize', '5 MB')} |",
        f"| Binary blobs | {corpus.get('binaryFiles', 0):,} |",
        f"| Total files | {corpus.get('totalFiles', 0):,} |",
        f"| Total size | {total_mb:,.1f} MB |",
        f"| Maximum directory depth | {corpus.get('maxDepth', 0)} |",
        "",
        "| Language | Files | Lines |",
        "| --- | ---: | ---: |",
    ]
    display_names = {
        "rust": "Rust",
        "java": "Java",
        "python": "Python",
        "typescript": "TypeScript",
        "javascript": "JavaScript",
    }
    for language in LANGUAGE_ORDER:
        stats = languages.get(language, {})
        lines.append(
            f"| {display_names.get(language, language)} | {stats.get('files', 0):,} | {stats.get('lines', 0):,} |"
        )
    lines.extend(
        [
            "",
            "The corpus mixes 50-line TOML/YAML/JSON configs, 500–5,000-line Rust/Java/Python/TypeScript/JavaScript sources, 5 MB minified and generated files, deep directory nesting, `.gitignore`d `node_modules/`, `target/`, and `dist/` trees, and binary `.dat` blobs. Ignored files contain the search token, so an ignore-aware tool must skip them to get the correct result.",
            "",
            "## Methodology",
            "",
            "- **Warm startup:** one warm-up run, then ten runs; the median wall-clock time is reported.",
            "- **Search, map, read:** one warm-up run, then the configured number of runs (default three); the median is reported.",
            "- **Peak memory:** `PeakWorkingSetSize` on Windows and `ru_maxrss` from `wait4` on macOS/Linux. Values are per measured process; shell baselines include the shell process.",
            "- **End-to-end commands:** every row includes process startup, traversal, matching, and output formatting. Output is discarded to `/dev/null` (or `NUL`) so the comparison is not dominated by terminal rendering.",
            "- **OS built-ins are not ignore-aware:** `findstr`, PowerShell `Select-String`, and `grep -r` scan `node_modules/`, `target/`, and `dist/` too. The `ripseek --no-ignore` row shows the same file set for a like-for-like throughput comparison.",
            "- **`-a` is an early-exit mode:** it stops at 100 results by default, so its time is not directly comparable to a full-corpus count.",
            "- **Index state is isolated:** the harness removes the corpus `.ripseek/` directory before the core baseline and before the cold `index --rebuild` rows. Unindexed feature rows run with `index.bin` absent; indexed rows and `impact`/`pack` run against a fresh index. Sidecar sizes (`index.bin`, `index.stamp`, `index.meta`) are measured after the index rows.",
            "- **Fanout before/after:** pass `--fanout-baseline-binary <path>` pointing at a binary built before commit `b4462bf` (for example `v1.1.0`) to measure the pre-`MAX_CROSS_FILE_FANOUT = 32` edge count and `index.bin` size on the same corpus.",
            "- **Delta reads and edit safety:** delta read bytes come from UTF-8 stdout; token savings are approximate (`UTF-8 characters // 4`). Session state is reset before each first-read run. `edit` and `undo` run on a temporary copy of three Rust files and verify restored bytes, so the corpus is never modified.",
            "- **Warm MCP:** the MCP transport is newline-delimited JSON-RPC over stdio, not `Content-Length` framing. `initialize` uses protocol `2025-06-18` followed by `notifications/initialized`. First-call rows spawn a fresh server per run and include spawn + initialize + call + shutdown; warm rows reuse one initialized server after a discarded warmup call and time `tools/call` only. Warm `read --session` calls return unchanged `@<hash>` stubs and are compared with the CLI unchanged-stub row.",
            "- **Runners vary:** hardware and runner load change between machines; GitHub-hosted runners also share hosts. Treat small differences as noise and compare orders of magnitude, not single-digit percentages.",
            "",
        ]
    )

    for env in summary.get("environments", []):
        lines.extend(render_environment(env))

    legacy = summary.get("legacy")
    if legacy:
        lines.extend(
            [
                "## Previous published run",
                "",
                f"{legacy.get('label', 'Previous benchmark run')} — kept for historical comparison. These numbers use a different corpus and are **not** comparable with the mixed-corpus tables above.",
                "",
            ]
        )
        if legacy.get("runUrl"):
            lines.append(f"Run: {legacy['runUrl']}")
            lines.append("")
        for env in legacy.get("environments", []):
            lines.append(f"### {env.get('label', env.get('os', '?'))}")
            lines.append("")
            lines.append("| Tool | Mode | Time | Comparison |")
            lines.append("| --- | --- | ---: | --- |")
            for row in env.get("rows", []):
                lines.append(
                    f"| {row.get('tool', '?')} | `{row.get('mode', '')}` | {row.get('time', '—')} | {row.get('comparison', '—')} |"
                )
            lines.append("")

    lines.extend(
        [
            "## Reproduce locally",
            "",
            "```bash",
            "# Build the release binary",
            "cargo build --release",
            "",
            "# Full run (Windows, macOS, or Linux)",
            "python3 benches/benchmark.py run --binary target/release/ripseek",
            "",
            "# Quick smoke run while editing the harness",
            "python3 benches/benchmark.py run --binary target/release/ripseek --quick",
            "",
            "# Merge per-OS results and regenerate BENCHMARKS.md + site data",
            "python3 benches/benchmark.py merge --input-dir bench-results",
            "```",
            "",
            "On Windows, use `python` if `python3` is not on `PATH`. The GitHub Actions workflow runs the same commands on `windows-latest`, `macos-latest`, and `ubuntu-latest`, then uploads each OS result as an artifact.",
            "",
            "## Data files",
            "",
            "- `bench-results/<os>.json` — raw per-OS measurements (workflow artifact).",
            "- `site/src/data/benchmarks.json` — merged summary consumed by the documentation site.",
            "- `BENCHMARKS.md` — this report, rendered from the same summary.",
            "",
        ]
    )
    return "\n".join(lines)
