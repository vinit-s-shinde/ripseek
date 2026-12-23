#!/usr/bin/env python3
"""Command-line interface for ripseek version metadata.

Commands:
  show    Print the current version from Cargo.toml.
  sync    Update server.json versions to match Cargo.toml.
  check   Validate server.json (and optionally a git tag / release notes).
  bump    Update Cargo.toml and server.json to a new version.
"""

from __future__ import annotations

import argparse
import sys

from . import versioning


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


def run_check(args: argparse.Namespace) -> int:
    failures: list[str] = []
    try:
        version = versioning.read_cargo_version()
    except ValueError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1

    failures.extend(versioning.validate_version(version, "Cargo.toml version"))

    if args.tag is not None:
        tag_version = args.tag[1:] if args.tag.startswith("v") else args.tag
        if tag_version != version:
            failures.append(
                f"tag {args.tag!r} does not match Cargo.toml version {version!r} "
                f"(expected tag v{version})"
            )

    failures.extend(versioning.check_server_json(version))

    if args.release:
        failures.extend(versioning.check_release_metadata(version))

    if failures:
        print("Version metadata check failed:", file=sys.stderr)
        for failure in failures:
            print(f"- {failure}", file=sys.stderr)
        return 1

    suffix = " (including release notes)" if args.release else ""
    print(f"Version metadata is consistent: v{version}{suffix}")
    return 0


def run_sync(_args: argparse.Namespace) -> int:
    try:
        version = versioning.read_cargo_version()
    except ValueError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1

    failures = versioning.validate_version(version, "Cargo.toml version")
    if failures:
        for failure in failures:
            print(f"- {failure}", file=sys.stderr)
        return 1

    changed = versioning.sync_server_json(version)
    if changed:
        print(f"Updated server.json to {version}")
    else:
        print(f"server.json is already at {version}")
    return 0


def run_bump(args: argparse.Namespace) -> int:
    version = args.version
    failures = versioning.validate_version(version)
    if failures:
        for failure in failures:
            print(f"- {failure}", file=sys.stderr)
        return 1

    # Validate server.json before touching Cargo.toml so a corrupt or missing
    # server.json cannot leave the bump half-applied.
    try:
        versioning.load_server_json()
    except ValueError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1

    cargo_changed = versioning.write_cargo_version(version)
    server_changed = versioning.sync_server_json(version)

    if cargo_changed:
        print(f"Updated Cargo.toml to {version}")
    else:
        print(f"Cargo.toml is already at {version}")
    if server_changed:
        print(f"Updated server.json to {version}")

    print("Website current-version references read Cargo.toml automatically.")
    print()

    release_failures = versioning.check_release_metadata(version)
    if release_failures:
        print("Remaining release metadata to update:", file=sys.stderr)
        for failure in release_failures:
            print(f"- {failure}", file=sys.stderr)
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


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)

    if args.command == "show":
        try:
            print(versioning.read_cargo_version())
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
