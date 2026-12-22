#!/usr/bin/env python3
"""Keep ripseek version metadata in sync with Cargo.toml.

Cargo.toml [package].version is the single source of truth. The website reads
that version at build time, and this script keeps the remaining checked-in
metadata (server.json and release notes) consistent.

Commands:
  show    Print the current version from Cargo.toml.
  sync    Update server.json versions to match Cargo.toml.
  check   Validate server.json (and optionally a git tag / release notes).
  bump    Update Cargo.toml and server.json to a new version.
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path
from typing import Iterable

ROOT = Path(__file__).resolve().parent.parent
CARGO_TOML = ROOT / "Cargo.toml"
SERVER_JSON = ROOT / "server.json"
RELEASES_TS = ROOT / "site" / "src" / "data" / "releases.ts"
RELEASES_DOC = ROOT / "site" / "src" / "content" / "docs" / "docs" / "releases.md"
STATUS_DOC = ROOT / "site" / "src" / "content" / "docs" / "docs" / "status.md"
CHANGELOG = ROOT / "CHANGELOG.md"

VERSION_RE = re.compile(
    r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)"
    r"(?:-((?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*)"
    r"(?:\.(?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*))*))?"
    r"(?:\+([0-9a-zA-Z-]+(?:\.[0-9a-zA-Z-]+)*))?$"
)


def read_raw(path: Path) -> str:
    """Read text without newline translation so edits preserve CRLF/LF."""
    with path.open("r", encoding="utf-8", newline="") as handle:
        return handle.read()


def write_raw(path: Path, text: str) -> None:
    with path.open("w", encoding="utf-8", newline="") as handle:
        handle.write(text)


def split_line_ending(line: str) -> tuple[str, str]:
    if line.endswith("\r\n"):
        return line[:-2], "\r\n"
    if line.endswith("\n"):
        return line[:-1], "\n"
    if line.endswith("\r"):
        return line[:-1], "\r"
    return line, ""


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


def read_cargo_version() -> str:
    lines = read_raw(CARGO_TOML).splitlines(keepends=True)
    index = package_version_line_index(lines)
    content, _ = split_line_ending(lines[index])
    match = re.match(r"^(\s*version\s*=\s*\")([^\"]+)(\".*)$", content)
    if not match:
        raise ValueError("Could not parse [package].version in Cargo.toml")
    return match.group(2)


def write_cargo_version(version: str) -> bool:
    raw = read_raw(CARGO_TOML)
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
    write_raw(CARGO_TOML, "".join(lines))
    return True


def load_server_json() -> dict:
    try:
        data = json.loads(read_raw(SERVER_JSON))
    except FileNotFoundError as exc:
        raise ValueError("server.json is missing") from exc
    except json.JSONDecodeError as exc:
        raise ValueError(f"server.json is not valid JSON: {exc}") from exc
    if not isinstance(data, dict):
        raise ValueError("server.json must contain a JSON object")
    return data


def sync_server_json(version: str) -> bool:
    raw = read_raw(SERVER_JSON)
    data = load_server_json()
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
    write_raw(SERVER_JSON, rendered.replace("\n", newline))
    return True


def validate_version(version: str, label: str = "version") -> list[str]:
    if not VERSION_RE.match(version):
        return [f"{label} {version!r} is not a valid SemVer version (expected X.Y.Z)"]
    return []


def check_server_json(version: str) -> list[str]:
    failures: list[str] = []
    try:
        data = load_server_json()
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


def check_release_metadata(version: str) -> list[str]:
    failures: list[str] = []
    expected_tag = f"v{version}"

    releases_text = read_raw(RELEASES_TS)
    first_version = re.search(
        r"releasesData\b.*?\bversion:\s*['\"]([^'\"]+)['\"]",
        releases_text,
        re.DOTALL,
    )
    if not first_version or first_version.group(1) != expected_tag:
        failures.append(
            f"site/src/data/releases.ts: latest release entry must have version {expected_tag!r}"
        )

    releases_doc = read_raw(RELEASES_DOC)
    if f"## Latest release: {expected_tag}" not in releases_doc:
        failures.append(
            f"site/src/content/docs/docs/releases.md: missing '## Latest release: {expected_tag}'"
        )

    status_doc = read_raw(STATUS_DOC)
    if f"**Latest published release:** {expected_tag}" not in status_doc:
        failures.append(
            "site/src/content/docs/docs/status.md: "
            f"missing '**Latest published release:** {expected_tag}'"
        )

    changelog = read_raw(CHANGELOG)
    if not re.search(rf"^##\s+v?{re.escape(version)}\b", changelog, re.MULTILINE):
        failures.append(f"CHANGELOG.md: missing '## v{version}' section")

    return failures


def run_check(args: argparse.Namespace) -> int:
    failures: list[str] = []
    try:
        version = read_cargo_version()
    except ValueError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1

    failures.extend(validate_version(version, "Cargo.toml version"))

    if args.tag is not None:
        tag_version = args.tag[1:] if args.tag.startswith("v") else args.tag
        if tag_version != version:
            failures.append(
                f"tag {args.tag!r} does not match Cargo.toml version {version!r} "
                f"(expected tag v{version})"
            )

    failures.extend(check_server_json(version))

    if args.release:
        failures.extend(check_release_metadata(version))

    if failures:
        print("Version metadata check failed:", file=sys.stderr)
        for failure in failures:
            print(f"- {failure}", file=sys.stderr)
        return 1

    suffix = " (including release notes)" if args.release else ""
    print(f"Version metadata is consistent: v{version}{suffix}")
    return 0


def print_failures(failures: Iterable[str]) -> None:
    for failure in failures:
        print(f"- {failure}", file=sys.stderr)


def run_sync(_args: argparse.Namespace) -> int:
    try:
        version = read_cargo_version()
    except ValueError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1

    failures = validate_version(version, "Cargo.toml version")
    if failures:
        print_failures(failures)
        return 1

    changed = sync_server_json(version)
    if changed:
        print(f"Updated server.json to {version}")
    else:
        print(f"server.json is already at {version}")
    return 0


def run_bump(args: argparse.Namespace) -> int:
    version = args.version
    failures = validate_version(version)
    if failures:
        print_failures(failures)
        return 1

    # Validate server.json before touching Cargo.toml so a corrupt or missing
    # server.json cannot leave the bump half-applied.
    try:
        load_server_json()
    except ValueError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1

    cargo_changed = write_cargo_version(version)
    server_changed = sync_server_json(version)

    if cargo_changed:
        print(f"Updated Cargo.toml to {version}")
    else:
        print(f"Cargo.toml is already at {version}")
    if server_changed:
        print(f"Updated server.json to {version}")

    print("Website current-version references read Cargo.toml automatically.")
    print()

    release_failures = check_release_metadata(version)
    if release_failures:
        print("Remaining release metadata to update:", file=sys.stderr)
        print_failures(release_failures)
        print(
            f"\nAfter updating those files, run: python scripts/version.py check --release --tag v{version}",
            file=sys.stderr,
        )
        return 0

    print(
        f"Release metadata is ready. Commit, then tag and push v{version} "
        "to publish."
    )
    return 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Keep ripseek version metadata in sync with Cargo.toml."
    )
    subparsers = parser.add_subparsers(dest="command", required=True)

    subparsers.add_parser("show", help="Print the current Cargo.toml version")
    subparsers.add_parser("sync", help="Sync server.json from Cargo.toml")
    subparsers.add_parser(
        "check", help="Validate version metadata, tag, and optional release notes"
    )
    check_parser = subparsers.choices["check"]
    check_parser.add_argument(
        "--tag",
        help="Git tag to compare with Cargo.toml (for example v1.2.0)",
    )
    check_parser.add_argument(
        "--release",
        action="store_true",
        help="Also require release notes/docs entries for the current version",
    )

    bump_parser = subparsers.add_parser(
        "bump", help="Update Cargo.toml and server.json to a new version"
    )
    bump_parser.add_argument("version", help="New version (for example 1.3.0)")

    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)

    if args.command == "show":
        try:
            print(read_cargo_version())
        except ValueError as exc:
            print(f"error: {exc}", file=sys.stderr)
            return 1
        return 0
    if args.command == "sync":
        return run_sync(args)
    if args.command == "check":
        return run_check(args)
    if args.command == "bump":
        return run_bump(args)

    parser.print_help()
    return 2


if __name__ == "__main__":
    raise SystemExit(main())
