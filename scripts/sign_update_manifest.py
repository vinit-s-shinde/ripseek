"""Sign the updater manifest for the final, packaged raw release assets."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile


MANIFEST = "ripseek-update-v1.json"
SIGNATURE = "ripseek-update-v1.sig"
ED25519_SPKI_PREFIX = bytes.fromhex("302a300506032b6570032100")
PLATFORMS = {
    "x86_64-unknown-linux-gnu": ("ripseek-linux", None),
    "x86_64-pc-windows-msvc": ("ripseek.exe", "ripseek-windows-x86_64"),
    "aarch64-apple-darwin": ("ripseek-macos", "ripseek-macos"),
}


def openssl(*args):
    result = subprocess.run(["openssl", *args], capture_output=True, check=False, timeout=30)
    if result.returncode:
        raise ValueError("OpenSSL could not read the release signing key or sign the manifest")
    return result.stdout


def assets_for(dist, artifacts):
    assets = []
    for target, (name, artifact) in PLATFORMS.items():
        marker = artifacts / f"{artifact}-update-proof" / "update-platform.sha256" if artifact else None
        if marker is not None and not marker.is_file():
            continue
        path = dist / name
        size = path.stat().st_size
        if not 0 < size <= 64 * 1024 * 1024:
            raise ValueError(f"release binary {name} exceeds the updater size limits")
        with path.open("rb") as file:
            digest = hashlib.file_digest(file, "sha256").hexdigest()
        if marker is not None and marker.read_text(encoding="ascii").strip() != digest:
            raise ValueError(f"packaged binary {name} did not match the platform-verified artifact")
        assets.append({"target": target, "name": name, "size": size, "sha256": digest})
    return assets


def sign_release(tag, dist, artifacts, public_key, private_key):
    if not re.fullmatch(r"v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)", tag):
        raise ValueError("updater manifests require a canonical stable release tag")
    if not re.fullmatch(r"[0-9a-fA-F]{64}", public_key) or not private_key.strip():
        raise ValueError("configure both the update public key and Ed25519 private key")
    assets = assets_for(dist, artifacts)
    data = (json.dumps({"schema": 1, "tag": tag, "assets": assets}, separators=(",", ":")) + "\n").encode()
    with tempfile.TemporaryDirectory(prefix="ripseek-release-sign-") as tmp:
        work = Path(tmp)
        key_path = work / "signing-key.pem"
        with os.fdopen(os.open(key_path, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600), "w", encoding="ascii") as key:
            key.write(private_key)
            if not private_key.endswith("\n"):
                key.write("\n")
        actual = openssl("pkey", "-in", str(key_path), "-pubout", "-outform", "DER", "-passin", "pass:")
        if actual != ED25519_SPKI_PREFIX + bytes.fromhex(public_key):
            raise ValueError("release signing key does not match the public key embedded in ripseek")
        manifest = work / MANIFEST
        manifest.write_bytes(data)
        signature = openssl("pkeyutl", "-sign", "-rawin", "-inkey", str(key_path),
                            "-passin", "pass:", "-in", str(manifest))
    if len(signature) != 64:
        raise ValueError("release manifest did not receive a valid-length Ed25519 signature")
    (dist / MANIFEST).write_bytes(data)
    (dist / SIGNATURE).write_bytes(signature)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tag", required=True)
    parser.add_argument("--dist", type=Path, required=True)
    parser.add_argument("--artifacts", type=Path, required=True)
    args = parser.parse_args()
    try:
        sign_release(args.tag, args.dist, args.artifacts, os.environ.get("RIPSEEK_UPDATE_PUBLIC_KEY", ""),
                     os.environ.get("RIPSEEK_UPDATE_PRIVATE_KEY", ""))
    except ValueError as err:
        parser.exit(2, f"error: {err}\n")
    except (OSError, subprocess.TimeoutExpired):
        parser.exit(2, "error: the release updater manifest could not be prepared or signed\n")


if __name__ == "__main__":
    main()
