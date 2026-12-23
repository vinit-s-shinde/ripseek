from __future__ import annotations

import contextlib
import io
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPTS_DIR = Path(__file__).resolve().parents[1]
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

from release_tools import site_links  # noqa: E402


class SiteLinksTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temp = tempfile.TemporaryDirectory()
        self.dist = Path(self.temp.name) / "dist"
        (self.dist / "docs").mkdir(parents=True)
        (self.dist / "about").mkdir(parents=True)
        (self.dist / "assets").mkdir(parents=True)
        (self.dist / "index.html").write_text(
            """
            <html><body>
              <a id="local" href="/docs/">Docs</a>
              <a href="/docs/#intro">Intro</a>
              <a href="about/">About</a>
              <a href="about/#team">Team</a>
              <a href="/assets/file.txt">Asset</a>
              <a href="https://example.com/external">External</a>
              <a href="mailto:test@example.com">Mail</a>
              <a href="javascript:void(0)">JS</a>
              <a href="#local">Local</a>
              <img src="/assets/logo.svg" alt="logo">
            </body></html>
            """,
            encoding="utf-8",
        )
        (self.dist / "docs" / "index.html").write_text(
            '<html><body><h1 id="intro">Intro</h1></body></html>',
            encoding="utf-8",
        )
        (self.dist / "about" / "index.html").write_text(
            '<html><body><h2 id="team">Team</h2></body></html>',
            encoding="utf-8",
        )
        (self.dist / "assets" / "file.txt").write_text("asset", encoding="utf-8")
        (self.dist / "assets" / "logo.svg").write_text(
            "<svg></svg>", encoding="utf-8"
        )

    def tearDown(self) -> None:
        self.temp.cleanup()

    def test_valid_site_passes(self) -> None:
        failures, checked, html_count = site_links.check_site_links(self.dist)
        self.assertEqual(failures, [])
        self.assertEqual(html_count, 3)
        self.assertGreaterEqual(checked, 7)

    def test_missing_links_anchors_and_replacement_chars_fail(self) -> None:
        (self.dist / "index.html").write_text(
            """
            <html><body>
              <a href="/missing/">Missing page</a>
              <a href="/docs/#nope">Missing anchor</a>
              <a href="../outside">Escape</a>
              <a href="/empty-dir/">Empty dir</a>
              <a href="/assets/file.txt#frag">Asset fragment</a>
              <p>Broken \ufffd char</p>
            </body></html>
            """,
            encoding="utf-8",
        )
        (self.dist / "empty-dir").mkdir()
        failures, _checked, _html_count = site_links.check_site_links(self.dist)
        joined = "\n".join(failures)
        self.assertIn("missing file or directory", joined)
        self.assertIn("missing anchor #nope", joined)
        self.assertIn("path escapes site root", joined)
        self.assertIn("directory has no index.html", joined)
        self.assertIn("targets non-HTML asset", joined)
        self.assertIn("U+FFFD", joined)

    def test_missing_dist_and_no_replacement_flag(self) -> None:
        failures, _c, _h = site_links.check_site_links(self.dist / "does-not-exist")
        self.assertEqual(len(failures), 1)
        (self.dist / "about" / "index.html").write_text(
            '<html><body><h2 id="team">Team</h2>\ufffd</body></html>',
            encoding="utf-8",
        )
        failures, _c, _h = site_links.check_site_links(
            self.dist, check_replacement=False
        )
        self.assertEqual(failures, [])

    def test_cli_exit_codes(self) -> None:
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(site_links.main(["--dist", str(self.dist)]), 0)
        (self.dist / "index.html").write_text(
            '<a href="/missing/">Missing</a>', encoding="utf-8"
        )
        with contextlib.redirect_stderr(io.StringIO()) as stderr:
            self.assertEqual(site_links.main(["--dist", str(self.dist)]), 1)
        self.assertIn("Site link check failed", stderr.getvalue())


if __name__ == "__main__":
    unittest.main()
