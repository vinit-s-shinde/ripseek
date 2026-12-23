from __future__ import annotations

import sys
import tempfile
import unittest
from pathlib import Path

SCRIPTS_DIR = Path(__file__).resolve().parents[1]
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

from release_tools import versioning  # noqa: E402


class VersioningTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)
        self.cargo = self.root / "Cargo.toml"
        self.server = self.root / "server.json"

    def tearDown(self) -> None:
        self.temp.cleanup()

    def write(self, path: Path, text: str) -> None:
        path.write_bytes(text.encode("utf-8"))

    def test_read_and_write_cargo_version_preserves_crlf(self) -> None:
        original = (
            "[package]\r\n"
            'name = "ripseek"\r\n'
            'version = "1.2.2"\r\n'
            "\r\n"
            "[dependencies]\r\n"
            'serde = { version = "1.0.0" }\r\n'
        )
        self.write(self.cargo, original)
        self.assertEqual(versioning.read_cargo_version(self.cargo), "1.2.2")
        self.assertTrue(versioning.write_cargo_version("1.3.0", self.cargo))
        updated = self.cargo.read_bytes().decode("utf-8")
        self.assertIn('version = "1.3.0"\r\n', updated)
        self.assertIn('serde = { version = "1.0.0" }', updated)
        self.assertNotIn("\n", updated.replace("\r\n", ""))
        self.assertFalse(versioning.write_cargo_version("1.3.0", self.cargo))

    def test_missing_package_section_fails(self) -> None:
        self.write(self.cargo, '[dependencies]\r\nversion = "1.0.0"\r\n')
        with self.assertRaises(ValueError):
            versioning.read_cargo_version(self.cargo)

    def test_sync_server_json_preserves_newlines_and_is_idempotent(self) -> None:
        original = (
            '{\r\n  "version": "1.2.2",\r\n  "packages": [\r\n'
            '    {"version": "1.2.2", "identifier": "ripseek"}\r\n  ]\r\n}\r\n'
        )
        self.write(self.server, original)
        self.assertTrue(versioning.sync_server_json("1.3.0", self.server))
        updated = self.server.read_bytes().decode("utf-8")
        self.assertIn('"version": "1.3.0"', updated)
        self.assertEqual(updated.count('"1.3.0"'), 2)
        self.assertNotIn("\n", updated.replace("\r\n", ""))
        self.assertFalse(versioning.sync_server_json("1.3.0", self.server))

    def test_sync_server_json_rejects_malformed_json(self) -> None:
        self.write(self.server, "{not json")
        with self.assertRaises(ValueError):
            versioning.sync_server_json("1.3.0", self.server)

    def test_check_server_json_reports_mismatches(self) -> None:
        self.write(
            self.server,
            '{"version": "1.2.2", "packages": [{"version": "1.2.1"}]}',
        )
        failures = versioning.check_server_json("1.3.0", self.server)
        self.assertEqual(len(failures), 2)
        self.assertTrue(any("top-level" in item for item in failures))
        self.assertTrue(any("packages[0]" in item for item in failures))

    def test_check_release_metadata(self) -> None:
        releases_ts = self.root / "releases.ts"
        releases_doc = self.root / "releases.md"
        status_doc = self.root / "status.md"
        changelog = self.root / "CHANGELOG.md"
        self.write(
            releases_ts,
            "export const releasesData = [\n  { version: 'v1.3.0' },\n];\n",
        )
        self.write(
            releases_doc,
            "# Releases\n\n## Latest release: v1.3.0 (`master` branch)\n",
        )
        self.write(status_doc, "**Latest published release:** v1.3.0 (2027-01-02)\n")
        self.write(changelog, "# Changelog\n\n## v1.3.0\n")
        self.assertEqual(
            versioning.check_release_metadata(
                "1.3.0",
                releases_ts=releases_ts,
                releases_doc=releases_doc,
                status_doc=status_doc,
                changelog=changelog,
            ),
            [],
        )
        self.write(releases_ts, "export const releasesData = [\n  { version: 'v1.2.2' },\n];\n")
        self.write(releases_doc, "## Latest release: v1.2.2\n")
        self.write(status_doc, "**Latest published release:** v1.2.2\n")
        self.write(changelog, "## v1.2.2\n")
        failures = versioning.check_release_metadata(
            "1.3.0",
            releases_ts=releases_ts,
            releases_doc=releases_doc,
            status_doc=status_doc,
            changelog=changelog,
        )
        self.assertEqual(len(failures), 4)

    def test_validate_version(self) -> None:
        self.assertEqual(versioning.validate_version("1.2.3"), [])
        self.assertEqual(versioning.validate_version("1.2.3-rc.1"), [])
        self.assertTrue(versioning.validate_version("v1.2.3"))
        self.assertTrue(versioning.validate_version("1.2"))


if __name__ == "__main__":
    unittest.main()
