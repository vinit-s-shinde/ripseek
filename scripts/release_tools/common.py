#!/usr/bin/env python3
"""Shared helpers for repository release automation."""

from __future__ import annotations

import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

VERSION_RE = re.compile(
    r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)"
    r"(?:-((?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*)"
    r"(?:\.(?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*))*))?"
    r"(?:\+([0-9a-zA-Z-]+(?:\.[0-9a-zA-Z-]+)*))?$"
)
HEX_SHA256_RE = re.compile(r"^[0-9a-fA-F]{64}$")


def read_raw(path: Path) -> str:
    """Read text without newline translation so edits preserve CRLF/LF."""
    with path.open("r", encoding="utf-8", newline="") as handle:
        return handle.read()


def write_raw(path: Path, text: str) -> None:
    with path.open("w", encoding="utf-8", newline="") as handle:
        handle.write(text)


def write_lf(path: Path, text: str) -> None:
    """Write deterministic LF newlines regardless of the host OS."""
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("w", encoding="utf-8", newline="\n") as handle:
        handle.write(text)


def split_line_ending(line: str) -> tuple[str, str]:
    if line.endswith("\r\n"):
        return line[:-2], "\r\n"
    if line.endswith("\n"):
        return line[:-1], "\n"
    if line.endswith("\r"):
        return line[:-1], "\r"
    return line, ""


def detect_newline(text: str) -> str:
    return "\r\n" if "\r\n" in text else "\n"


def normalize_newlines(text: str) -> str:
    return text.replace("\r\n", "\n").replace("\r", "\n")


def restore_newlines(text: str, newline: str) -> str:
    return normalize_newlines(text).replace("\n", newline)


def validate_version(version: str, label: str = "version") -> list[str]:
    if not VERSION_RE.match(version):
        return [f"{label} {version!r} is not a valid SemVer version (expected X.Y.Z)"]
    return []


def strip_v_prefix(version: str) -> str:
    return version[1:] if version.startswith("v") else version


def tag_for_version(version: str) -> str:
    return f"v{strip_v_prefix(version)}"


def slug_for_version(version: str) -> str:
    return "v" + strip_v_prefix(version).replace("-", "-").replace("+", "-").replace(".", "-")
