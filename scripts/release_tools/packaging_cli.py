#!/usr/bin/env python3
"""Command-line interface for release packaging and manifest validation."""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

from . import packaging
from .common import write_lf


def run_pack(args: argparse.Namespace) -> int:
    metadata = packaging.build_release_artifacts(
        Path(args.windows_exe),
        Path(args.macos_arm64),
        Path(args.linux_x64),
        Path(args.out_dir),
    )
    for key, entry in metadata.items():
        print(f"{entry['asset']}: {entry['sha256']} ({entry['size']} bytes) [{key}]")

    metadata_path = (
        Path(args.metadata)
        if args.metadata
        else Path(args.out_dir) / "release-assets.json"
    )
    metadata_path.parent.mkdir(parents=True, exist_ok=True)
    write_lf(metadata_path, json.dumps(metadata, indent=2) + "\n")
    print(f"Wrote {metadata_path}")
    return 0


def _load_metadata(path_text: str) -> dict:
    metadata_path = Path(path_text)
    if not metadata_path.is_file():
        raise ValueError(f"release metadata not found: {metadata_path}")
    try:
        metadata = json.loads(metadata_path.read_text(encoding="utf-8"))
    except json.JSONDecodeError as exc:
        raise ValueError(f"release metadata is not valid JSON: {exc}") from exc
    if not isinstance(metadata, dict):
        raise ValueError("release metadata must contain a JSON object")
    return metadata


def run_render(args: argparse.Namespace) -> int:
    if not args.scoop and not args.homebrew and not args.winget_dir:
        print(
            "error: specify at least one of --scoop, --homebrew, or --winget-dir",
            file=sys.stderr,
        )
        return 2

    try:
        metadata = _load_metadata(args.metadata)
    except ValueError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1

    if args.scoop:
        scoop_path = Path(args.scoop)
        write_lf(scoop_path, packaging.render_scoop(args.version, metadata))
        print(f"Updated {scoop_path}")

    if args.homebrew:
        homebrew_path = Path(args.homebrew)
        write_lf(homebrew_path, packaging.render_homebrew(args.version, metadata))
        print(f"Updated {homebrew_path}")

    if args.winget_dir:
        try:
            rendered = packaging.render_winget(args.version, metadata)
        except ValueError as exc:
            print(f"error: {exc}", file=sys.stderr)
            return 1
        winget_dir = Path(args.winget_dir)
        for filename, content in rendered.items():
            destination = winget_dir / filename
            write_lf(destination, content)
            print(f"Updated {destination}")
    return 0


def run_validate(args: argparse.Namespace) -> int:
    explicit_targets = any((args.scoop, args.homebrew, args.winget_dir))
    scoop = (
        Path(args.scoop)
        if args.scoop
        else (None if explicit_targets else packaging.DEFAULT_SCOOP_PATH)
    )
    homebrew = (
        Path(args.homebrew)
        if args.homebrew
        else (None if explicit_targets else packaging.DEFAULT_HOMEBREW_PATH)
    )
    winget_dir = (
        Path(args.winget_dir)
        if args.winget_dir
        else (None if explicit_targets else packaging.DEFAULT_WINGET_DIR)
    )

    metadata = None
    if args.metadata:
        try:
            metadata = _load_metadata(args.metadata)
        except ValueError as exc:
            print(f"error: {exc}", file=sys.stderr)
            return 1

    failures = packaging.validate_manifests(
        scoop=scoop,
        homebrew=homebrew,
        winget_dir=winget_dir,
        expected_version=args.version,
        metadata=metadata,
    )
    if failures:
        print("Packaging manifest validation failed:", file=sys.stderr)
        for failure in failures:
            print(f"- {failure}", file=sys.stderr)
        return 1

    targets = [
        label
        for label, enabled in (
            ("Scoop", scoop is not None),
            ("Homebrew", homebrew is not None),
            ("Winget", winget_dir is not None),
        )
        if enabled
    ]
    print(f"Packaging manifests are valid: {', '.join(targets)}")
    return 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    subparsers = parser.add_subparsers(dest="command", required=True)

    pack_parser = subparsers.add_parser(
        "pack", help="Create release archives, raw asset copies, and checksums"
    )
    pack_parser.add_argument("--windows-exe", required=True)
    pack_parser.add_argument("--macos-arm64", required=True)
    pack_parser.add_argument("--linux-x64", required=True)
    pack_parser.add_argument("--out-dir", required=True)
    pack_parser.add_argument("--metadata")
    pack_parser.set_defaults(func=run_pack)

    render_parser = subparsers.add_parser(
        "render", help="Render Scoop, Homebrew, and/or Winget manifests"
    )
    render_parser.add_argument("--version", required=True)
    render_parser.add_argument("--metadata", required=True)
    render_parser.add_argument("--scoop")
    render_parser.add_argument("--homebrew")
    render_parser.add_argument(
        "--winget-dir", help="Directory for the three Winget manifest files"
    )
    render_parser.set_defaults(func=run_render)

    validate_parser = subparsers.add_parser(
        "validate", help="Validate Scoop, Homebrew, and Winget manifests"
    )
    validate_parser.add_argument("--scoop", help="Scoop manifest path")
    validate_parser.add_argument("--homebrew", help="Homebrew formula path")
    validate_parser.add_argument("--winget-dir", help="Directory with Winget manifests")
    validate_parser.add_argument(
        "--version", help="Expected package version (defaults to no version check)"
    )
    validate_parser.add_argument(
        "--metadata", help="Optional release-assets.json to verify checksums/URLs"
    )
    validate_parser.set_defaults(func=run_validate)

    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    return args.func(args)


if __name__ == "__main__":
    raise SystemExit(main())
