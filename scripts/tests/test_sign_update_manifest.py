import hashlib
import importlib.util
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("sign_update_manifest", ROOT / "scripts/sign_update_manifest.py")
updater = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(updater)


class UpdateManifestTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.dist = self.root / "dist"
        self.artifacts = self.root / "artifacts"
        self.dist.mkdir()
        self.artifacts.mkdir()
        for name, _ in updater.PLATFORMS.values():
            (self.dist / name).write_bytes(name.encode("ascii"))

    def test_only_platform_verified_assets_and_linux_are_listed(self):
        proof = self.artifacts / "ripseek-windows-x86_64-update-proof"
        proof.mkdir()
        marker = proof / "update-platform.sha256"
        marker.write_text(hashlib.sha256(b"ripseek.exe").hexdigest(), encoding="ascii")
        self.assertEqual([row["name"] for row in updater.assets_for(self.dist, self.artifacts)],
                         ["ripseek-linux", "ripseek.exe"])
        (self.dist / "ripseek.exe").write_bytes(b"tampered after platform verification")
        with self.assertRaisesRegex(ValueError, "did not match"):
            updater.assets_for(self.dist, self.artifacts)

    @unittest.skipUnless(shutil.which("openssl"), "OpenSSL required for signing interoperability test")
    def test_release_key_matches_and_signature_covers_exact_manifest_bytes(self):
        key = self.root / "test-key.pem"
        public = self.root / "public.pem"
        updater.openssl("genpkey", "-algorithm", "ED25519", "-out", str(key))
        updater.openssl("pkey", "-in", str(key), "-pubout", "-out", str(public))
        der = updater.openssl("pkey", "-in", str(key), "-pubout", "-outform", "DER")
        private = key.read_text(encoding="ascii")
        with self.assertRaisesRegex(ValueError, "does not match"):
            updater.sign_release("v1.2.3", self.dist, self.artifacts, "01" * 32, private)
        self.assertFalse((self.dist / updater.MANIFEST).exists())

        updater.sign_release("v1.2.3", self.dist, self.artifacts, der[-32:].hex(), private)
        manifest = self.dist / updater.MANIFEST
        signature = self.dist / updater.SIGNATURE
        self.assertEqual(json.loads(manifest.read_text(encoding="utf-8"))["tag"], "v1.2.3")
        self.assertEqual(signature.stat().st_size, 64)
        command = ["openssl", "pkeyutl", "-verify", "-rawin", "-pubin", "-inkey", str(public),
                   "-in", str(manifest), "-sigfile", str(signature)]
        self.assertEqual(subprocess.run(command, capture_output=True, timeout=30).returncode, 0)
        manifest.write_bytes(manifest.read_bytes() + b"\n")
        self.assertNotEqual(subprocess.run(command, capture_output=True, timeout=30).returncode, 0)

    def test_rejects_prerelease_tags_and_unconfigured_keys(self):
        with self.assertRaisesRegex(ValueError, "stable release tag"):
            updater.sign_release("v1.2.3-pre", self.dist, self.artifacts, "", "")
        with self.assertRaisesRegex(ValueError, "configure both"):
            updater.sign_release("v1.2.3", self.dist, self.artifacts, "", "")


if __name__ == "__main__":
    unittest.main()
