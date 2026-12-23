#!/usr/bin/env python3
"""Build release archives and render Scoop/Homebrew packaging manifests.

The release workflow uses `pack` to create the release archives and record
their checksums, uploads those archives to the GitHub Release, and then uses
`render` to update `packaging/scoop/ripseek.json` and
`packaging/homebrew/ripseek.rb` (also synced to the Homebrew tap).
"""

from __future__ import annotations

import argparse
import gzip
import hashlib
import json
import shutil
import tarfile
import zipfile
from pathlib import Path

REPO = "vinit-s-shinde/ripseek"
HOMEPAGE = "https://ripseek.netlify.app"
LICENSE = "Apache-2.0"
DESCRIPTION = (
    "Blazing-fast file, symbol, and Tree-sitter AST search & structural editing "
    "CLI for developers and AI agents"
)
RELEASES_URL = f"https://github.com/{REPO}/releases/download"

WINDOWS_ZIP = "ripseek-windows-x86_64.zip"
MACOS_ARM64_TAR = "ripseek-aarch64-apple-darwin.tar.gz"
MACOS_X64_TAR = "ripseek-x86_64-apple-darwin.tar.gz"
LINUX_X64_TAR = "ripseek-x86_64-unknown-linux-gnu.tar.gz"


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def write_windows_zip(source: Path, destination: Path) -> None:
    """Archive ripseek.exe at the zip root for Scoop."""
    with zipfile.ZipFile(destination, "w", compression=zipfile.ZIP_DEFLATED) as archive:
        info = zipfile.ZipInfo("ripseek.exe", date_time=(2020, 1, 1, 0, 0, 0))
        info.compress_type = zipfile.ZIP_DEFLATED
        info.external_attr = 0o100644 << 16
        with source.open("rb") as src, archive.open(info, "w") as dst:
            shutil.copyfileobj(src, dst)


def write_unix_tar_gz(source: Path, destination: Path) -> None:
    """Archive the binary as an executable named `ripseek` for Homebrew."""
    with destination.open("wb") as raw:
        with gzip.GzipFile(filename="", mode="wb", fileobj=raw, mtime=0) as gz:
            with tarfile.open(fileobj=gz, mode="w") as archive:
                info = archive.gettarinfo(str(source), arcname="ripseek")
                info.type = tarfile.REGTYPE
                info.mode = 0o755
                info.uid = 0
                info.gid = 0
                info.uname = ""
                info.gname = ""
                info.mtime = 0
                with source.open("rb") as handle:
                    archive.addfile(info, handle)


def require_file(path: Path, label: str) -> None:
    if not path.is_file():
        raise SystemExit(f"error: {label} not found: {path}")


def run_pack(args: argparse.Namespace) -> int:
    windows_exe = Path(args.windows_exe)
    macos_arm64 = Path(args.macos_arm64)
    macos_x64 = Path(args.macos_x64)
    linux_x64 = Path(args.linux_x64)
    out_dir = Path(args.out_dir)

    require_file(windows_exe, "Windows executable")
    require_file(macos_arm64, "macOS arm64 executable")
    require_file(macos_x64, "macOS x86_64 executable")
    require_file(linux_x64, "Linux x86_64 executable")

    out_dir.mkdir(parents=True, exist_ok=True)

    archives = {
        "windows_zip": (WINDOWS_ZIP, lambda dst: write_windows_zip(windows_exe, dst)),
        "macos_arm64": (MACOS_ARM64_TAR, lambda dst: write_unix_tar_gz(macos_arm64, dst)),
        "macos_x64": (MACOS_X64_TAR, lambda dst: write_unix_tar_gz(macos_x64, dst)),
        "linux_x64": (LINUX_X64_TAR, lambda dst: write_unix_tar_gz(linux_x64, dst)),
    }

    metadata: dict[str, dict[str, object]] = {}
    for key, (name, build) in archives.items():
        destination = out_dir / name
        build(destination)
        metadata[key] = {
            "asset": name,
            "sha256": sha256_file(destination),
            "size": destination.stat().st_size,
        }
        print(f"{name}: {metadata[key]['sha256']} ({metadata[key]['size']} bytes)")

    # Keep the legacy raw asset names used by install.sh / install.ps1 and
    # cargo-binstall while adding the archives consumed by Scoop and Homebrew.
    shutil.copy2(windows_exe, out_dir / "ripseek.exe")
    shutil.copy2(macos_arm64, out_dir / "ripseek-macos")
    shutil.copy2(linux_x64, out_dir / "ripseek-linux")

    metadata_path = Path(args.metadata) if args.metadata else out_dir / "release-assets.json"
    metadata_path.parent.mkdir(parents=True, exist_ok=True)
    metadata_path.write_text(json.dumps(metadata, indent=2) + "\n", encoding="utf-8")
    print(f"Wrote {metadata_path}")
    return 0


def version_parts(version: str) -> tuple[str, str]:
    bare = version[1:] if version.startswith("v") else version
    return bare, f"v{bare}"


def render_scoop(version: str, metadata: dict[str, dict[str, object]]) -> str:
    bare, _ = version_parts(version)
    manifest = {
        "version": bare,
        "description": DESCRIPTION,
        "homepage": HOMEPAGE,
        "license": LICENSE,
        "url": f"{RELEASES_URL}/v{bare}/{WINDOWS_ZIP}",
        "hash": metadata["windows_zip"]["sha256"],
        "bin": "ripseek.exe",
        "checkver": {
            "github": f"https://github.com/{REPO}",
        },
        "autoupdate": {
            "url": f"{RELEASES_URL}/v$version/{WINDOWS_ZIP}",
        },
    }
    return json.dumps(manifest, indent=2, ensure_ascii=False) + "\n"


def render_homebrew(version: str, metadata: dict[str, dict[str, object]]) -> str:
    bare, tag = version_parts(version)
    arm_sha = metadata["macos_arm64"]["sha256"]
    x64_sha = metadata["macos_x64"]["sha256"]
    linux_sha = metadata["linux_x64"]["sha256"]
    return f"""class Ripseek < Formula
  desc "{DESCRIPTION}"
  homepage "{HOMEPAGE}"
  version "{bare}"
  license "{LICENSE}"

  on_macos do
    on_arm do
      url "{RELEASES_URL}/{tag}/{MACOS_ARM64_TAR}"
      sha256 "{arm_sha}"
    end
    on_intel do
      url "{RELEASES_URL}/{tag}/{MACOS_X64_TAR}"
      sha256 "{x64_sha}"
    end
  end

  on_linux do
    on_intel do
      url "{RELEASES_URL}/{tag}/{LINUX_X64_TAR}"
      sha256 "{linux_sha}"
    end
  end

  def install
    bin.install "ripseek"
  end

  test do
    assert_match version.to_s, shell_output("#{{bin}}/ripseek --version")
  end
end
"""


def run_render(args: argparse.Namespace) -> int:
    metadata_path = Path(args.metadata)
    require_file(metadata_path, "release metadata")
    metadata = json.loads(metadata_path.read_text(encoding="utf-8"))

    if args.scoop:
        scoop_path = Path(args.scoop)
        scoop_path.parent.mkdir(parents=True, exist_ok=True)
        scoop_path.write_text(render_scoop(args.version, metadata), encoding="utf-8")
        print(f"Updated {scoop_path}")

    if args.homebrew:
        homebrew_path = Path(args.homebrew)
        homebrew_path.parent.mkdir(parents=True, exist_ok=True)
        homebrew_path.write_text(render_homebrew(args.version, metadata), encoding="utf-8")
        print(f"Updated {homebrew_path}")

    if not args.scoop and not args.homebrew:
        raise SystemExit("error: specify --scoop and/or --homebrew")
    return 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    subparsers = parser.add_subparsers(dest="command", required=True)

    pack_parser = subparsers.add_parser("pack", help="Create release archives and checksums")
    pack_parser.add_argument("--windows-exe", required=True)
    pack_parser.add_argument("--macos-arm64", required=True)
    pack_parser.add_argument("--macos-x64", required=True)
    pack_parser.add_argument("--linux-x64", required=True)
    pack_parser.add_argument("--out-dir", required=True)
    pack_parser.add_argument("--metadata")
    pack_parser.set_defaults(func=run_pack)

    render_parser = subparsers.add_parser("render", help="Render Scoop and Homebrew manifests")
    render_parser.add_argument("--version", required=True)
    render_parser.add_argument("--metadata", required=True)
    render_parser.add_argument("--scoop")
    render_parser.add_argument("--homebrew")
    render_parser.set_defaults(func=run_render)

    return parser


def main() -> int:
    args = build_parser().parse_args()
    return args.func(args)


if __name__ == "__main__":
    raise SystemExit(main())
