#!/usr/bin/env python3
"""Version metadata helpers for ripseek.

``Cargo.toml`` ``[package].version`` is the single source of truth. The website
reads that version at build time, and these helpers keep the remaining
checked-in metadata (``server.json`` and release notes) consistent.
"""

from __future__ import annotations

import json
import re
from pathlib import Path

from .common import (
    VERSION_RE,
    read_raw,
    split_line_ending,
    write_raw,
)

ROOT = Path(__file__).resolve().parents[2]
CARGO_TOML = ROOT / "Cargo.toml"
SERVER_JSON = ROOT / "server.json"
RELEASES_TS = ROOT / "site" / "src" / "data" / "releases.ts"
RELEASES_DOC = ROOT / "site" / "src" / "content" / "docs" / "docs" / "releases.md"
STATUS_DOC = ROOT / "site" / "src" / "content" / "docs" / "docs" / "status.md"
CHANGELOG = ROOT / "CHANGELOG.md"


def package_version_line_index(lines: list[str]) -> int:
    in_package = False
    for index, line in enumerate(lines):
        content, _ = split_line_ending(line)
        stripped = content.strip()
        if stripped.startswith("[") and stripped.endswith("]"):
            in_package = stripped == "[package]"
            continue
        if in_package and re.match(r"^\s*version\s*=\s*\"[^\"]+\"", content):
            return index
    raise ValueError("Could not find [package].version in Cargo.toml")


def read_cargo_version(path: Path | None = None) -> str:
    path = path or CARGO_TOML
    lines = read_raw(path).splitlines(keepends=True)
    index = package_version_line_index(lines)
    content, _ = split_line_ending(lines[index])
    match = re.match(r"^(\s*version\s*=\s*\")([^\"]+)(\".*)$", content)
    if not match:
        raise ValueError("Could not parse [package].version in Cargo.toml")
    return match.group(2)


def write_cargo_version(version: str, path: Path | None = None) -> bool:
    path = path or CARGO_TOML
    raw = read_raw(path)
    lines = raw.splitlines(keepends=True)
    index = package_version_line_index(lines)
    content, ending = split_line_ending(lines[index])
    match = re.match(r"^(\s*version\s*=\s*\")([^\"]+)(\".*)$", content)
    if not match:
        raise ValueError("Could not parse [package].version in Cargo.toml")
    updated = f"{match.group(1)}{version}{match.group(3)}"
    if updated == content:
        return False
    lines[index] = updated + ending
    write_raw(path, "".join(lines))
    return True


def load_server_json(path: Path | None = None) -> dict:
    path = path or SERVER_JSON
    try:
        data = json.loads(read_raw(path))
    except FileNotFoundError as exc:
        raise ValueError("server.json is missing") from exc
    except json.JSONDecodeError as exc:
        raise ValueError(f"server.json is not valid JSON: {exc}") from exc
    if not isinstance(data, dict):
        raise ValueError("server.json must contain a JSON object")
    return data


def sync_server_json(version: str, path: Path | None = None) -> bool:
    path = path or SERVER_JSON
    data = load_server_json(path)
    raw = read_raw(path)
    changed = False

    if data.get("version") != version:
        data["version"] = version
        changed = True

    packages = data.get("packages")
    if isinstance(packages, list):
        for package in packages:
            if isinstance(package, dict) and package.get("version") != version:
                package["version"] = version
                changed = True

    if not changed:
        return False

    newline = "\r\n" if "\r\n" in raw else "\n"
    rendered = json.dumps(data, indent=2, ensure_ascii=False)
    if raw.endswith(("\n", "\r")):
        rendered += "\n"
    write_raw(path, rendered.replace("\n", newline))
    return True


def validate_version(version: str, label: str = "version") -> list[str]:
    if not VERSION_RE.match(version):
        return [f"{label} {version!r} is not a valid SemVer version (expected X.Y.Z)"]
    return []


def check_server_json(version: str, path: Path | None = None) -> list[str]:
    failures: list[str] = []
    try:
        data = load_server_json(path)
    except ValueError as exc:
        return [str(exc)]

    if data.get("version") != version:
        failures.append(
            f"server.json top-level version is {data.get('version')!r}, expected {version!r} "
            "(run: python scripts/version.py sync)"
        )

    packages = data.get("packages")
    if isinstance(packages, list):
        for index, package in enumerate(packages):
            if not isinstance(package, dict):
                failures.append(f"server.json packages[{index}] must be an object")
                continue
            if package.get("version") != version:
                failures.append(
                    f"server.json packages[{index}].version is {package.get('version')!r}, "
                    f"expected {version!r} (run: python scripts/version.py sync)"
                )
    return failures


def check_release_metadata(
    version: str,
    *,
    releases_ts: Path | None = None,
    releases_doc: Path | None = None,
    status_doc: Path | None = None,
    changelog: Path | None = None,
) -> list[str]:
    releases_ts = releases_ts or RELEASES_TS
    releases_doc = releases_doc or RELEASES_DOC
    status_doc = status_doc or STATUS_DOC
    changelog = changelog or CHANGELOG
    failures: list[str] = []
    expected_tag = f"v{version}"

    releases_text = read_raw(releases_ts)
    first_version = re.search(
        r"releasesData\b.*?\bversion:\s*['\"]([^'\"]+)['\"]",
        releases_text,
        re.DOTALL,
    )
    if not first_version or first_version.group(1) != expected_tag:
        failures.append(
            f"site/src/data/releases.ts: latest release entry must have version {expected_tag!r}"
        )

    releases_doc_text = read_raw(releases_doc)
    if f"## Latest release: {expected_tag}" not in releases_doc_text:
        failures.append(
            f"site/src/content/docs/docs/releases.md: missing '## Latest release: {expected_tag}'"
        )

    status_doc_text = read_raw(status_doc)
    if f"**Latest published release:** {expected_tag}" not in status_doc_text:
        failures.append(
            "site/src/content/docs/docs/status.md: "
            f"missing '**Latest published release:** {expected_tag}'"
        )

    changelog_text = read_raw(changelog)
    if not re.search(rf"^##\s+v?{re.escape(version)}\b", changelog_text, re.MULTILINE):
        failures.append(f"CHANGELOG.md: missing '## v{version}' section")

    return failures
