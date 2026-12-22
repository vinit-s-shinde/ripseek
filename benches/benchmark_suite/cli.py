"""Cross-platform benchmark harness for ripseek.

The harness has two modes:

    python benches/benchmark.py run   --binary target/release/ripseek
    python benches/benchmark.py merge --input-dir bench-results

``run`` generates a deterministic mixed-size corpus, measures warm startup,
peak memory, search, ``map``, and ``read`` against the host OS built-ins, and
writes one JSON + Markdown result per operating system.

``merge`` combines the per-OS JSON files into a single summary, renders the
root ``BENCHMARKS.md``, and writes ``site/src/data/benchmarks.json`` so the
documentation site and the Markdown report always describe the same run.

Only the Python standard library is required. The script runs unchanged on
Windows, macOS, and Linux GitHub Actions runners.
"""

from __future__ import annotations

import argparse
import json
import os
import sys
import time
from pathlib import Path
from typing import Any, Sequence

from .common import write_text
from .corpus import generate_corpus
from .environment import host_os, resolve_binary
from .models import CorpusConfig
from .orchestration import run_benchmarks
from .reporting import load_legacy, render_markdown, summarize

def cmd_run(args: argparse.Namespace) -> int:
    binary = resolve_binary(args.binary)
    fanout_baseline_binary = (
        resolve_binary(args.fanout_baseline_binary)
        if args.fanout_baseline_binary
        else None
    )
    config = CorpusConfig.quick_mode() if args.quick else CorpusConfig()
    if args.source_files_per_language:
        config.source_files_per_language = args.source_files_per_language
    corpus_root = Path(args.corpus_dir).resolve()
    output_dir = Path(args.output_dir).resolve()
    output_dir.mkdir(parents=True, exist_ok=True)

    marker = corpus_root / ".benchmark-corpus.json"
    regenerate = args.force_generate or not marker.exists()
    if args.skip_generate:
        if not corpus_root.exists():
            raise SystemExit(f"corpus directory does not exist: {corpus_root}")
        corpus = json.loads(marker.read_text(encoding="utf-8"))
    elif regenerate:
        print(f"Generating corpus in {corpus_root} ...", file=sys.stderr)
        started = time.perf_counter()
        corpus = generate_corpus(corpus_root, config)
        write_text(marker, json.dumps(corpus, indent=2) + "\n")
        print(
            f"Corpus ready: {corpus['totalFiles']:,} files, "
            f"{corpus['totalBytes'] / (1024 * 1024):.1f} MB in "
            f"{time.perf_counter() - started:.1f}s",
            file=sys.stderr,
        )
    else:
        corpus = json.loads(marker.read_text(encoding="utf-8"))

    print(
        f"Benchmarking {binary} on {host_os()} "
        f"({args.runs} runs, {args.startup_runs} startup runs) ...",
        file=sys.stderr,
    )
    result = run_benchmarks(
        binary=binary,
        corpus_root=corpus_root,
        corpus=corpus,
        runs=args.runs,
        startup_runs=args.startup_runs,
        timeout=args.timeout,
        fanout_baseline_binary=fanout_baseline_binary,
    )

    json_path = output_dir / f"{result['os']}.json"
    markdown_path = output_dir / f"{result['os']}.md"
    single = summarize([result], include_pending=False)
    write_text(json_path, json.dumps(result, indent=2) + "\n")
    write_text(markdown_path, render_markdown(single))
    print(f"Wrote {json_path}", file=sys.stderr)
    print(f"Wrote {markdown_path}", file=sys.stderr)
    if args.print_markdown:
        print(render_markdown(single))
    return 0

def cmd_merge(args: argparse.Namespace) -> int:
    input_dir = Path(args.input_dir).resolve()
    if not input_dir.exists():
        raise SystemExit(f"input directory does not exist: {input_dir}")

    results: list[dict[str, Any]] = []
    for path in sorted(input_dir.glob("*.json")):
        if path.name in {"summary.json"}:
            continue
        try:
            data = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError) as error:
            print(f"Skipping {path}: {error}", file=sys.stderr)
            continue
        if isinstance(data, dict) and "os" in data and "environment" in data:
            results.append(data)
    if not results:
        raise SystemExit(f"no per-OS benchmark JSON files found in {input_dir}")

    summary = summarize(results, legacy=load_legacy())
    markdown = render_markdown(summary)

    markdown_path = Path(args.markdown).resolve()
    write_text(markdown_path, markdown)
    print(f"Wrote {markdown_path}", file=sys.stderr)

    site_data_path = Path(args.site_data).resolve()
    write_text(site_data_path, json.dumps(summary, indent=2) + "\n")
    print(f"Wrote {site_data_path}", file=sys.stderr)

    summary_path = input_dir / "summary.json"
    write_text(summary_path, json.dumps(summary, indent=2) + "\n")
    print(f"Wrote {summary_path}", file=sys.stderr)
    return 0

def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    subparsers = parser.add_subparsers(dest="command", required=True)

    run = subparsers.add_parser("run", help="Generate the corpus and benchmark the host OS")
    run.add_argument("--binary", default="target/release/ripseek", help="Path to the ripseek binary")
    run.add_argument(
        "--corpus-dir",
        default=os.environ.get("RIPSEEK_BENCH_CORPUS", "target/bench-corpus"),
        help="Corpus directory (default: target/bench-corpus)",
    )
    run.add_argument(
        "--output-dir",
        default="bench-results",
        help="Directory for per-OS JSON and Markdown results",
    )
    run.add_argument(
        "--runs",
        type=int,
        default=3,
        help="Timed runs per search/map/read/feature case",
    )
    run.add_argument("--startup-runs", type=int, default=10, help="Timed runs for startup")
    run.add_argument(
        "--fanout-baseline-binary",
        default=os.environ.get("RIPSEEK_BENCH_FANOUT_BASELINE"),
        help=(
            "Optional baseline ripseek binary (for example built from tag v1.1.1) "
            "used to compare index edges and index.bin size with "
            "MAX_CROSS_FILE_FANOUT = 32"
        ),
    )
    run.add_argument("--timeout", type=int, default=600, help="Per-command timeout in seconds")
    run.add_argument("--quick", action="store_true", help="Generate a small corpus for smoke testing")
    run.add_argument(
        "--source-files-per-language",
        type=int,
        default=0,
        help="Override the source file count per language",
    )
    run.add_argument("--skip-generate", action="store_true", help="Reuse an existing corpus")
    run.add_argument("--force-generate", action="store_true", help="Regenerate the corpus")
    run.add_argument("--print-markdown", action="store_true", help="Print the per-OS Markdown report")
    run.set_defaults(func=cmd_run)

    merge = subparsers.add_parser("merge", help="Merge per-OS JSON results and regenerate reports")
    merge.add_argument("--input-dir", default="bench-results", help="Directory containing per-OS JSON files")
    merge.add_argument("--markdown", default="BENCHMARKS.md", help="Markdown report path")
    merge.add_argument(
        "--site-data",
        default="site/src/data/benchmarks.json",
        help="Site JSON summary path",
    )
    merge.set_defaults(func=cmd_merge)

    return parser

def main(argv: Sequence[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    return args.func(args)
