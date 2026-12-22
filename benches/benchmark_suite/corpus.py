"""Deterministic mixed-heavy-v1 corpus generation and inspection."""

from __future__ import annotations

import json
import os
import random
import shutil
from pathlib import Path
from typing import Any, Sequence

from .common import utc_now, write_text
from .constants import (
    CONFIG_EXTENSIONS,
    IGNORED_DIR_NAMES,
    LANGUAGE_ORDER,
    LINE_COUNTS,
    SOURCE_EXTENSIONS,
    TOKEN,
)
from .models import CorpusConfig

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
