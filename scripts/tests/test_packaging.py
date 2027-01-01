from __future__ import annotations

import contextlib
import hashlib
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPTS_DIR = Path(__file__).resolve().parents[1]
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

from release_tools import packaging, packaging_cli  # noqa: E402


class PackagingTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)
        self.win = self.root / "ripseek.exe"
        self.mac = self.root / "ripseek-macos"
        self.linux = self.root / "ripseek-linux"
        self.win.write_bytes(b"MZ fake windows binary\n")
        self.mac.write_bytes(b"fake macos binary\n")
        self.linux.write_bytes(b"fake linux binary\n")
        self.metadata = packaging.build_release_artifacts(
            self.win, self.mac, self.linux, self.root / "dist"
        )

    def tearDown(self) -> None:
        self.temp.cleanup()

    def render_all(self) -> tuple[Path, Path, Path]:
        out = self.root / "rendered"
        scoop = out / "ripseek.json"
        homebrew = out / "ripseek.rb"
        winget_dir = out / "winget"
        from release_tools.common import write_lf

        write_lf(scoop, packaging.render_scoop("1.2.2", self.metadata))
        write_lf(homebrew, packaging.render_homebrew("1.2.2", self.metadata))
        for name, content in packaging.render_winget("1.2.2", self.metadata).items():
            write_lf(winget_dir / name, content)
        return scoop, homebrew, winget_dir

    def test_build_artifacts_metadata_and_determinism(self) -> None:
        self.assertEqual(
            set(self.metadata),
            {
                "windows_zip",
                "macos_arm64",
                "linux_x64",
                "raw_windows_exe",
                "raw_macos",
                "raw_linux",
            },
        )
        self.assertEqual(
            self.metadata["raw_windows_exe"]["sha256"],
            hashlib.sha256(self.win.read_bytes()).hexdigest(),
        )
        second = packaging.build_release_artifacts(
            self.win, self.mac, self.linux, self.root / "dist2"
        )
        self.assertEqual(self.metadata, second)
        for key in ("windows_zip", "macos_arm64", "linux_x64"):
            asset = self.metadata[key]["asset"]
            self.assertEqual(
                (self.root / "dist" / asset).read_bytes(),
                (self.root / "dist2" / asset).read_bytes(),
            )

    def test_rendered_manifests_validate_with_lf_newlines(self) -> None:
        scoop, homebrew, winget_dir = self.render_all()
        for path in [scoop, homebrew, *winget_dir.iterdir()]:
            self.assertNotIn(b"\r\n", path.read_bytes())
        failures = packaging.validate_manifests(
            scoop=scoop,
            homebrew=homebrew,
            winget_dir=winget_dir,
            expected_version="1.2.2",
            metadata=self.metadata,
        )
        self.assertEqual(failures, [])

    def test_validation_catches_manifest_problems(self) -> None:
        scoop, homebrew, winget_dir = self.render_all()

        locale = winget_dir / "VinitShinde.ripseek.locale.en-US.yaml"
        locale.write_text(
            locale.read_text(encoding="utf-8").replace(
                f"PrivacyUrl: {packaging.WINGET_PRIVACY_URL}\n", ""
            ),
            encoding="utf-8",
        )
        failures = packaging.validate_winget(winget_dir, expected_version="1.2.2")
        self.assertTrue(any("PrivacyUrl" in item for item in failures))

        scoop_data = json.loads(scoop.read_text(encoding="utf-8"))
        scoop_data["hash"] = "0" * 64
        scoop.write_text(json.dumps(scoop_data), encoding="utf-8")
        failures = packaging.validate_scoop(
            scoop, expected_version="1.2.2", metadata=self.metadata
        )
        self.assertTrue(any("non-zero SHA-256" in item for item in failures))
        scoop_data["hash"] = "a" * 64
        scoop.write_text(json.dumps(scoop_data), encoding="utf-8")
        failures = packaging.validate_scoop(
            scoop, expected_version="1.2.2", metadata=self.metadata
        )
        self.assertTrue(any("does not match release metadata" in item for item in failures))

        formula = homebrew.read_text(encoding="utf-8")
        formula = formula.replace(
            "  on_macos do\n    on_arm do",
            "  on_macos do\n    on_intel do\n    end\n    on_arm do",
        )
        homebrew.write_text(formula, encoding="utf-8")
        failures = packaging.validate_homebrew(
            homebrew, expected_version="1.2.2", metadata=self.metadata
        )
        self.assertTrue(any("Intel macOS" in item for item in failures))

        installer = winget_dir / "VinitShinde.ripseek.installer.yaml"
        installer.write_text(
            installer.read_text(encoding="utf-8").replace(
                self.metadata["raw_windows_exe"]["sha256"], "0" * 64
            ),
            encoding="utf-8",
        )
        failures = packaging.validate_winget(winget_dir, expected_version="1.2.2")
        self.assertTrue(any("non-zero SHA-256" in item for item in failures))

        failures = packaging.validate_winget(winget_dir, expected_version="1.3.0")
        self.assertTrue(any("expected '1.3.0'" in item for item in failures))

    def test_validate_without_version_does_not_pin_release(self) -> None:
        scoop, homebrew, winget_dir = self.render_all()
        self.assertEqual(
            packaging.validate_manifests(
                scoop=scoop, homebrew=homebrew, winget_dir=winget_dir
            ),
            [],
        )
        scoop_data = json.loads(scoop.read_text(encoding="utf-8"))
        scoop_data["version"] = "1.2.1"
        scoop_data["url"] = (
            "https://github.com/vinit-s-shinde/ripseek/releases/download/"
            "v1.2.1/ripseek-windows-x86_64.zip"
        )
        scoop.write_text(json.dumps(scoop_data), encoding="utf-8")
        failures = packaging.validate_manifests(
            scoop=scoop, homebrew=homebrew, winget_dir=winget_dir
        )
        self.assertTrue(
            any("disagree on version" in item for item in failures), failures
        )

    def test_cli_render_and_validate(self) -> None:
        metadata_path = self.root / "dist" / "release-assets.json"
        metadata_path.write_text(json.dumps(self.metadata), encoding="utf-8")
        scoop = self.root / "scoop.json"
        homebrew = self.root / "ripseek.rb"
        winget_dir = self.root / "winget"
        with contextlib.redirect_stdout(io.StringIO()):
            code = packaging_cli.main(
                [
                    "render",
                    "--version",
                    "1.2.2",
                    "--metadata",
                    str(metadata_path),
                    "--scoop",
                    str(scoop),
                    "--homebrew",
                    str(homebrew),
                    "--winget-dir",
                    str(winget_dir),
                ]
            )
        self.assertEqual(code, 0)
        with contextlib.redirect_stdout(io.StringIO()):
            code = packaging_cli.main(
                [
                    "validate",
                    "--scoop",
                    str(scoop),
                    "--homebrew",
                    str(homebrew),
                    "--winget-dir",
                    str(winget_dir),
                    "--version",
                    "1.2.2",
                    "--metadata",
                    str(metadata_path),
                ]
            )
        self.assertEqual(code, 0)
        with contextlib.redirect_stderr(io.StringIO()) as stderr:
            code = packaging_cli.main(
                [
                    "validate",
                    "--scoop",
                    str(scoop),
                    "--version",
                    "9.9.9",
                ]
            )
        self.assertEqual(code, 1)
        self.assertIn("expected '9.9.9'", stderr.getvalue())


if __name__ == "__main__":
    unittest.main()
