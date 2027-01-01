#!/usr/bin/env python3
"""Release archive, manifest rendering, and packaging validation helpers.

The release workflow uses ``pack`` to create deterministic release archives and
record checksums, uploads the assets to the GitHub Release, then renders and
validates Scoop, Homebrew, and Winget manifests from the archive metadata.
"""

from __future__ import annotations

import gzip
import hashlib
import json
import re
import shutil
import tarfile
import zipfile
from pathlib import Path

from .common import (
    HEX_SHA256_RE,
    ROOT,
    read_raw,
    strip_v_prefix,
    validate_version,
)

REPO = "vinit-s-shinde/ripseek"
HOMEPAGE = "https://ripseek.netlify.app"
LICENSE = "Apache-2.0"
DESCRIPTION = (
    "Blazing-fast file, symbol, and Tree-sitter AST search & structural editing "
    "CLI for developers and AI agents"
)
RELEASES_URL = f"https://github.com/{REPO}/releases/download"
DEFAULT_BRANCH = "master"

WINDOWS_ZIP = "ripseek-windows-x86_64.zip"
MACOS_ARM64_TAR = "ripseek-aarch64-apple-darwin.tar.gz"
LINUX_X64_TAR = "ripseek-x86_64-unknown-linux-gnu.tar.gz"
RAW_WINDOWS_EXE = "ripseek.exe"
RAW_MACOS = "ripseek-macos"
RAW_LINUX = "ripseek-linux"

ARCHIVE_ASSETS = {
    "windows_zip": WINDOWS_ZIP,
    "macos_arm64": MACOS_ARM64_TAR,
    "linux_x64": LINUX_X64_TAR,
}
RAW_ASSETS = {
    "raw_windows_exe": RAW_WINDOWS_EXE,
    "raw_macos": RAW_MACOS,
    "raw_linux": RAW_LINUX,
}

WINGET_IDENTIFIER = "VinitShinde.ripseek"
WINGET_PUBLISHER = "Vinit Shinde"
WINGET_PUBLISHER_URL = "https://github.com/vinit-s-shinde"
WINGET_PRIVACY_URL = f"https://github.com/{REPO}/blob/{DEFAULT_BRANCH}/PRIVACY.md"
WINGET_SCHEMA_VERSION = "1.6.0"
WINGET_SHORT_DESCRIPTION = DESCRIPTION + "."
WINGET_FULL_DESCRIPTION = (
    "ripseek is a local-first, ignore-aware Rust CLI and coding toolkit with "
    "Tree-sitter map/sym, a call-graph index, impact, pack, batch read, atomic "
    "edit/undo, condensed errors, optional grammar packs, and MCP support for "
    "developers and AI agents."
)
WINGET_TAGS = ("cli", "code-search", "tree-sitter", "ast", "ai-agents")

DEFAULT_SCOOP_PATH = ROOT / "packaging" / "scoop" / "ripseek.json"
DEFAULT_HOMEBREW_PATH = ROOT / "packaging" / "homebrew" / "ripseek.rb"
DEFAULT_WINGET_DIR = ROOT / "packaging" / "winget"


def version_parts(version: str) -> tuple[str, str]:
    bare = strip_v_prefix(version)
    return bare, f"v{bare}"


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def write_windows_zip(source: Path, destination: Path) -> None:
    """Archive ripseek.exe at the zip root for Scoop."""
    with zipfile.ZipFile(destination, "w", compression=zipfile.ZIP_DEFLATED) as archive:
        info = zipfile.ZipInfo(RAW_WINDOWS_EXE, date_time=(2020, 1, 1, 0, 0, 0))
        info.compress_type = zipfile.ZIP_DEFLATED
        info.external_attr = 0o100644 << 16
        with source.open("rb") as src, archive.open(info, "w") as dst:
            shutil.copyfileobj(src, dst)


def write_unix_tar_gz(source: Path, destination: Path) -> None:
    """Archive the binary as an executable named ``ripseek`` for Homebrew."""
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


def build_release_artifacts(
    windows_exe: Path,
    macos_arm64: Path,
    linux_x64: Path,
    out_dir: Path,
) -> dict[str, dict[str, object]]:
    """Create deterministic archives and raw copies, returning asset metadata."""
    require_file(windows_exe, "Windows executable")
    require_file(macos_arm64, "macOS arm64 executable")
    require_file(linux_x64, "Linux x86_64 executable")

    out_dir.mkdir(parents=True, exist_ok=True)

    archives = {
        "windows_zip": (WINDOWS_ZIP, lambda dst: write_windows_zip(windows_exe, dst)),
        "macos_arm64": (MACOS_ARM64_TAR, lambda dst: write_unix_tar_gz(macos_arm64, dst)),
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

    # Keep the legacy raw asset names used by install.sh / install.ps1 and
    # cargo-binstall while adding the archives consumed by Scoop and Homebrew.
    raw_sources = {
        "raw_windows_exe": (windows_exe, RAW_WINDOWS_EXE),
        "raw_macos": (macos_arm64, RAW_MACOS),
        "raw_linux": (linux_x64, RAW_LINUX),
    }
    for key, (source, name) in raw_sources.items():
        destination = out_dir / name
        shutil.copy2(source, destination)
        metadata[key] = {
            "asset": name,
            "sha256": sha256_file(destination),
            "size": destination.stat().st_size,
        }

    return metadata


def render_scoop(version: str, metadata: dict[str, dict[str, object]]) -> str:
    bare, _ = version_parts(version)
    manifest = {
        "version": bare,
        "description": DESCRIPTION,
        "homepage": HOMEPAGE,
        "license": LICENSE,
        "url": f"{RELEASES_URL}/v{bare}/{WINDOWS_ZIP}",
        "hash": metadata["windows_zip"]["sha256"],
        "bin": RAW_WINDOWS_EXE,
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


def winget_filenames() -> dict[str, str]:
    return {
        "version": f"{WINGET_IDENTIFIER}.yaml",
        "installer": f"{WINGET_IDENTIFIER}.installer.yaml",
        "locale": f"{WINGET_IDENTIFIER}.locale.en-US.yaml",
    }


def render_winget(
    version: str, metadata: dict[str, dict[str, object]]
) -> dict[str, str]:
    """Render the three Winget manifest files keyed by filename."""
    raw_entry = metadata.get("raw_windows_exe")
    if not isinstance(raw_entry, dict) or not raw_entry.get("sha256"):
        raise ValueError("release metadata is missing raw_windows_exe.sha256")
    raw_sha = str(raw_entry["sha256"])
    if not HEX_SHA256_RE.match(raw_sha):
        raise ValueError(f"invalid raw_windows_exe.sha256: {raw_sha!r}")

    bare, tag = version_parts(version)
    names = winget_filenames()
    installer_url = f"{RELEASES_URL}/{tag}/{RAW_WINDOWS_EXE}"
    license_url = f"https://github.com/{REPO}/blob/{DEFAULT_BRANCH}/LICENSE"
    release_url = f"https://github.com/{REPO}/releases/tag/{tag}"
    tags = "\n".join(f"  - {tag_name}" for tag_name in WINGET_TAGS)

    version_manifest = f"""# yaml-language-server: $schema=https://aka.ms/winget-manifest.version.{WINGET_SCHEMA_VERSION}.schema.json

PackageIdentifier: {WINGET_IDENTIFIER}
PackageVersion: {bare}
DefaultLocale: en-US
ManifestType: version
ManifestVersion: {WINGET_SCHEMA_VERSION}
"""

    installer_manifest = f"""# yaml-language-server: $schema=https://aka.ms/winget-manifest.installer.{WINGET_SCHEMA_VERSION}.schema.json

PackageIdentifier: {WINGET_IDENTIFIER}
PackageVersion: {bare}
InstallerType: portable
Commands:
  - ripseek
Installers:
  - Architecture: x64
    InstallerUrl: {installer_url}
    InstallerSha256: {raw_sha}
ManifestType: installer
ManifestVersion: {WINGET_SCHEMA_VERSION}
"""

    locale_manifest = f"""# yaml-language-server: $schema=https://aka.ms/winget-manifest.defaultLocale.{WINGET_SCHEMA_VERSION}.schema.json

PackageIdentifier: {WINGET_IDENTIFIER}
PackageVersion: {bare}
PackageLocale: en-US
Publisher: {WINGET_PUBLISHER}
PublisherUrl: {WINGET_PUBLISHER_URL}
PrivacyUrl: {WINGET_PRIVACY_URL}
PublisherSupportUrl: https://github.com/{REPO}/issues
PackageName: ripseek
PackageUrl: https://github.com/{REPO}
License: {LICENSE}
LicenseUrl: {license_url}
Copyright: Copyright (c) Vinit Shinde
ShortDescription: {WINGET_SHORT_DESCRIPTION}
Description: {WINGET_FULL_DESCRIPTION}
Moniker: ripseek
Tags:
{tags}
ReleaseNotesUrl: {release_url}
ManifestType: defaultLocale
ManifestVersion: {WINGET_SCHEMA_VERSION}
"""

    return {
        names["version"]: version_manifest,
        names["installer"]: installer_manifest,
        names["locale"]: locale_manifest,
    }


def _display_path(path: Path) -> str:
    try:
        return path.resolve().relative_to(ROOT).as_posix()
    except (OSError, ValueError):
        return str(path)


def _valid_sha(value: object) -> bool:
    return (
        isinstance(value, str)
        and bool(HEX_SHA256_RE.fullmatch(value))
        and set(value.lower()) != {"0"}
    )


def _check_metadata_entry(
    metadata: dict | None,
    key: str,
    expected_asset: str,
    failures: list[str],
    label: str,
) -> str | None:
    if metadata is None:
        return None
    if not isinstance(metadata, dict):
        failures.append(f"{label}: release metadata must be a JSON object")
        return None
    entry = metadata.get(key)
    if not isinstance(entry, dict):
        failures.append(f"{label}: release metadata is missing {key!r}")
        return None
    asset = entry.get("asset")
    if asset != expected_asset:
        failures.append(
            f"{label}: release metadata {key}.asset is {asset!r}, expected {expected_asset!r}"
        )
    digest = entry.get("sha256")
    if not _valid_sha(digest):
        failures.append(f"{label}: release metadata {key}.sha256 is not a valid SHA-256")
        return None
    return str(digest).lower()


def validate_scoop(
    path: Path,
    *,
    expected_version: str | None = None,
    metadata: dict | None = None,
) -> list[str]:
    label = _display_path(path)
    failures: list[str] = []
    if not path.is_file():
        return [f"{label}: Scoop manifest not found"]

    try:
        data = json.loads(read_raw(path))
    except json.JSONDecodeError as exc:
        return [f"{label}: invalid JSON: {exc}"]
    if not isinstance(data, dict):
        return [f"{label}: Scoop manifest must be a JSON object"]

    version = data.get("version")
    if not isinstance(version, str):
        failures.append(f"{label}: version must be a string")
        version = ""
    else:
        failures.extend(f"{label}: {item}" for item in validate_version(version, "version"))
        if expected_version is not None:
            bare, _ = version_parts(expected_version)
            if version != bare:
                failures.append(
                    f"{label}: version is {version!r}, expected {bare!r}"
                )

    for field in ("description", "homepage", "license"):
        if not isinstance(data.get(field), str) or not data[field].strip():
            failures.append(f"{label}: {field} must be a non-empty string")
    if data.get("license") not in (None, LICENSE):
        failures.append(f"{label}: license is {data.get('license')!r}, expected {LICENSE!r}")

    bare = version_parts(version)[0] if version else ""
    expected_url = f"{RELEASES_URL}/v{bare}/{WINDOWS_ZIP}" if bare else ""
    if data.get("url") != expected_url:
        failures.append(
            f"{label}: url is {data.get('url')!r}, expected {expected_url!r}"
        )
    if data.get("bin") != RAW_WINDOWS_EXE:
        failures.append(f"{label}: bin is {data.get('bin')!r}, expected {RAW_WINDOWS_EXE!r}")

    digest = data.get("hash")
    if not _valid_sha(digest):
        failures.append(f"{label}: hash must be a non-zero SHA-256 hex digest")
    else:
        metadata_sha = _check_metadata_entry(
            metadata, "windows_zip", WINDOWS_ZIP, failures, label
        )
        if metadata_sha is not None and str(digest).lower() != metadata_sha:
            failures.append(
                f"{label}: hash {digest} does not match release metadata {metadata_sha}"
            )

    checkver = data.get("checkver")
    if not isinstance(checkver, dict) or checkver.get("github") != f"https://github.com/{REPO}":
        failures.append(f"{label}: checkver.github must point to https://github.com/{REPO}")

    autoupdate = data.get("autoupdate")
    expected_autoupdate = f"{RELEASES_URL}/v$version/{WINDOWS_ZIP}"
    if not isinstance(autoupdate, dict) or autoupdate.get("url") != expected_autoupdate:
        failures.append(f"{label}: autoupdate.url must be {expected_autoupdate!r}")

    return failures


def validate_homebrew(
    path: Path,
    *,
    expected_version: str | None = None,
    metadata: dict | None = None,
) -> list[str]:
    label = _display_path(path)
    failures: list[str] = []
    if not path.is_file():
        return [f"{label}: Homebrew formula not found"]

    text = read_raw(path).replace("\r\n", "\n").replace("\r", "\n")
    if not re.search(r"^class Ripseek < Formula$", text, re.MULTILINE):
        failures.append(f"{label}: missing 'class Ripseek < Formula'")

    version_match = re.search(r'^\s*version "([^"]+)"\s*$', text, re.MULTILINE)
    if not version_match:
        failures.append(f"{label}: missing version line")
        version = ""
    else:
        version = version_match.group(1)
        failures.extend(f"{label}: {item}" for item in validate_version(version, "version"))
        if expected_version is not None:
            bare, _ = version_parts(expected_version)
            if version != bare:
                failures.append(
                    f"{label}: version is {version!r}, expected {bare!r}"
                )

    for field, expected in (
        ("homepage", HOMEPAGE),
        ("license", LICENSE),
    ):
        match = re.search(rf'^\s*{field} "([^"]+)"\s*$', text, re.MULTILINE)
        if not match:
            failures.append(f"{label}: missing {field} line")
        elif match.group(1) != expected:
            failures.append(
                f"{label}: {field} is {match.group(1)!r}, expected {expected!r}"
            )
    if not re.search(r'^\s*desc "[^"]+"\s*$', text, re.MULTILINE):
        failures.append(f"{label}: missing desc line")

    _, tag = version_parts(version) if version else ("", "")
    expected_arm_url = f"{RELEASES_URL}/{tag}/{MACOS_ARM64_TAR}" if tag else ""
    expected_linux_url = f"{RELEASES_URL}/{tag}/{LINUX_X64_TAR}" if tag else ""

    mac_block = re.search(
        r'on_macos do\n\s+on_arm do\n\s+url "([^"]+)"\n\s+sha256 "([^"]+)"\n\s+end\n\s+end',
        text,
    )
    linux_block = re.search(
        r'on_linux do\n\s+on_intel do\n\s+url "([^"]+)"\n\s+sha256 "([^"]+)"\n\s+end\n\s+end',
        text,
    )
    if not mac_block:
        failures.append(f"{label}: missing macOS arm64 on_macos/on_arm URL + sha256 block")
    else:
        if mac_block.group(1) != expected_arm_url:
            failures.append(
                f"{label}: macOS URL is {mac_block.group(1)!r}, expected {expected_arm_url!r}"
            )
        if not _valid_sha(mac_block.group(2)):
            failures.append(f"{label}: macOS sha256 must be a non-zero SHA-256 hex digest")
        else:
            metadata_sha = _check_metadata_entry(
                metadata, "macos_arm64", MACOS_ARM64_TAR, failures, label
            )
            if metadata_sha is not None and mac_block.group(2).lower() != metadata_sha:
                failures.append(
                    f"{label}: macOS sha256 {mac_block.group(2)} does not match release metadata {metadata_sha}"
                )

    if not linux_block:
        failures.append(f"{label}: missing Linux x86_64 on_linux/on_intel URL + sha256 block")
    else:
        if linux_block.group(1) != expected_linux_url:
            failures.append(
                f"{label}: Linux URL is {linux_block.group(1)!r}, expected {expected_linux_url!r}"
            )
        if not _valid_sha(linux_block.group(2)):
            failures.append(f"{label}: Linux sha256 must be a non-zero SHA-256 hex digest")
        else:
            metadata_sha = _check_metadata_entry(
                metadata, "linux_x64", LINUX_X64_TAR, failures, label
            )
            if metadata_sha is not None and linux_block.group(2).lower() != metadata_sha:
                failures.append(
                    f"{label}: Linux sha256 {linux_block.group(2)} does not match release metadata {metadata_sha}"
                )

    if re.search(r"on_macos do(?:(?!\n\s*end\n).)*on_intel do", text, re.DOTALL):
        failures.append(f"{label}: Intel macOS is not a supported target")

    for snippet in ('  def install\n    bin.install "ripseek"\n  end', "  test do"):
        if snippet not in text:
            failures.append(f"{label}: missing Homebrew install/test block")

    return failures


def parse_winget_document(text: str) -> tuple[dict[str, str], list[dict[str, str]]]:
    """Parse the small flat subset of YAML used by Winget manifests."""
    top: dict[str, str] = {}
    installers: list[dict[str, str]] = []
    in_installers = False
    current: dict[str, str] | None = None

    for raw_line in text.splitlines():
        line = raw_line.rstrip()
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        if not line.startswith((" ", "\t")):
            in_installers = False
            current = None
            match = re.match(r"^([A-Za-z][A-Za-z0-9]*):(?:\s*(.*))?$", line)
            if match:
                key = match.group(1)
                value = (match.group(2) or "").strip()
                top[key] = value.strip('"')
                if key == "Installers" and not value:
                    in_installers = True
            continue
        stripped = line.strip()
        if in_installers:
            if stripped.startswith("- "):
                current = {}
                installers.append(current)
                stripped = stripped[2:].strip()
            if current is None:
                continue
            match = re.match(r"^([A-Za-z][A-Za-z0-9]*):\s*(.*)$", stripped)
            if match:
                current[match.group(1)] = match.group(2).strip().strip('"')
    return top, installers


def validate_winget(
    winget_dir: Path,
    *,
    expected_version: str | None = None,
    metadata: dict | None = None,
) -> list[str]:
    label_dir = _display_path(winget_dir)
    failures: list[str] = []
    names = winget_filenames()
    expected_types = {
        "version": "version",
        "installer": "installer",
        "locale": "defaultLocale",
    }
    documents: dict[str, tuple[dict[str, str], list[dict[str, str]]]] = {}

    for kind, filename in names.items():
        path = winget_dir / filename
        if not path.is_file():
            failures.append(f"{label_dir}/{filename}: Winget manifest not found")
            continue
        text = read_raw(path).replace("\r\n", "\n").replace("\r", "\n")
        expected_header = (
            f"# yaml-language-server: $schema=https://aka.ms/winget-manifest."
            f"{expected_types[kind]}.{WINGET_SCHEMA_VERSION}.schema.json"
        )
        first_line = text.splitlines()[0].strip() if text.splitlines() else ""
        if first_line != expected_header:
            failures.append(
                f"{label_dir}/{filename}: schema header must be {expected_header!r}"
            )
        top, installers = parse_winget_document(text)
        documents[kind] = (top, installers)

    versions: set[str] = set()
    identifiers: set[str] = set()
    for kind, (top, installers) in documents.items():
        filename = names[kind]
        label = f"{label_dir}/{filename}"
        identifier = top.get("PackageIdentifier", "")
        if identifier != WINGET_IDENTIFIER:
            failures.append(
                f"{label}: PackageIdentifier is {identifier!r}, expected {WINGET_IDENTIFIER!r}"
            )
        identifiers.add(identifier)

        version = top.get("PackageVersion", "")
        versions.add(version)
        failures.extend(f"{label}: {item}" for item in validate_version(version, "PackageVersion"))
        if expected_version is not None:
            bare, _ = version_parts(expected_version)
            if version != bare:
                failures.append(
                    f"{label}: PackageVersion is {version!r}, expected {bare!r}"
                )

        if top.get("ManifestType") != expected_types[kind]:
            failures.append(
                f"{label}: ManifestType is {top.get('ManifestType')!r}, expected {expected_types[kind]!r}"
            )
        if top.get("ManifestVersion") != WINGET_SCHEMA_VERSION:
            failures.append(
                f"{label}: ManifestVersion is {top.get('ManifestVersion')!r}, expected {WINGET_SCHEMA_VERSION!r}"
            )

        if kind == "installer":
            if top.get("InstallerType") != "portable":
                failures.append(
                    f"{label}: InstallerType is {top.get('InstallerType')!r}, expected 'portable'"
                )
            if not re.search(r"(?m)^\s*-\s+ripseek\s*$", read_raw(winget_dir / filename)):
                failures.append(f"{label}: Commands must include ripseek")
            if len(installers) != 1:
                failures.append(
                    f"{label}: expected exactly one Installers entry, found {len(installers)}"
                )
            else:
                installer = installers[0]
                if installer.get("Architecture") != "x64":
                    failures.append(
                        f"{label}: Architecture is {installer.get('Architecture')!r}, expected 'x64'"
                    )
                _, tag = version_parts(version) if version else ("", "")
                expected_url = (
                    f"{RELEASES_URL}/{tag}/{RAW_WINDOWS_EXE}" if tag else ""
                )
                if installer.get("InstallerUrl") != expected_url:
                    failures.append(
                        f"{label}: InstallerUrl is {installer.get('InstallerUrl')!r}, expected {expected_url!r}"
                    )
                digest = installer.get("InstallerSha256")
                if not _valid_sha(digest):
                    failures.append(
                        f"{label}: InstallerSha256 must be a non-zero SHA-256 hex digest"
                    )
                else:
                    metadata_sha = _check_metadata_entry(
                        metadata, "raw_windows_exe", RAW_WINDOWS_EXE, failures, label
                    )
                    if metadata_sha is not None and str(digest).lower() != metadata_sha:
                        failures.append(
                            f"{label}: InstallerSha256 {digest} does not match release metadata {metadata_sha}"
                        )

        if kind == "locale":
            if top.get("PrivacyUrl") != WINGET_PRIVACY_URL:
                failures.append(
                    f"{label}: PrivacyUrl is {top.get('PrivacyUrl')!r}, expected {WINGET_PRIVACY_URL!r}"
                )
            if top.get("PackageLocale") != "en-US":
                failures.append(
                    f"{label}: PackageLocale is {top.get('PackageLocale')!r}, expected 'en-US'"
                )
            if top.get("License") != LICENSE:
                failures.append(
                    f"{label}: License is {top.get('License')!r}, expected {LICENSE!r}"
                )
            expected_license_url = (
                f"https://github.com/{REPO}/blob/{DEFAULT_BRANCH}/LICENSE"
            )
            if top.get("LicenseUrl") != expected_license_url:
                failures.append(
                    f"{label}: LicenseUrl is {top.get('LicenseUrl')!r}, expected {expected_license_url!r}"
                )
            _, tag = version_parts(version) if version else ("", "")
            expected_release_url = (
                f"https://github.com/{REPO}/releases/tag/{tag}" if tag else ""
            )
            if top.get("ReleaseNotesUrl") != expected_release_url:
                failures.append(
                    f"{label}: ReleaseNotesUrl is {top.get('ReleaseNotesUrl')!r}, expected {expected_release_url!r}"
                )
            for field in (
                "Publisher",
                "PackageName",
                "ShortDescription",
                "Description",
                "Moniker",
            ):
                if not top.get(field):
                    failures.append(f"{label}: {field} must be non-empty")

    if len(versions) > 1:
        failures.append(
            f"{label_dir}: Winget manifests disagree on PackageVersion: {sorted(versions)}"
        )
    if len(identifiers) > 1:
        failures.append(
            f"{label_dir}: Winget manifests disagree on PackageIdentifier: {sorted(identifiers)}"
        )
    return failures


def _manifest_versions(
    *,
    scoop: Path | None = None,
    homebrew: Path | None = None,
    winget_dir: Path | None = None,
) -> dict[str, str]:
    versions: dict[str, str] = {}
    if scoop is not None and scoop.is_file():
        try:
            data = json.loads(read_raw(scoop))
        except json.JSONDecodeError:
            data = None
        if isinstance(data, dict) and isinstance(data.get("version"), str):
            versions["Scoop"] = data["version"]
    if homebrew is not None and homebrew.is_file():
        text = read_raw(homebrew).replace("\r\n", "\n").replace("\r", "\n")
        match = re.search(r'^\s*version "([^"]+)"\s*$', text, re.MULTILINE)
        if match:
            versions["Homebrew"] = match.group(1)
    if winget_dir is not None:
        version_path = winget_dir / winget_filenames()["version"]
        if version_path.is_file():
            top, _ = parse_winget_document(read_raw(version_path))
            value = top.get("PackageVersion")
            if value:
                versions["Winget"] = value
    return versions


def validate_manifests(
    *,
    scoop: Path | None = None,
    homebrew: Path | None = None,
    winget_dir: Path | None = None,
    expected_version: str | None = None,
    metadata: dict | None = None,
) -> list[str]:
    failures: list[str] = []
    if scoop is not None:
        failures.extend(
            validate_scoop(scoop, expected_version=expected_version, metadata=metadata)
        )
    if homebrew is not None:
        failures.extend(
            validate_homebrew(homebrew, expected_version=expected_version, metadata=metadata)
        )
    if winget_dir is not None:
        failures.extend(
            validate_winget(winget_dir, expected_version=expected_version, metadata=metadata)
        )

    if expected_version is None:
        versions = _manifest_versions(
            scoop=scoop, homebrew=homebrew, winget_dir=winget_dir
        )
        if len(set(versions.values())) > 1:
            detail = ", ".join(f"{name}={value}" for name, value in versions.items())
            failures.append(f"Packaging manifests disagree on version: {detail}")
    return failures
