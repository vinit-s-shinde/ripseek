#!/usr/bin/env python3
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
import ctypes
import json
import os
import platform
import queue
import random
import re
import shlex
import shutil
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from dataclasses import dataclass, field
from datetime import datetime, timezone
from pathlib import Path
from typing import Any, Callable, Iterable, Sequence

TOKEN = "TARGET_TOKEN"
REGEX = r"pub\s+async\s+fn\s+handler_\d+"
GREP_REGEX = r"pub[[:space:]]+async[[:space:]]+fn[[:space:]]+handler_[0-9]+"
OS_ORDER = ("windows", "macos", "linux")
LANGUAGE_ORDER = ("rust", "java", "python", "typescript", "javascript")
SOURCE_EXTENSIONS = {
    ".rs": "rust",
    ".java": "java",
    ".py": "python",
    ".ts": "typescript",
    ".tsx": "typescript",
    ".mts": "typescript",
    ".cts": "typescript",
    ".js": "javascript",
    ".jsx": "javascript",
    ".mjs": "javascript",
    ".cjs": "javascript",
}
CONFIG_EXTENSIONS = {".toml", ".yaml", ".yml", ".json"}
IGNORED_DIR_NAMES = {"node_modules", "target", "dist", "build", ".next", "coverage"}
LINE_COUNTS = (500, 800, 1200, 1600, 2200, 3000, 4000, 5000)
LARGE_FILE_BYTES = 5 * 1024 * 1024
FANOUT_CAP = 32
MCP_PROTOCOL_VERSION = "2025-06-18"
PACK_QUERY = "Service0 handle_request_0 transform_payload"


@dataclass
class CorpusConfig:
    source_files_per_language: int = 120
    configs_per_kind: int = 60
    ignored_node_modules: int = 800
    ignored_target_files: int = 200
    ignored_dist_files: int = 100
    binary_blobs: int = 20
    binary_bytes: int = 256 * 1024
    large_files: int = 4
    large_file_bytes: int = LARGE_FILE_BYTES
    deep_levels: int = 20
    quick: bool = False

    @classmethod
    def quick_mode(cls) -> "CorpusConfig":
        return cls(
            source_files_per_language=20,
            configs_per_kind=6,
            ignored_node_modules=40,
            ignored_target_files=20,
            ignored_dist_files=10,
            binary_blobs=4,
            binary_bytes=64 * 1024,
            large_files=2,
            large_file_bytes=512 * 1024,
            deep_levels=8,
            quick=True,
        )


@dataclass
class RunResult:
    elapsed_ms: float
    peak_mb: float | None
    code: int
    error: str | None = None

    @property
    def ok(self) -> bool:
        return self.error is None


@dataclass
class CaptureResult:
    elapsed_ms: float
    peak_mb: float | None
    code: int
    stdout: bytes
    stderr: bytes
    error: str | None = None

    @property
    def ok(self) -> bool:
        return self.error is None

    @property
    def stdout_text(self) -> str:
        return self.stdout.decode("utf-8", errors="replace")

    @property
    def stderr_text(self) -> str:
        return self.stderr.decode("utf-8", errors="replace")


# ---------------------------------------------------------------------------
# Corpus generation
# ---------------------------------------------------------------------------


def write_text(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("w", encoding="utf-8", newline="\n") as handle:
        handle.write(text)


def pad_comments(lines: list[str], target: int, prefix: str) -> list[str]:
    while len(lines) < target:
        lines.append(f"{prefix} padding line {len(lines) + 1}")
    return lines


def rust_source(index: int, target: int) -> str:
    lines = [
        "use std::collections::HashMap;",
        "use std::sync::Arc;",
        "",
        f"// {TOKEN}: generated rust service {index}",
        f"pub const SERVICE_ID_{index}: usize = {index};",
        "",
        "#[derive(Debug, Clone)]",
        f"pub struct Service{index} {{",
        "    id: usize,",
        "    name: String,",
        "}",
        "",
        f"impl Service{index} {{",
        "    pub fn new(id: usize) -> Self {",
        '        Self { id, name: format!("service-{}", id) }',
        "    }",
        "",
    ]
    block = 0
    while len(lines) < target - 3:
        lines.extend(
            [
                f"    pub async fn handle_request_{block}(&self, request: Request) -> Result<Response, Error> {{",
                f"        // {TOKEN} branch {block}",
                "        let payload = request.payload();",
                f"        let transformed = transform_payload(payload, {block});",
                "        Ok(Response::new(transformed))",
                "    }",
                "",
            ]
        )
        block += 1
    lines.extend(["}", ""])
    return "\n".join(pad_comments(lines, target, "//")) + "\n"


def java_source(index: int, target: int) -> str:
    lines = [
        f"package com.example.pkg{index % 20:02d};",
        "",
        "import java.util.List;",
        "import java.util.Map;",
        "",
        f"// {TOKEN}: generated java service {index}",
        f"public class Service{index} {{",
        "    private final int id;",
        "",
        f"    public Service{index}(int id) {{",
        "        this.id = id;",
        "    }",
        "",
    ]
    block = 0
    while len(lines) < target - 3:
        lines.extend(
            [
                f"    public int handleRequest{block}(int request) {{",
                f"        // {TOKEN} branch {block}",
                f"        int transformed = request + {block};",
                "        return transformed;",
                "    }",
                "",
            ]
        )
        block += 1
    lines.extend(["}", ""])
    return "\n".join(pad_comments(lines, target, "//")) + "\n"


def python_source(index: int, target: int) -> str:
    lines = [
        "from dataclasses import dataclass",
        "from typing import Optional",
        "",
        f'{TOKEN} = "{TOKEN}"',
        "",
        "@dataclass",
        f"class Service{index}:",
        "    id: int",
        "    name: str",
        "",
        "    def handle_request(self, request):",
        f"        # {TOKEN} branch 0",
        "        return request",
        "",
    ]
    block = 1
    while len(lines) < target - 2:
        lines.extend(
            [
                f"    def handle_request_{block}(self, request):",
                f"        # {TOKEN} branch {block}",
                f"        return request + {block}",
                "",
            ]
        )
        block += 1
    return "\n".join(pad_comments(lines, target, "#")) + "\n"


def typescript_source(index: int, target: int) -> str:
    lines = [
        'import { Request, Response } from "./runtime";',
        "",
        f"// {TOKEN}: generated typescript service {index}",
        f"export interface Service{index}Config {{",
        "  id: number;",
        "  name: string;",
        "}",
        "",
        f"export class Service{index} {{",
        "  constructor(private readonly id: number) {}",
        "",
    ]
    block = 0
    while len(lines) < target - 3:
        lines.extend(
            [
                f"  handleRequest{block}(request: Request): Response {{",
                f"    // {TOKEN} branch {block}",
                f"    return transformPayload(request, {block});",
                "  }",
                "",
            ]
        )
        block += 1
    lines.extend(["}", ""])
    return "\n".join(pad_comments(lines, target, "//")) + "\n"


def javascript_source(index: int, target: int) -> str:
    lines = [
        'import { createService } from "./runtime.js";',
        "",
        f"// {TOKEN}: generated javascript service {index}",
        f"export class Service{index} {{",
        "  constructor(id) { this.id = id; }",
        "",
    ]
    block = 0
    while len(lines) < target - 3:
        lines.extend(
            [
                f"  handleRequest{block}(request) {{",
                f"    // {TOKEN} branch {block}",
                f"    return transformPayload(request, {block});",
                "  }",
                "",
            ]
        )
        block += 1
    lines.extend(["}", ""])
    return "\n".join(pad_comments(lines, target, "//")) + "\n"


SOURCE_BUILDERS = {
    "rust": (".rs", rust_source),
    "java": (".java", java_source),
    "python": (".py", python_source),
    "typescript": (".ts", typescript_source),
    "javascript": (".js", javascript_source),
}


def toml_config(index: int) -> str:
    lines = [
        f"# {TOKEN}: generated toml configuration {index}",
        "[service]",
        f'name = "service-{index}"',
        f"port = {8000 + index}",
        'host = "127.0.0.1"',
        "enabled = true",
        "",
        "[limits]",
        "max_connections = 1024",
        "request_timeout_ms = 30000",
        "max_body_bytes = 10485760",
        "",
        "[features]",
        "search = true",
        "map = true",
        "read = true",
        "edit = true",
        "err = true",
        "",
        "[logging]",
        'level = "info"',
        "format = \"json\"",
        "",
    ]
    return "\n".join(pad_comments(lines, 50, "#")) + "\n"


def yaml_config(index: int) -> str:
    lines = [
        f"# {TOKEN}: generated yaml configuration {index}",
        "service:",
        f"  name: service-{index}",
        f"  port: {9000 + index}",
        "  host: 127.0.0.1",
        "  enabled: true",
        "limits:",
        "  max_connections: 1024",
        "  request_timeout_ms: 30000",
        "  max_body_bytes: 10485760",
        "features:",
        "  search: true",
        "  map: true",
        "  read: true",
        "  edit: true",
        "  err: true",
        "logging:",
        "  level: info",
        "  format: json",
        "",
    ]
    return "\n".join(pad_comments(lines, 50, "#")) + "\n"


def json_config(index: int) -> str:
    payload = {
        "_token": TOKEN,
        "service": {
            "name": f"service-{index}",
            "port": 7000 + index,
            "host": "127.0.0.1",
            "enabled": True,
        },
        "limits": {
            "max_connections": 1024,
            "request_timeout_ms": 30000,
            "max_body_bytes": 10485760,
        },
        "features": {"search": True, "map": True, "read": True, "edit": True, "err": True},
        "logging": {"level": "info", "format": "json"},
        "notes": [f"generated configuration note {number}" for number in range(12)],
    }
    text = json.dumps(payload, indent=2) + "\n"
    return text


def write_minified_js(path: Path, size: int) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    head = f'(function(){{var {TOKEN}="{TOKEN}";var modules={{}};'
    tail = "})();\n"
    with path.open("w", encoding="utf-8", newline="\n") as handle:
        handle.write(head)
        written = len(head)
        block = 0
        while written < size - len(tail) - 8192:
            pieces = []
            for offset in range(1000):
                number = block + offset
                pieces.append(f"var m{number}=function(a){{return a+{number};}};")
            chunk = "".join(pieces)
            handle.write(chunk)
            written += len(chunk)
            block += 1000
        remaining = size - written - len(tail)
        if remaining > 0:
            handle.write('var pad="' + ("x" * max(0, remaining - 12)) + '";')
        handle.write(tail)


def write_generated_typescript(path: Path, size: int) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("w", encoding="utf-8", newline="\n") as handle:
        written = 0
        index = 0
        while written < size:
            line = f"export function generated{index}(value: number): number {{ return value + {index}; }} // {TOKEN}\n"
            handle.write(line)
            written += len(line)
            index += 1


def write_generated_javascript(path: Path, size: int) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("w", encoding="utf-8", newline="\n") as handle:
        written = 0
        index = 0
        while written < size:
            line = f"export function generated{index}(value) {{ return value + {index}; }} // {TOKEN}\n"
            handle.write(line)
            written += len(line)
            index += 1


def write_generated_json(path: Path, size: int) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("w", encoding="utf-8", newline="\n") as handle:
        handle.write('{"items":[')
        written = 10
        index = 0
        while written < size - 32:
            piece = json.dumps({"id": index, "token": TOKEN, "value": index * 3})
            if index:
                handle.write(",")
                written += 1
            handle.write(piece)
            written += len(piece)
            index += 1
        handle.write("]}\n")


def write_binary_blob(path: Path, size: int, seed: int) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    rng = random.Random(seed)
    payload = bytearray(rng.getrandbits(8) for _ in range(size))
    marker = b"\x00\x01\x02" + TOKEN.encode("ascii") + b"\x00"
    for offset in range(0, max(1, size - len(marker)), max(1, size // 4)):
        payload[offset : offset + len(marker)] = marker
    path.write_bytes(payload)


def generate_corpus(root: Path, config: CorpusConfig) -> dict[str, Any]:
    if root.exists():
        shutil.rmtree(root)
    root.mkdir(parents=True, exist_ok=True)

    write_text(
        root / ".gitignore",
        "node_modules/\ntarget/\ndist/\nbuild/\n.next/\ncoverage/\n*.log\n",
    )
    write_text(root / "Cargo.toml", toml_config(0))
    write_text(root / "package.json", json_config(0))
    write_text(root / "pyproject.toml", toml_config(1))
    write_text(root / "tsconfig.json", json_config(1))

    source_files: list[dict[str, Any]] = []
    file_index = 0
    for language in LANGUAGE_ORDER:
        extension, builder = SOURCE_BUILDERS[language]
        for item in range(config.source_files_per_language):
            target_lines = LINE_COUNTS[item % len(LINE_COUNTS)]
            package = item % 20
            module = (item // 20) % 20
            path = root / "src" / language / f"pkg_{package:02d}" / f"mod_{module:02d}" / f"service_{file_index:04d}{extension}"
            write_text(path, builder(file_index, target_lines))
            source_files.append(
                {
                    "path": path.relative_to(root).as_posix(),
                    "language": language,
                    "lines": target_lines,
                }
            )
            file_index += 1

    for kind, builder in (("toml", toml_config), ("yaml", yaml_config), ("json", json_config)):
        for item in range(config.configs_per_kind):
            write_text(root / "config" / kind / f"config_{item:03d}.{kind}", builder(item))

    # Deep nesting: a config at every level and a source file at the leaf.
    deep = root / "src" / "deep"
    for level in range(1, config.deep_levels + 1):
        deep = deep / f"level_{level:02d}"
        write_text(deep / "config.toml", toml_config(level))
    deep_leaf = deep / "leaf.ts"
    write_text(deep_leaf, typescript_source(9_001, 500))
    source_files.append(
        {"path": deep_leaf.relative_to(root).as_posix(), "language": "typescript", "lines": 500}
    )
    write_text(deep / "node_modules" / "ignored" / "bundle.js", javascript_source(9_002, 200))

    # Ignored dependency trees.
    for package in range(config.ignored_node_modules // 20):
        for item in range(20):
            path = root / "node_modules" / f"pkg_{package:02d}" / "dist" / f"bundle_{item:02d}.js"
            body = "\n".join(
                f'export function ignored_{package}_{item}_{line}() {{ return "{TOKEN}"; }}'
                for line in range(100)
            )
            write_text(path, body + "\n")
    for item in range(config.ignored_target_files):
        path = root / "target" / "debug" / "build" / f"out_{item:04d}.rs"
        body = "\n".join(
            f"// {TOKEN}: ignored target artifact {item} line {line}" for line in range(50)
        )
        write_text(path, body + "\n")
    for item in range(config.ignored_dist_files):
        path = root / "dist" / "assets" / f"chunk_{item:04d}.js"
        body = "\n".join(
            f'export const chunk_{item}_{line} = "{TOKEN}";' for line in range(40)
        )
        write_text(path, body + "\n")

    # Large generated/minified files exercise the mmap path and agent truncation.
    generated = root / "src" / "generated"
    large_writers = [
        ("bundle.min.js", write_minified_js),
        ("generated.ts", write_generated_typescript),
        ("generated.js", write_generated_javascript),
        ("generated.json", write_generated_json),
    ]
    for filename, writer in large_writers[: config.large_files]:
        writer(generated / filename, config.large_file_bytes)

    # Binary blobs are intentionally visible so search must detect NUL bytes.
    for item in range(config.binary_blobs):
        write_binary_blob(
            root / "assets" / f"blob_{item:02d}.dat",
            config.binary_bytes,
            seed=1000 + item,
        )

    corpus = inspect_corpus(root, config)
    corpus["sourceFilesList"] = source_files
    corpus["readTargets"] = select_read_targets(source_files, root, config)
    return corpus


def inspect_corpus(root: Path, config: CorpusConfig) -> dict[str, Any]:
    total_files = 0
    total_bytes = 0
    ignored_files = 0
    ignored_bytes = 0
    source_files = 0
    source_lines = 0
    source_bytes = 0
    config_files = 0
    large_files = 0
    large_bytes = 0
    binary_files = 0
    binary_bytes = 0
    max_depth = 0
    large_threshold = max(256 * 1024, int(config.large_file_bytes * 0.9))
    languages: dict[str, dict[str, int]] = {
        language: {"files": 0, "lines": 0, "bytes": 0} for language in LANGUAGE_ORDER
    }

    for dirpath, dirnames, filenames in os.walk(root):
        # Keep the walk deterministic and avoid following ignored dependency trees
        # twice when computing counts: they are still counted, just not sorted.
        dirnames.sort()
        for filename in sorted(filenames):
            path = Path(dirpath) / filename
            try:
                size = path.stat().st_size
            except OSError:
                continue
            relative = path.relative_to(root)
            parts = set(relative.parts[:-1])
            total_files += 1
            total_bytes += size
            max_depth = max(max_depth, len(relative.parts))
            suffix = path.suffix.lower()

            if parts & IGNORED_DIR_NAMES:
                ignored_files += 1
                ignored_bytes += size
                continue
            if suffix in SOURCE_EXTENSIONS and "generated" not in parts:
                language = SOURCE_EXTENSIONS[suffix]
                try:
                    with path.open("r", encoding="utf-8", errors="replace") as handle:
                        line_count = sum(1 for _ in handle)
                except OSError:
                    line_count = 0
                source_files += 1
                source_lines += line_count
                source_bytes += size
                languages[language]["files"] += 1
                languages[language]["lines"] += line_count
                languages[language]["bytes"] += size
                continue
            if suffix in CONFIG_EXTENSIONS and size < 1024 * 1024:
                config_files += 1
                continue
            if size >= large_threshold:
                large_files += 1
                large_bytes += size
                continue
            if suffix in {".dat", ".bin"}:
                binary_files += 1
                binary_bytes += size

    return {
        "name": "mixed-heavy-v1",
        "generatedAt": utc_now(),
        "sourceFiles": source_files,
        "sourceLines": source_lines,
        "sourceBytes": source_bytes,
        "configFiles": config_files,
        "ignoredFiles": ignored_files,
        "ignoredBytes": ignored_bytes,
        "largeFiles": large_files,
        "largeBytes": large_bytes,
        "binaryFiles": binary_files,
        "binaryBytes": binary_bytes,
        "totalFiles": total_files,
        "totalBytes": total_bytes,
        "maxDepth": max_depth,
        "lineRange": "500–5,000",
        "largeFileSize": (
            f"{config.large_file_bytes // (1024 * 1024)} MB"
            if config.large_file_bytes >= 1024 * 1024
            else f"{config.large_file_bytes // 1024} KB"
        ),
        "languages": languages,
        "quick": config.quick,
    }


def select_read_targets(
    source_files: Sequence[dict[str, Any]], root: Path, config: CorpusConfig
) -> list[dict[str, Any]]:
    targets: list[dict[str, Any]] = []
    per_language = 2
    for language in LANGUAGE_ORDER:
        candidates = [
            item
            for item in source_files
            if item["language"] == language and not item["path"].startswith("src/deep/")
        ]
        for item in candidates[:per_language]:
            lines = int(item["lines"])
            start = max(1, lines // 3)
            end = min(lines, start + 79)
            targets.append({"path": item["path"], "start": start, "end": end})
    deep_leaf = "src/deep/" + "/".join(f"level_{n:02d}" for n in range(1, config.deep_levels + 1)) + "/leaf.ts"
    targets.append({"path": deep_leaf, "start": 100, "end": 180})
    config_path = "config/toml/config_000.toml"
    if (root / config_path).exists():
        targets.append({"path": config_path, "start": 1, "end": 50})
    return targets


# ---------------------------------------------------------------------------
# Process measurement
# ---------------------------------------------------------------------------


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


# ---------------------------------------------------------------------------
# Benchmark definitions
# ---------------------------------------------------------------------------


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


def startup_cases(binary: Path) -> list[dict[str, Any]]:
    cases: list[dict[str, Any]] = [
        {
            "id": "ripseek_version",
            "tool": "ripseek",
            "mode": "--version",
            "command": [str(binary), "--version"],
            "family": "startup",
            "baseline": True,
        }
    ]
    if host_os() == "windows":
        shell = powershell_command()
        if shell:
            tool = "pwsh" if Path(shell[0]).name.lower().startswith("pwsh") else "powershell"
            cases.append(
                {
                    "id": f"{tool}_startup",
                    "tool": tool,
                    "mode": "-NoProfile -Command exit",
                    "command": [*shell, "exit"],
                    "family": "startup",
                    "baseline": False,
                    "compareTo": "ripseek_version",
                }
            )
        if shutil.which("powershell") and not any(
            item["id"] == "powershell_startup" for item in cases
        ):
            cases.append(
                {
                    "id": "powershell_startup",
                    "tool": "powershell",
                    "mode": "-NoProfile -Command exit",
                    "command": [
                        shutil.which("powershell") or "powershell",
                        "-NoLogo",
                        "-NoProfile",
                        "-Command",
                        "exit",
                    ],
                    "family": "startup",
                    "baseline": False,
                    "compareTo": "ripseek_version",
                }
            )
    else:
        cases.append(
            {
                "id": "grep_startup",
                "tool": "grep",
                "mode": "--version",
                "command": ["grep", "--version"],
                "family": "startup",
                "baseline": False,
                "compareTo": "ripseek_version",
            }
        )
    return cases


def search_cases(binary: Path) -> list[dict[str, Any]]:
    cases: list[dict[str, Any]] = [
        {
            "id": "rs_agent",
            "tool": "ripseek",
            "mode": "-a -F (agent, capped 100)",
            "command": [str(binary), "-a", "-F", TOKEN, "."],
            "family": "agent",
            "baseline": True,
            "compareTo": "rs_count_literal",
            "note": "Early-exit mode; compare with the full count row, not as identical work.",
        },
        {
            "id": "rs_count_literal",
            "tool": "ripseek",
            "mode": "-c -F (count, literal)",
            "command": [str(binary), "-c", "-F", TOKEN, "."],
            "family": "literal",
            "baseline": True,
        },
        {
            "id": "rs_count_literal_no_ignore",
            "tool": "ripseek",
            "mode": "-c -F --no-ignore",
            "command": [str(binary), "-c", "-F", TOKEN, "--no-ignore", "."],
            "family": "literal_full",
            "baseline": True,
            "note": "Same file set as the OS built-ins: ignored dependency trees included.",
        },
        {
            "id": "rs_count_regex",
            "tool": "ripseek",
            "mode": "-c (complex regex)",
            "command": [str(binary), "-c", REGEX, "."],
            "family": "regex",
            "baseline": True,
        },
        {
            "id": "rs_count_ext",
            "tool": "ripseek",
            "mode": "-c -e rs -F (extension filter)",
            "command": [str(binary), "-c", "-e", "rs", "-F", TOKEN, "."],
            "family": "ext",
            "baseline": True,
        },
    ]

    if host_os() == "windows":
        cases.extend(
            [
                {
                    "id": "findstr_literal",
                    "tool": "findstr",
                    "mode": "/S /N /C (literal)",
                    "command": ["findstr", "/S", "/N", f"/C:{TOKEN}", "*"],
                    "family": "literal",
                    "baseline": False,
                    "compareTo": "rs_count_literal",
                    "note": "Not ignore-aware; scans node_modules and target too.",
                },
            ]
        )
        shell = powershell_command()
        if shell:
            tool = "pwsh" if Path(shell[0]).name.lower().startswith("pwsh") else "powershell"
            cases.append(
                {
                    "id": f"{tool}_literal",
                    "tool": tool,
                    "mode": "Get-ChildItem | Select-String",
                    "command": [
                        *shell,
                        "Get-ChildItem -LiteralPath . -Recurse -File -ErrorAction SilentlyContinue | Select-String -SimpleMatch -Pattern 'TARGET_TOKEN' -ErrorAction SilentlyContinue",
                    ],
                    "family": "literal",
                    "baseline": False,
                    "compareTo": "rs_count_literal",
                    "note": "Not ignore-aware; scans node_modules and target too.",
                }
            )
            cases.append(
                {
                    "id": f"{tool}_regex",
                    "tool": tool,
                    "mode": "Get-ChildItem | Select-String -Pattern",
                    "command": [
                        *shell,
                        "Get-ChildItem -LiteralPath . -Recurse -File -ErrorAction SilentlyContinue | Select-String -Pattern 'pub\\s+async\\s+fn\\s+handler_\\d+' -ErrorAction SilentlyContinue",
                    ],
                    "family": "regex",
                    "baseline": False,
                    "compareTo": "rs_count_regex",
                    "note": "Not ignore-aware; scans node_modules and target too.",
                }
            )
    else:
        cases.extend(
            [
                {
                    "id": "grep_literal",
                    "tool": "grep",
                    "mode": "-rcF (literal count)",
                    "command": ["grep", "-rcF", TOKEN, "."],
                    "family": "literal",
                    "baseline": False,
                    "compareTo": "rs_count_literal",
                    "note": "Not ignore-aware; scans node_modules and target too.",
                },
                {
                    "id": "grep_regex",
                    "tool": "grep",
                    "mode": "-rcE (regex count)",
                    "command": ["grep", "-rcE", GREP_REGEX, "."],
                    "family": "regex",
                    "baseline": False,
                    "compareTo": "rs_count_regex",
                    "note": "Not ignore-aware; scans node_modules and target too.",
                },
            ]
        )
    return cases


def map_cases(binary: Path) -> list[dict[str, Any]]:
    cases: list[dict[str, Any]] = [
        {
            "id": "rs_map_text",
            "tool": "ripseek",
            "mode": "map --max-lines 300",
            "command": [str(binary), "map", ".", "--max-lines", "300"],
            "family": "map",
            "baseline": True,
        },
        {
            "id": "rs_map_json",
            "tool": "ripseek",
            "mode": "map --json --max-lines 300",
            "command": [str(binary), "map", ".", "--json", "--max-lines", "300"],
            "family": "map_json",
            "baseline": True,
        },
    ]

    if host_os() == "windows":
        cases.append(
            {
                "id": "findstr_definitions",
                "tool": "findstr",
                "mode": "/S /N /R definition regex",
                "command": [
                    "findstr",
                    "/S",
                    "/N",
                    "/R",
                    "/C:^pub fn",
                    "/C:^class ",
                    "/C:^def ",
                    "/C:^export ",
                    "/C:^interface ",
                    "/C:^struct ",
                    "/C:^enum ",
                    "/C:^trait ",
                    "/C:^impl ",
                    "*",
                ],
                "family": "map",
                "baseline": False,
                "compareTo": "rs_map_text",
                "note": "Line-oriented approximation; no AST, no signatures, no bodies stripped.",
            }
        )
        shell = powershell_command()
        if shell:
            tool = "pwsh" if Path(shell[0]).name.lower().startswith("pwsh") else "powershell"
            cases.append(
                {
                    "id": f"{tool}_definitions",
                    "tool": tool,
                    "mode": "Get-ChildItem | Select-String definition regex",
                    "command": [
                        *shell,
                        "Get-ChildItem -LiteralPath . -Recurse -File -ErrorAction SilentlyContinue | Select-String -Pattern '^\\s*(pub\\s+)?(async\\s+)?(fn|class|struct|interface|enum|trait|impl|def|function)\\b' -ErrorAction SilentlyContinue",
                    ],
                    "family": "map",
                    "baseline": False,
                    "compareTo": "rs_map_text",
                    "note": "Line-oriented approximation; no AST, no signatures, no bodies stripped.",
                }
            )
            cases.append(
                {
                    "id": f"{tool}_walk",
                    "tool": tool,
                    "mode": "Get-ChildItem -Recurse -File",
                    "command": [
                        *shell,
                        "Get-ChildItem -LiteralPath . -Recurse -File -ErrorAction SilentlyContinue",
                    ],
                    "family": "walk",
                    "baseline": True,
                    "note": "Traversal-only baseline: no parsing or symbol extraction.",
                }
            )
    else:
        cases.append(
            {
                "id": "grep_definitions",
                "tool": "grep",
                "mode": "-rnE definition regex",
                "command": [
                    "grep",
                    "-rnE",
                    r"^[[:space:]]*(pub[[:space:]]+)?(async[[:space:]]+)?(fn|class|struct|interface|enum|trait|impl|def|function)[[:space:]]",
                    ".",
                ],
                "family": "map",
                "baseline": False,
                "compareTo": "rs_map_text",
                "note": "Line-oriented approximation; no AST, no signatures, no bodies stripped.",
            }
        )
        cases.append(
            {
                "id": "find_walk",
                "tool": "find",
                "mode": "-type f",
                "command": ["find", ".", "-type", "f"],
                "family": "walk",
                "baseline": True,
                "note": "Traversal-only baseline: no parsing or symbol extraction.",
            }
        )
    return cases


def read_cases(binary: Path, targets: Sequence[dict[str, Any]]) -> list[dict[str, Any]]:
    specs = [f"{target['path']}:{target['start']}-{target['end']}" for target in targets]
    cases: list[dict[str, Any]] = [
        {
            "id": "rs_read_text",
            "tool": "ripseek",
            "mode": f"read <{len(specs)} targets>",
            "command": [str(binary), "read", *specs],
            "family": "read",
            "baseline": True,
        },
        {
            "id": "rs_read_json",
            "tool": "ripseek",
            "mode": f"read --json <{len(specs)} targets>",
            "command": [str(binary), "read", "--json", *specs],
            "family": "read_json",
            "baseline": True,
        },
    ]

    if host_os() == "windows":
        shell = powershell_command()
        if shell:
            tool = "pwsh" if Path(shell[0]).name.lower().startswith("pwsh") else "powershell"
            entries = ", ".join(
                f"@{{ Path = '{target['path']}'; Start = {target['start']}; End = {target['end']} }}"
                for target in targets
            )
            script = (
                f"$targets = @({entries}); "
                "foreach ($target in $targets) { "
                "Get-Content -LiteralPath $target.Path -ErrorAction SilentlyContinue | "
                "Select-Object -Skip ($target.Start - 1) -First ($target.End - $target.Start + 1) }"
            )
            cases.append(
                {
                    "id": f"{tool}_read",
                    "tool": tool,
                    "mode": "Get-Content | Select-Object",
                    "command": [*shell, script],
                    "family": "read",
                    "baseline": False,
                    "compareTo": "rs_read_text",
                    "note": "One shell process; each file is read with Get-Content.",
                }
            )
    else:
        lines = ["while IFS='|' read -r path start end; do sed -n \"${start},${end}p\" \"$path\"; done <<'EOF'"]
        lines.extend(
            f"{target['path']}|{target['start']}|{target['end']}" for target in targets
        )
        lines.append("EOF")
        cases.append(
            {
                "id": "sed_read",
                "tool": "sed",
                "mode": "sed -n START,ENDp (loop)",
                "command": ["bash", "-c", "\n".join(lines)],
                "family": "read",
                "baseline": False,
                "compareTo": "rs_read_text",
                "note": "One shell process; one sed invocation per file.",
            }
        )
    return cases


# ---------------------------------------------------------------------------
# Feature benchmark helpers
# ---------------------------------------------------------------------------


def clean_corpus_state(corpus_root: Path) -> None:
    state = corpus_root / ".ripseek"
    if state.exists():
        shutil.rmtree(state, ignore_errors=True)


def source_paths_for_language(
    corpus_root: Path, corpus: dict[str, Any], language: str
) -> list[str]:
    listed = [
        item["path"]
        for item in corpus.get("sourceFilesList", [])
        if isinstance(item, dict)
        and item.get("language") == language
        and isinstance(item.get("path"), str)
        and not str(item.get("path")).startswith("src/deep/")
    ]
    if listed:
        return listed
    root = corpus_root / "src" / language
    extensions = {ext for ext, lang in SOURCE_EXTENSIONS.items() if lang == language}
    found: list[str] = []
    if root.exists():
        for path in sorted(root.rglob("*")):
            if path.is_file() and path.suffix.lower() in extensions:
                found.append(path.relative_to(corpus_root).as_posix())
    return found


def first_source_path(corpus_root: Path, corpus: dict[str, Any], language: str) -> str:
    paths = source_paths_for_language(corpus_root, corpus, language)
    if not paths:
        raise RuntimeError(f"no {language} source files found in corpus {corpus_root}")
    return paths[0]


def delta_read_targets(corpus: dict[str, Any]) -> list[str]:
    targets: list[dict[str, Any]] = []
    seen_languages: set[str] = set()
    for target in corpus.get("readTargets", []):
        path = str(target.get("path", ""))
        language = None
        for candidate in LANGUAGE_ORDER:
            if path.startswith(f"src/{candidate}/"):
                language = candidate
                break
        if language and language not in seen_languages:
            seen_languages.add(language)
            targets.append(target)
    if not targets:
        targets = list(corpus.get("readTargets", []))[:5]
    return [
        f"{target['path']}:{target['start']}-{target['end']}"
        for target in targets[:5]
        if "path" in target and "start" in target and "end" in target
    ]


def read_session_path(corpus_root: Path, session_id: str) -> Path:
    return corpus_root / ".ripseek" / "sessions" / f"{session_id}.json"


def remove_file(path: Path) -> None:
    try:
        path.unlink()
    except FileNotFoundError:
        pass
    except OSError:
        pass


def _int_value(value: Any, default: int = 0) -> int:
    try:
        return int(value)
    except (TypeError, ValueError):
        return default


def output_bytes_extra(result: CaptureResult) -> dict[str, Any]:
    return {"outputBytes": len(result.stdout)}


def build_indexed_cases(binary: Path) -> tuple[list[dict[str, Any]], list[dict[str, Any]]]:
    b = str(binary)
    specs: list[tuple[str, str, list[str], str]] = [
        (
            "map",
            "map --max-lines 120",
            [b, "map", ".", "--max-lines", "120"],
            "map_plain",
        ),
        (
            "map_max_per_file",
            "map --max-lines 120 --max-per-file 3",
            [b, "map", ".", "--max-lines", "120", "--max-per-file", "3"],
            "map_cap",
        ),
        (
            "sym_full",
            "sym handle_request_0 --path .",
            [b, "sym", "handle_request_0", "--path", "."],
            "sym_full",
        ),
        (
            "sym_signature",
            "sym handle_request_0 --path . --signature-only",
            [b, "sym", "handle_request_0", "--path", ".", "--signature-only"],
            "sym_signature",
        ),
        (
            "search_shape",
            f"search -a -F --shape {TOKEN} src/rust src/java",
            [b, "-a", "-F", "--shape", TOKEN, "src/rust", "src/java"],
            "search_shape",
        ),
        (
            "search_dedup",
            f"search -a -F --dedup {TOKEN} src/rust src/java",
            [b, "-a", "-F", "--dedup", TOKEN, "src/rust", "src/java"],
            "search_dedup",
        ),
    ]
    unindexed: list[dict[str, Any]] = []
    indexed: list[dict[str, Any]] = []
    for key, base_mode, command, family in specs:
        unindexed_id = f"{key}_unindexed"
        indexed_id = f"{key}_indexed"
        unindexed.append(
            {
                "id": unindexed_id,
                "tool": "ripseek",
                "mode": f"{base_mode} (no index.bin)",
                "command": command,
                "commandLabel": base_mode,
                "family": family,
                "baseline": True,
                "indexed": False,
                "note": "Measured while .ripseek/index.bin is absent.",
            }
        )
        indexed.append(
            {
                "id": indexed_id,
                "tool": "ripseek",
                "mode": f"{base_mode} (with index.bin)",
                "command": command,
                "commandLabel": base_mode,
                "family": family,
                "baseline": False,
                "compareTo": unindexed_id,
                "indexed": True,
                "note": "Measured with a fresh .ripseek/index.bin.",
            }
        )
    return unindexed, indexed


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


def build_impact_cases(
    binary: Path, rust_file: str, typescript_file: str
) -> list[dict[str, Any]]:
    b = str(binary)
    return [
        {
            "id": "impact_rust_depth2",
            "tool": "ripseek",
            "mode": "impact --depth 2 handle_request_0 (Rust)",
            "command": [b, "impact", "handle_request_0", "--file", rust_file, "--depth", "2", "."],
            "commandLabel": "impact handle_request_0 --file <rust> --depth 2 .",
            "family": "impact_rust",
            "baseline": True,
            "note": "Blast-radius diffusion at depth 2 with a fresh index.bin.",
        },
        {
            "id": "impact_rust_default",
            "tool": "ripseek",
            "mode": "impact (default depth 4) handle_request_0 (Rust)",
            "command": [b, "impact", "handle_request_0", "--file", rust_file, "."],
            "commandLabel": "impact handle_request_0 --file <rust> .",
            "family": "impact_rust",
            "baseline": False,
            "compareTo": "impact_rust_depth2",
            "note": "Default traversal depth (4) with a fresh index.bin.",
        },
        {
            "id": "impact_ts_depth2",
            "tool": "ripseek",
            "mode": "impact --depth 2 handleRequest0 (TypeScript)",
            "command": [b, "impact", "handleRequest0", "--file", typescript_file, "--depth", "2", "."],
            "commandLabel": "impact handleRequest0 --file <ts> --depth 2 .",
            "family": "impact_ts",
            "baseline": True,
            "note": "Blast-radius diffusion at depth 2 with a fresh index.bin.",
        },
        {
            "id": "impact_ts_default",
            "tool": "ripseek",
            "mode": "impact (default depth 4) handleRequest0 (TypeScript)",
            "command": [b, "impact", "handleRequest0", "--file", typescript_file, "."],
            "commandLabel": "impact handleRequest0 --file <ts> .",
            "family": "impact_ts",
            "baseline": False,
            "compareTo": "impact_ts_depth2",
            "note": "Default traversal depth (4) with a fresh index.bin.",
        },
    ]


def build_pack_cases(binary: Path) -> list[dict[str, Any]]:
    b = str(binary)
    return [
        {
            "id": f"pack_{budget}",
            "tool": "ripseek",
            "mode": f"pack --max-tokens {budget}",
            "command": [b, "pack", "--query", PACK_QUERY, "--max-tokens", str(budget), "."],
            "commandLabel": f"pack --query \"{PACK_QUERY}\" --max-tokens {budget} .",
            "family": "pack",
            "baseline": False,
            "maxTokens": budget,
            "note": f"Hard output budget of {budget} tokens with a fresh index.bin.",
        }
        for budget in (400, 1500, 4000)
    ]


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
                    "The pre-cap binary links every definition; the current binary treats "
                    f"more than {FANOUT_CAP} cross-file candidates as ambiguous and links none."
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
            "Pass --fanout-baseline-binary <path> with a binary built before "
            "commit b4462bf (for example v1.1.0) to measure the pre-cap edge "
            "count and index.bin size side by side."
        )
    elif fanout_before.get("error"):
        fanout_note = (
            "The supplied --fanout-baseline-binary could not index the corpus: "
            f"{fanout_before['error']}"
        )
    elif edge_reduction == 0.0 and fanout_stress is not None:
        fanout_note = (
            "Before rows are measured with a binary built before commit b4462bf "
            "(v1.1.0); after rows use the current binary with "
            f"MAX_CROSS_FILE_FANOUT = {FANOUT_CAP}. Mixed-corpus edge counts are "
            "identical because it has no cross-file calls to names defined more "
            "than 32 times; the high-fanout stress check below isolates the cap."
        )
    else:
        fanout_note = (
            "Before rows are measured with a binary built before commit b4462bf "
            "(v1.1.0); after rows use the current binary with "
            f"MAX_CROSS_FILE_FANOUT = {FANOUT_CAP}."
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


# ---------------------------------------------------------------------------
# Warm MCP benchmarks
# ---------------------------------------------------------------------------


class McpError(RuntimeError):
    pass


class McpClient:
    """Minimal newline-delimited JSON-RPC client for ``ripseek serve --mcp``."""

    def __init__(self, binary: Path, corpus_root: Path, timeout: int) -> None:
        self.timeout = timeout
        self.spawn_started = time.perf_counter()
        self._next_id = 0
        self._closed = False
        self._stderr_chunks: list[bytes] = []
        self._stdout_queue: queue.Queue[bytes | None] = queue.Queue()
        try:
            self.process = subprocess.Popen(
                [
                    str(binary),
                    "serve",
                    "--mcp",
                    "--root",
                    str(corpus_root),
                ],
                cwd=str(corpus_root),
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
            )
        except OSError as error:
            raise McpError(f"failed to start MCP server: {error}") from error
        threading.Thread(target=self._drain_stdout, daemon=True).start()
        threading.Thread(target=self._drain_stderr, daemon=True).start()

    def _drain_stdout(self) -> None:
        try:
            while True:
                line = self.process.stdout.readline()
                if not line:
                    break
                self._stdout_queue.put(line)
        except Exception:
            pass
        finally:
            self._stdout_queue.put(None)

    def _drain_stderr(self) -> None:
        try:
            while True:
                chunk = self.process.stderr.read(4096)
                if not chunk:
                    break
                self._stderr_chunks.append(chunk)
        except Exception:
            pass

    def _stderr_text(self) -> str:
        return b"".join(self._stderr_chunks).decode("utf-8", errors="replace")

    def _send(self, payload: dict[str, Any]) -> None:
        if self.process.stdin is None:
            raise McpError("MCP server stdin is closed")
        try:
            line = (json.dumps(payload, separators=(",", ":")) + "\n").encode("utf-8")
            self.process.stdin.write(line)
            self.process.stdin.flush()
        except (OSError, ValueError) as error:
            raise McpError(f"failed to write to MCP server: {error}") from error

    def request(
        self,
        method: str,
        params: dict[str, Any] | None = None,
        timeout: float | None = None,
    ) -> dict[str, Any]:
        self._next_id += 1
        request_id = self._next_id
        message: dict[str, Any] = {
            "jsonrpc": "2.0",
            "id": request_id,
            "method": method,
        }
        if params is not None:
            message["params"] = params
        self._send(message)
        deadline = time.perf_counter() + (timeout if timeout is not None else self.timeout)
        while True:
            remaining = deadline - time.perf_counter()
            if remaining <= 0:
                raise McpError(
                    f"MCP request {method} timed out after {timeout or self.timeout}s"
                )
            try:
                raw = self._stdout_queue.get(timeout=remaining)
            except queue.Empty as error:
                raise McpError(
                    f"MCP request {method} timed out after {timeout or self.timeout}s"
                ) from error
            if raw is None:
                raise McpError(
                    f"MCP server closed stdout while waiting for {method}: "
                    f"{self._stderr_text()[:500]}"
                )
            try:
                decoded = json.loads(raw.decode("utf-8"))
            except (UnicodeDecodeError, json.JSONDecodeError) as error:
                raise McpError(f"invalid JSON from MCP server: {error}") from error
            if decoded.get("id") == request_id:
                return decoded
            # Ignore server notifications or unrelated messages.

    def notify(self, method: str, params: dict[str, Any] | None = None) -> None:
        message: dict[str, Any] = {"jsonrpc": "2.0", "method": method}
        if params is not None:
            message["params"] = params
        self._send(message)

    def initialize(self) -> dict[str, Any]:
        response = self.request(
            "initialize",
            {
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": {"name": "ripseek-benchmark", "version": "1.0"},
            },
        )
        if "error" in response:
            raise McpError(f"initialize failed: {response['error']}")
        result = response.get("result") or {}
        self.notify("notifications/initialized")
        return result

    def call_tool(self, name: str, arguments: dict[str, Any]) -> tuple[float, str]:
        started = time.perf_counter()
        response = self.request(
            "tools/call",
            {"name": name, "arguments": arguments},
        )
        elapsed_ms = (time.perf_counter() - started) * 1000.0
        if "error" in response:
            raise McpError(f"tools/call {name} failed: {response['error']}")
        result = response.get("result") or {}
        content = result.get("content") or []
        text = "".join(
            str(part.get("text", ""))
            for part in content
            if isinstance(part, dict)
        )
        if result.get("isError"):
            raise McpError(f"tools/call {name} returned isError: {text[:500]}")
        return elapsed_ms, text

    def peak_memory_mb(self) -> float | None:
        try:
            return process_peak_mb(self.process.pid)
        except Exception:
            return None

    def close(self) -> None:
        if self._closed:
            return
        self._closed = True
        try:
            if self.process.stdin is not None:
                self.process.stdin.close()
        except Exception:
            pass
        try:
            self.process.wait(timeout=5)
        except Exception:
            try:
                self.process.kill()
            except Exception:
                pass
            try:
                self.process.wait(timeout=5)
            except Exception:
                pass


def start_mcp_server(
    binary: Path, corpus_root: Path, timeout: int
) -> tuple[McpClient, dict[str, Any]]:
    client = McpClient(binary, corpus_root, timeout)
    try:
        init_result = client.initialize()
        return client, init_result
    except Exception:
        client.close()
        raise


def run_mcp_fresh_tool(
    binary: Path,
    corpus_root: Path,
    timeout: int,
    tool: str,
    arguments: dict[str, Any],
) -> dict[str, Any]:
    started = time.perf_counter()
    client = McpClient(binary, corpus_root, timeout)
    try:
        init_result = client.initialize()
        call_ms, text = client.call_tool(tool, arguments)
        peak_mb = client.peak_memory_mb()
    finally:
        client.close()
    e2e_ms = (time.perf_counter() - started) * 1000.0
    return {
        "e2e_ms": e2e_ms,
        "call_ms": call_ms,
        "text": text,
        "peak_mb": peak_mb,
        "init_result": init_result,
    }


def benchmark_mcp_initialize(
    binary: Path,
    corpus_root: Path,
    runs: int,
    timeout: int,
) -> tuple[dict[str, Any], dict[str, Any]]:
    case = {
        "id": "mcp_initialize",
        "tool": "mcp",
        "mode": "initialize handshake (fresh server)",
        "commandLabel": "serve --mcp --root . -> initialize -> notifications/initialized",
        "family": "mcp",
        "baseline": True,
        "note": (
            "Fresh server per run; includes process spawn, initialize, "
            "notifications/initialized, and shutdown."
        ),
    }
    captured: dict[str, Any] = {}
    # Warmup fresh server handshake.
    try:
        client = McpClient(binary, corpus_root, timeout)
        try:
            warm_init = client.initialize()
            client.peak_memory_mb()
            captured.update(warm_init)
        finally:
            client.close()
    except Exception as error:
        return failed_row(case, str(error)), captured

    times: list[float] = []
    peaks: list[float] = []
    codes: list[int] = []
    errors: list[str] = []
    for _ in range(max(1, runs)):
        started = time.perf_counter()
        client: McpClient | None = None
        try:
            client = McpClient(binary, corpus_root, timeout)
            init_result = client.initialize()
            peak_mb = client.peak_memory_mb()
            captured.update(init_result)
        except Exception as error:
            errors.append(str(error))
            if client is not None:
                client.close()
            continue
        finally:
            if client is not None:
                client.close()
        elapsed_ms = (time.perf_counter() - started) * 1000.0
        times.append(elapsed_ms)
        if peak_mb is not None:
            peaks.append(peak_mb)
        codes.append(0)
    row = finalize_timed_row(
        case,
        times,
        peaks,
        codes,
        errors,
        {"initializeRuns": len(times)},
    )
    return row, captured


def build_mcp_specs(
    binary: Path,
    rust_file: str,
) -> list[dict[str, Any]]:
    b = str(binary)
    return [
        {
            "id": "search",
            "cli_mode": f"search -a -F {TOKEN} src/rust src/java (multi-path)",
            "cli_command": [b, "-a", "-F", TOKEN, "src/rust", "src/java"],
            "cli_note": "Fresh CLI process per run; 100-result agent cap.",
            "mcp_tool": "search",
            "mcp_args": {
                "pattern": TOKEN,
                "paths": ["src/rust", "src/java"],
                "fixed_strings": True,
            },
        },
        {
            "id": "map",
            "cli_mode": "map --max-lines 120 --max-per-file 3",
            "cli_command": [b, "map", ".", "--max-lines", "120", "--max-per-file", "3"],
            "cli_note": "Fresh CLI process per run; fresh index.bin present.",
            "mcp_tool": "map",
            "mcp_args": {"path": ".", "max_lines": 120, "max_per_file": 3},
        },
        {
            "id": "sym",
            "cli_mode": "sym Service0 --path .",
            "cli_command": [b, "sym", "Service0", "--path", "."],
            "cli_note": "Exact symbol lookup, full body, fresh index.bin present.",
            "mcp_tool": "sym",
            "mcp_args": {"name": "Service0", "path": "."},
        },
        {
            "id": "impact",
            "cli_mode": "impact --depth 2 handle_request_0 (Rust)",
            "cli_command": [
                b,
                "impact",
                "handle_request_0",
                "--file",
                rust_file,
                "--depth",
                "2",
                ".",
            ],
            "cli_note": "Blast-radius analysis at depth 2 with a fresh index.bin.",
            "mcp_tool": "impact",
            "mcp_args": {
                "symbol": "handle_request_0",
                "file": rust_file,
                "depth": 2,
            },
        },
        {
            "id": "pack",
            "cli_mode": "pack --max-tokens 400",
            "cli_command": [
                b,
                "pack",
                "--query",
                PACK_QUERY,
                "--max-tokens",
                "400",
                ".",
            ],
            "cli_note": f"Context packing query: {PACK_QUERY}",
            "mcp_tool": "pack",
            "mcp_args": {"query": PACK_QUERY, "max_tokens": 400},
        },
        {
            "id": "memory",
            "cli_mode": "memory check <rust file>",
            "cli_command": [b, "memory", "check", rust_file],
            "cli_note": "Scoped memory check for one Rust file.",
            "mcp_tool": "memory",
            "mcp_args": {"action": "check", "paths": [rust_file]},
        },
    ]


def benchmark_mcp_tool(
    binary: Path,
    corpus_root: Path,
    spec: dict[str, Any],
    runs: int,
    timeout: int,
    captured_init: dict[str, Any],
) -> list[dict[str, Any]]:
    rows: list[dict[str, Any]] = []
    tool_id = spec["id"]
    cli_id = f"cli_{tool_id}"
    cli_case = {
        "id": cli_id,
        "tool": "ripseek",
        "mode": spec["cli_mode"],
        "command": spec["cli_command"],
        "commandLabel": " ".join(str(part) for part in spec["cli_command"]),
        "family": f"mcp_{tool_id}",
        "baseline": True,
        "note": spec.get("cli_note"),
    }
    rows.append(
        benchmark_feature_case(
            cli_case,
            corpus_root,
            runs,
            timeout,
            warmups=1,
            extract=output_bytes_extra,
        )
    )

    first_case = {
        "id": f"mcp_{tool_id}_first",
        "tool": "mcp",
        "mode": f"{tool_id} first call (fresh server, spawn+init+call)",
        "commandLabel": (
            f"serve --mcp --root . -> initialize -> tools/call {spec['mcp_tool']}"
        ),
        "family": f"mcp_{tool_id}",
        "baseline": False,
        "compareTo": cli_id,
        "note": "Fresh server per run; end-to-end includes spawn, initialize, and the first call.",
    }
    # Discarded fresh-server warmup.
    try:
        warm_result = run_mcp_fresh_tool(
            binary, corpus_root, timeout, spec["mcp_tool"], spec["mcp_args"]
        )
        captured_init.update(warm_result.get("init_result") or {})
    except Exception as error:
        rows.append(failed_row(first_case, str(error)))
    else:
        first_times: list[float] = []
        call_times: list[float] = []
        first_peaks: list[float] = []
        first_codes: list[int] = []
        first_errors: list[str] = []
        last_text: str | None = None
        for _ in range(runs):
            try:
                outcome = run_mcp_fresh_tool(
                    binary,
                    corpus_root,
                    timeout,
                    spec["mcp_tool"],
                    spec["mcp_args"],
                )
            except Exception as error:
                first_errors.append(str(error))
                continue
            captured_init.update(outcome.get("init_result") or {})
            first_times.append(outcome["e2e_ms"])
            call_times.append(outcome["call_ms"])
            if outcome.get("peak_mb") is not None:
                first_peaks.append(outcome["peak_mb"])
            first_codes.append(0)
            last_text = outcome.get("text", "")
        call_median = (
            round(statistics.median(call_times), 2) if call_times else None
        )
        extra: dict[str, Any] = {
            "firstCallOnlyMs": call_median,
            "e2eIncludesSpawnInit": True,
            "note": (
                "Fresh server per run; end-to-end includes spawn + initialize + "
                f"first call. Call-only median: {call_median} ms."
            ),
        }
        if last_text is not None:
            extra["outputBytes"] = len(last_text.encode("utf-8"))
        rows.append(
            finalize_timed_row(
                first_case,
                first_times,
                first_peaks,
                first_codes,
                first_errors,
                extra,
            )
        )

    warm_case = {
        "id": f"mcp_{tool_id}_warm",
        "tool": "mcp",
        "mode": f"{tool_id} warm call (repeated, initialized server)",
        "commandLabel": (
            f"initialized serve --mcp --root . -> repeated tools/call {spec['mcp_tool']}"
        ),
        "family": f"mcp_{tool_id}",
        "baseline": False,
        "compareTo": cli_id,
        "note": "One initialized server; one warmup call discarded; repeated tools/call latency excludes spawn/initialize.",
    }
    client: McpClient | None = None
    try:
        client, init_result = start_mcp_server(binary, corpus_root, timeout)
        captured_init.update(init_result)
        # Discard one call to warm the index/AST caches.
        client.call_tool(spec["mcp_tool"], spec["mcp_args"])
        warm_times: list[float] = []
        warm_peaks: list[float] = []
        warm_codes: list[int] = []
        warm_errors: list[str] = []
        last_text = ""
        for _ in range(runs):
            call_ms, text = client.call_tool(spec["mcp_tool"], spec["mcp_args"])
            warm_times.append(call_ms)
            warm_codes.append(0)
            last_text = text
        peak_mb = client.peak_memory_mb()
        if peak_mb is not None:
            warm_peaks.append(peak_mb)
        extra = {
            "callOnly": True,
            "outputBytes": len(last_text.encode("utf-8")),
        }
        rows.append(
            finalize_timed_row(
                warm_case,
                warm_times,
                warm_peaks,
                warm_codes,
                warm_errors,
                extra,
            )
        )
    except Exception as error:
        rows.append(failed_row(warm_case, str(error)))
    finally:
        if client is not None:
            client.close()
    return rows


def benchmark_mcp_read(
    binary: Path,
    corpus_root: Path,
    targets: Sequence[str],
    runs: int,
    timeout: int,
    captured_init: dict[str, Any],
) -> list[dict[str, Any]]:
    rows: list[dict[str, Any]] = []
    cli_session = "bench-mcp-cli"
    mcp_session = "bench-mcp"
    cli_session_path = read_session_path(corpus_root, cli_session)
    mcp_session_path = read_session_path(corpus_root, mcp_session)
    cli_command = [str(binary), "read", "--session", cli_session, *targets]

    cli_fresh_case = {
        "id": "cli_read",
        "tool": "ripseek",
        "mode": f"read --session <{len(targets)} targets> (fresh, full content)",
        "command": cli_command,
        "commandLabel": "read --session bench-mcp-cli <targets>",
        "family": "mcp_read",
        "baseline": True,
        "note": "Fresh CLI process and freshly reset session; full content.",
    }
    rows.append(
        benchmark_feature_case(
            cli_fresh_case,
            corpus_root,
            runs,
            timeout,
            warmups=1,
            prepare=lambda: remove_file(cli_session_path),
            extract=lambda result: {
                **output_bytes_extra(result),
                "returnedUnchangedStub": "unchanged @" in result.stdout_text,
            },
        )
    )

    cli_stub_case = {
        "id": "cli_read_unchanged",
        "tool": "ripseek",
        "mode": f"read --session <{len(targets)} targets> (unchanged @hash stub, fresh CLI)",
        "command": cli_command,
        "commandLabel": "read --session bench-mcp-cli <targets> (second read)",
        "family": "mcp_read_stub",
        "baseline": True,
        "note": "Fresh CLI process; same session now returns unchanged @<hash> stubs.",
    }

    # Seed the CLI session so fresh CLI invocations time the unchanged stub.
    remove_file(cli_session_path)
    seed = run_capture_once(cli_command, corpus_root, timeout)
    if not seed.ok or seed.code != 0 or not cli_session_path.exists():
        seed_error = (
            capture_failure_message(seed, 0)
            if (not seed.ok or seed.code != 0)
            else "CLI read session file was not created"
        )
        rows.append(failed_row(cli_stub_case, seed_error))
    else:
        rows.append(
            benchmark_feature_case(
                cli_stub_case,
                corpus_root,
                runs,
                timeout,
                warmups=1,
                extract=lambda result: {
                    **output_bytes_extra(result),
                    "returnedUnchangedStub": "unchanged @" in result.stdout_text,
                },
            )
        )

    mcp_args = {"targets": list(targets), "session": mcp_session}
    first_case = {
        "id": "mcp_read_first",
        "tool": "mcp",
        "mode": "read --session first call (fresh server, spawn+init+call)",
        "commandLabel": (
            "serve --mcp --root . -> initialize -> tools/call read --session"
        ),
        "family": "mcp_read",
        "baseline": False,
        "compareTo": "cli_read",
        "note": "Fresh server and freshly reset session; returns full content.",
    }
    try:
        remove_file(mcp_session_path)
        warm_result = run_mcp_fresh_tool(
            binary, corpus_root, timeout, "read", mcp_args
        )
        if "unchanged @" in warm_result.get("text", ""):
            raise McpError("first MCP read unexpectedly returned an unchanged stub")
        captured_init.update(warm_result.get("init_result") or {})
    except Exception as error:
        rows.append(failed_row(first_case, str(error)))
    else:
        first_times: list[float] = []
        call_times: list[float] = []
        first_peaks: list[float] = []
        first_codes: list[int] = []
        first_errors: list[str] = []
        last_text: str | None = None
        for _ in range(runs):
            remove_file(mcp_session_path)
            try:
                outcome = run_mcp_fresh_tool(
                    binary, corpus_root, timeout, "read", mcp_args
                )
            except Exception as error:
                first_errors.append(str(error))
                continue
            text = outcome.get("text", "")
            if "unchanged @" in text:
                first_errors.append(
                    "first MCP read unexpectedly returned an unchanged stub"
                )
                continue
            captured_init.update(outcome.get("init_result") or {})
            first_times.append(outcome["e2e_ms"])
            call_times.append(outcome["call_ms"])
            if outcome.get("peak_mb") is not None:
                first_peaks.append(outcome["peak_mb"])
            first_codes.append(0)
            last_text = text
        call_median = (
            round(statistics.median(call_times), 2) if call_times else None
        )
        extra: dict[str, Any] = {
            "firstCallOnlyMs": call_median,
            "e2eIncludesSpawnInit": True,
            "returnedUnchangedStub": False,
            "note": (
                "Fresh server and reset session; end-to-end includes spawn + "
                f"initialize + first call. Call-only median: {call_median} ms."
            ),
        }
        if last_text is not None:
            extra["outputBytes"] = len(last_text.encode("utf-8"))
        rows.append(
            finalize_timed_row(
                first_case,
                first_times,
                first_peaks,
                first_codes,
                first_errors,
                extra,
            )
        )

    warm_case = {
        "id": "mcp_read_warm",
        "tool": "mcp",
        "mode": "read --session warm call (initialized server, unchanged @hash stub)",
        "commandLabel": (
            "initialized serve --mcp --root . -> repeated tools/call read --session"
        ),
        "family": "mcp_read_stub",
        "baseline": False,
        "compareTo": "cli_read_unchanged",
        "note": (
            "Warm MCP read returns the unchanged @<hash> stub, not full content; "
            "compare with the CLI unchanged-stub row."
        ),
    }
    client: McpClient | None = None
    try:
        remove_file(mcp_session_path)
        client, init_result = start_mcp_server(binary, corpus_root, timeout)
        captured_init.update(init_result)
        _, first_text = client.call_tool("read", mcp_args)
        if "unchanged @" in first_text:
            raise McpError("first MCP read unexpectedly returned an unchanged stub")
        _, warmup_text = client.call_tool("read", mcp_args)
        if "unchanged @" not in warmup_text:
            raise McpError("second MCP read did not return an unchanged @<hash> stub")
        warm_times: list[float] = []
        warm_peaks: list[float] = []
        warm_codes: list[int] = []
        warm_errors: list[str] = []
        last_stub = warmup_text
        for _ in range(runs):
            call_ms, text = client.call_tool("read", mcp_args)
            if "unchanged @" not in text:
                warm_errors.append(
                    "warm MCP read did not return an unchanged @<hash> stub"
                )
                continue
            warm_times.append(call_ms)
            warm_codes.append(0)
            last_stub = text
        peak_mb = client.peak_memory_mb()
        if peak_mb is not None:
            warm_peaks.append(peak_mb)
        hashes = list(
            dict.fromkeys(re.findall(r"unchanged @([0-9a-fA-F]+)", last_stub))
        )
        stub_bytes = len(last_stub.encode("utf-8"))
        extra = {
            "callOnly": True,
            "returnsUnchangedStub": True,
            "outputBytes": stub_bytes,
            "stubBytes": stub_bytes,
            "stubHashes": hashes,
        }
        rows.append(
            finalize_timed_row(
                warm_case,
                warm_times,
                warm_peaks,
                warm_codes,
                warm_errors,
                extra,
            )
        )
    except Exception as error:
        rows.append(failed_row(warm_case, str(error)))
    finally:
        if client is not None:
            client.close()

    # Remove the CLI baseline row if seeding failed and it was appended twice.
    filtered: list[dict[str, Any]] = []
    seen_ids: set[str] = set()
    for row in rows:
        if row["id"] in seen_ids:
            continue
        seen_ids.add(row["id"])
        filtered.append(row)
    return filtered


def benchmark_mcp_suite(
    binary: Path,
    corpus_root: Path,
    rust_file: str,
    delta_targets: Sequence[str],
    runs: int,
    startup_runs: int,
    timeout: int,
) -> tuple[list[dict[str, Any]], dict[str, Any]]:
    captured_init: dict[str, Any] = {}
    initialize_row, init_capture = benchmark_mcp_initialize(
        binary, corpus_root, startup_runs, timeout
    )
    captured_init.update(init_capture)
    rows: list[dict[str, Any]] = [initialize_row]
    cli_equivalents: dict[str, str] = {
        "initialize": "serve --mcp --root . + JSON-RPC initialize"
    }
    specs = build_mcp_specs(binary, rust_file)
    for spec in specs:
        cli_equivalents[spec["id"]] = " ".join(
            str(part) for part in spec["cli_command"]
        )
        rows.extend(
            benchmark_mcp_tool(
                binary,
                corpus_root,
                spec,
                runs,
                timeout,
                captured_init,
            )
        )
    rows.extend(
        benchmark_mcp_read(
            binary,
            corpus_root,
            delta_targets,
            runs,
            timeout,
            captured_init,
        )
    )
    server_info = captured_init.get("serverInfo")
    summary = {
        "protocolVersion": MCP_PROTOCOL_VERSION,
        "serverInfo": server_info if isinstance(server_info, dict) else None,
        "transport": "newline-delimited JSON-RPC over stdio",
        "initializeRuns": startup_runs,
        "firstCallMode": (
            "fresh server per run; medianMs is end-to-end spawn + initialize + "
            "tools/call + shutdown; firstCallOnlyMs is call-only"
        ),
        "warmCallMode": (
            "one initialized server; one warmup call discarded; medianMs is "
            "tools/call latency only"
        ),
        "readNote": (
            "Warm MCP read calls return the unchanged @<hash> stub; compare "
            "mcp_read_warm with cli_read_unchanged."
        ),
        "cliEquivalents": cli_equivalents,
    }
    return rows, summary


# ---------------------------------------------------------------------------
# Run mode
# ---------------------------------------------------------------------------


def utc_now() -> str:
    return datetime.now(timezone.utc).replace(microsecond=0).isoformat().replace("+00:00", "Z")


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


# ---------------------------------------------------------------------------
# Summary + Markdown rendering
# ---------------------------------------------------------------------------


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
        Path(__file__).with_name("legacy-benchmarks.json"),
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


# ---------------------------------------------------------------------------
# CLI
# ---------------------------------------------------------------------------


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
            "Optional ripseek binary built before b4462bf (for example v1.1.0) "
            "used to measure index edges and index.bin size before "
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


if __name__ == "__main__":
    raise SystemExit(main())
