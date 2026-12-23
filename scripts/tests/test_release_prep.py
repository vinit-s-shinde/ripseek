from __future__ import annotations

import contextlib
import io
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

SCRIPTS_DIR = Path(__file__).resolve().parents[1]
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

from release_tools import release_prep, versioning  # noqa: E402


class ReleasePrepUnitTests(unittest.TestCase):
    def test_parse_commit_and_grouping(self) -> None:
        commits = release_prep.parse_commits(
            [
                "feat(mcp): add new tool",
                "fix(read): handle CRLF files",
                "perf(search): speed up literal matching",
                "docs: update installation guide",
                "chore(release): bump version to 1.2.2",
                "refactor!: drop legacy flag",
                "Random maintenance change",
            ]
        )
        self.assertEqual(len(commits), 6)
        self.assertEqual(commits[0].type, "feat")
        self.assertEqual(commits[0].scope, "mcp")
        self.assertEqual(commits[0].description, "Add new tool.")
        self.assertTrue(commits[4].breaking)
        self.assertEqual(commits[4].description, "Breaking: Drop legacy flag.")
        groups = dict(release_prep.group_commits(commits))
        self.assertEqual(len(groups["Features"]), 1)
        self.assertEqual(len(groups["Fixes and performance"]), 2)
        self.assertEqual(len(groups["Documentation and maintenance"]), 3)

    def test_release_content_uses_site_bullet_format(self) -> None:
        commits = release_prep.parse_commits(
            ["feat(release): automate manifests", "fix: handle edge case"]
        )
        content = release_prep.build_release_content("1.3.0", commits)
        self.assertTrue(content.startswith("## What's New in v1.3.0\n\n"))
        self.assertIn("- **Release**: Automate manifests.\n", content)
        self.assertIn("- **Fix**: Handle edge case.\n", content)
        self.assertTrue(content.endswith("\n"))

    def test_render_release_entry_escapes(self) -> None:
        entry = release_prep.render_release_entry(
            "1.3.0",
            "2027-01-02",
            "ripseek v1.3.0 — It's `fast` ${now}",
            "Line's description",
            ["It's a highlight"],
            "## What's New in v1.3.0\n\n- **Fix**: Don't break `code` or ${x}.\n",
        )
        self.assertIn("\t\tslug: 'v1-3-0',", entry)
        self.assertIn("\\'s", entry)
        self.assertIn("It\\'s `fast` ${now}", entry)
        self.assertIn("\\`code\\`", entry)
        self.assertIn("\\${x}", entry)
        self.assertIn("\\n", entry)

    def test_releases_ts_insert_replace_and_idempotency(self) -> None:
        initial = (
            "export interface ReleaseItem {}\n\n"
            "export const releasesData: ReleaseItem[] = [\n"
            "\t{\n\t\tslug: 'v1-2-2',\n\t\tversion: 'v1.2.2',\n"
            "\t\tcontent: `line\n`,\n\t},\n];\n"
        )
        entry = release_prep.render_release_entry(
            "1.3.0", "2027-01-02", "ripseek v1.3.0 — Test", "Desc", ["H"], "C\n"
        )
        inserted = release_prep.update_releases_ts(initial, "1.3.0", entry)
        first_version = inserted.split("version: ", 1)[1].split(",", 1)[0]
        self.assertEqual(first_version, "'v1.3.0'")
        self.assertIn("version: 'v1.2.2'", inserted)
        again = release_prep.update_releases_ts(inserted, "1.3.0", entry)
        self.assertEqual(inserted, again)

        replacement = release_prep.render_release_entry(
            "1.2.2", "2026-12-23", "ripseek v1.2.2 — Replaced", "New", ["N"], "N\n"
        )
        replaced = release_prep.update_releases_ts(inserted, "1.2.2", replacement)
        self.assertIn("ripseek v1.2.2 — Replaced", replaced)
        self.assertNotIn("slug: 'v1-2-2',\n\t\tversion: 'v1.2.2',\n\t\tdate: '2026-12-23',\n\t\ttitle: 'old'", replaced)
        self.assertEqual(replaced.count("version: 'v1.2.2'"), 1)


class ReleasePrepIntegrationTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)
        (self.root / "site" / "src" / "data").mkdir(parents=True)
        (self.root / "site" / "src" / "content" / "docs" / "docs").mkdir(parents=True)

        self.cargo = self.root / "Cargo.toml"
        self.server = self.root / "server.json"
        self.releases_ts = self.root / "site" / "src" / "data" / "releases.ts"
        self.releases_doc = (
            self.root / "site" / "src" / "content" / "docs" / "docs" / "releases.md"
        )
        self.status_doc = (
            self.root / "site" / "src" / "content" / "docs" / "docs" / "status.md"
        )
        self.changelog = self.root / "CHANGELOG.md"

        self.cargo.write_bytes(
            b'[package]\r\nname = "ripseek"\r\nversion = "1.2.2"\r\n'
        )
        self.server.write_text(
            '{\n  "version": "1.2.2",\n  "packages": [{"version": "1.2.2"}]\n}\n',
            encoding="utf-8",
        )
        self.releases_ts.write_bytes(
            (
                "export interface ReleaseItem {}\n\n"
                "export const releasesData: ReleaseItem[] = [\n"
                "\t{\n"
                "\t\tslug: 'v1-2-2',\n"
                "\t\tversion: 'v1.2.2',\n"
                "\t\tdate: '2026-12-23',\n"
                "\t\ttitle: 'ripseek v1.2.2 — Old',\n"
                "\t\tdescription:\n"
                "\t\t\t'Old description.',\n"
                "\t\thighlights: [\n"
                "\t\t\t'Old highlight',\n"
                "\t\t],\n"
                "\t\tcontent: `## What's New in v1.2.2\\n\\n- **Old**: Text.\\n`,\n"
                "\t},\n"
                "];\n"
            ).encode("utf-8")
        )
        self.releases_doc.write_bytes(
            (
                "---\r\n"
                "title: Releases & Changelog\r\n"
                "---\r\n\r\n"
                "Intro.\r\n\r\n"
                "## Latest release: v1.2.2 (`master` branch)\r\n\r\n"
                "The current `master` branch is released as **v1.2.2** across GitHub Releases.\r\n\r\n"
                "| Version | Date | Theme | Release page |\r\n"
                "| --- | --- | --- | --- |\r\n"
                "| **v1.2.2** | 2026-12-23 | Old theme | [/releases/v1-2-2/](/releases/v1-2-2/) |\r\n"
                "| v1.2.1 | 2026-12-22 | Older | [/releases/v1-2-1/](/releases/v1-2-1/) |\r\n\r\n"
                "## v1.2.2 — Old\r\n\r\nReleased 2026-12-23. Old.\r\n\r\n"
                "## v1.2.1 — Older\r\n\r\nReleased 2026-12-22. Older.\r\n\r\n"
                "## Downloading and upgrading\r\n\r\nDownload text.\r\n"
            ).encode("utf-8")
        )
        self.status_doc.write_bytes(
            (
                "---\r\ntitle: Status\r\n---\r\n\r\n"
                "**Latest published release:** v1.2.2 (2026-12-23) — Old.\r\n\r\n"
                "**Status page updated:** 2026-12-23.\r\n"
            ).encode("utf-8")
        )
        self.changelog.write_bytes(
            (
                "# Changelog\r\n\r\n"
                "All notable changes are documented here.\r\n\r\n"
                "## v1.2.2\r\n\r\n"
                "### Features\r\n\r\n"
                "- Old feature.\r\n"
            ).encode("utf-8")
        )

    def tearDown(self) -> None:
        self.temp.cleanup()

    def run_main(self, args: list[str], subjects: list[str]) -> int:
        patches = [
            mock.patch.object(versioning, "CARGO_TOML", self.cargo),
            mock.patch.object(versioning, "SERVER_JSON", self.server),
            mock.patch.object(versioning, "RELEASES_TS", self.releases_ts),
            mock.patch.object(versioning, "RELEASES_DOC", self.releases_doc),
            mock.patch.object(versioning, "STATUS_DOC", self.status_doc),
            mock.patch.object(versioning, "CHANGELOG", self.changelog),
            mock.patch.object(release_prep, "ROOT", self.root),
            mock.patch.object(
                release_prep, "collect_commit_subjects", return_value=subjects
            ),
        ]
        with contextlib.ExitStack() as stack:
            for patcher in patches:
                stack.enter_context(patcher)
            stack.enter_context(contextlib.redirect_stdout(io.StringIO()))
            stack.enter_context(contextlib.redirect_stderr(io.StringIO()))
            return release_prep.main(args)

    def test_full_update_and_idempotency(self) -> None:
        subjects = [
            "feat(mcp): add tool discovery",
            "fix: handle empty input",
            "docs: rewrite install guide",
            "chore(release): bump version to 1.2.2",
        ]
        args = ["--version", "1.3.0", "--date", "2027-01-02"]
        self.assertEqual(self.run_main(args, subjects), 0)

        self.assertIn(b'version = "1.3.0"\r\n', self.cargo.read_bytes())
        self.assertIn('"version": "1.3.0"', self.server.read_text(encoding="utf-8"))
        releases_text = self.releases_ts.read_text(encoding="utf-8")
        self.assertIn("slug: 'v1-3-0'", releases_text)
        self.assertLess(
            releases_text.index("version: 'v1.3.0'"),
            releases_text.index("version: 'v1.2.2'"),
        )
        self.assertEqual(releases_text.count("version: 'v1.3.0'"), 1)
        self.assertIn("**MCP**: Add tool discovery.", releases_text)

        docs = self.releases_doc.read_text(encoding="utf-8")
        self.assertIn("## Latest release: v1.3.0 (`master` branch)", docs)
        self.assertIn("| **v1.3.0** | 2027-01-02 |", docs)
        self.assertIn("| v1.2.2 | 2026-12-23 | Old theme |", docs)
        self.assertIn("## v1.3.0 — Add tool discovery", docs)
        self.assertLess(docs.index("## v1.3.0"), docs.index("## v1.2.2"))
        self.assertIn("## Downloading and upgrading", docs)
        self.assertNotIn(b"\n", self.releases_doc.read_bytes().replace(b"\r\n", b""))

        status = self.status_doc.read_text(encoding="utf-8")
        self.assertIn("**Latest published release:** v1.3.0 (2027-01-02)", status)
        self.assertIn("**Status page updated:** 2027-01-02.", status)

        changelog = self.changelog.read_text(encoding="utf-8")
        self.assertLess(changelog.index("## v1.3.0"), changelog.index("## v1.2.2"))
        self.assertIn("### Features", changelog)
        self.assertIn("- Add tool discovery.", changelog)
        self.assertNotIn("bump version to 1.2.2", changelog)

        snapshot = {
            path: path.read_bytes()
            for path in (
                self.cargo,
                self.server,
                self.releases_ts,
                self.releases_doc,
                self.status_doc,
                self.changelog,
            )
        }
        self.assertEqual(self.run_main(args, subjects), 0)
        for path, content in snapshot.items():
            self.assertEqual(path.read_bytes(), content, f"{path} changed on second run")

    def test_invalid_version_fails_without_writes(self) -> None:
        before = self.cargo.read_bytes()
        with contextlib.redirect_stderr(io.StringIO()):
            code = self.run_main(["--version", "bad"], [])
        self.assertEqual(code, 1)
        self.assertEqual(self.cargo.read_bytes(), before)


if __name__ == "__main__":
    unittest.main()
