#!/usr/bin/env python3
"""Check internal links, anchors, and replacement characters in the built site.

Usage:
    python scripts/check_site_links.py --dist site/dist
"""

from __future__ import annotations

import argparse
import posixpath
import sys
from dataclasses import dataclass, field
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import unquote, urlsplit

from .common import ROOT

DEFAULT_DIST = ROOT / "site" / "dist"
SKIP_SCHEMES = {
    "http",
    "https",
    "mailto",
    "tel",
    "javascript",
    "data",
    "blob",
    "irc",
    "ftp",
}
LINK_ATTRS = ("href", "src")


@dataclass
class Document:
    path: Path
    ids: set[str] = field(default_factory=set)
    links: list[tuple[str, str, str]] = field(default_factory=list)


class _LinkParser(HTMLParser):
    def __init__(self) -> None:
        super().__init__(convert_charrefs=True)
        self.ids: set[str] = set()
        self.links: list[tuple[str, str, str]] = []

    @staticmethod
    def _add_srcset(value: str, tag: str, links: list[tuple[str, str, str]]) -> None:
        for candidate in value.split(","):
            url = candidate.strip().split(" ", 1)[0].strip()
            if url:
                links.append((tag, "srcset", url))

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        values = {name: (value or "") for name, value in attrs}
        identifier = values.get("id", "").strip()
        if identifier:
            self.ids.add(identifier)
        if tag in {"a", "area"} and values.get("name"):
            self.ids.add(values["name"])
        for attr in LINK_ATTRS:
            value = values.get(attr, "").strip()
            if value:
                self.links.append((tag, attr, value))
        srcset = values.get("srcset", "").strip()
        if srcset:
            self._add_srcset(srcset, tag, self.links)

    def handle_startendtag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        self.handle_starttag(tag, attrs)


def parse_html(path: Path, text: str) -> Document:
    parser = _LinkParser()
    parser.feed(text)
    parser.close()
    return Document(path=path, ids=parser.ids, links=parser.links)


def _relative_label(path: Path, dist: Path) -> str:
    try:
        return path.relative_to(dist).as_posix()
    except ValueError:
        return path.as_posix()


def _resolve_target(
    dist: Path, source: Path, raw_url: str
) -> tuple[Path | None, str, str | None]:
    """Return (target path, fragment, failure reason) for an internal URL."""
    url = raw_url.strip()
    if not url:
        return None, "", "empty URL"
    if url.startswith("//"):
        return None, "", None  # protocol-relative external URL

    parsed = urlsplit(url)
    scheme = parsed.scheme.lower()
    if scheme in SKIP_SCHEMES:
        return None, "", None
    if scheme:
        return None, "", None

    path_part = unquote(parsed.path)
    fragment = unquote(parsed.fragment)

    try:
        source_rel = source.relative_to(dist).as_posix()
    except ValueError:
        source_rel = source.as_posix()

    if not path_part:
        return source, fragment, None

    if path_part.startswith("/"):
        resolved = posixpath.normpath(path_part.lstrip("/"))
    else:
        base_dir = posixpath.dirname(source_rel)
        resolved = posixpath.normpath(posixpath.join(base_dir, path_part))

    if resolved in {".", ""}:
        resolved = ""
    if resolved == ".." or resolved.startswith("../") or resolved.startswith("/"):
        return None, fragment, f"path escapes site root ({resolved!r})"

    candidate = dist / resolved
    if path_part.endswith("/"):
        if not candidate.is_dir():
            return None, fragment, f"missing file or directory ({resolved})"
        index = candidate / "index.html"
        if index.is_file():
            return index, fragment, None
        return None, fragment, f"directory has no index.html ({resolved})"
    if candidate.is_dir():
        index = candidate / "index.html"
        if index.is_file():
            return index, fragment, None
        return None, fragment, f"directory has no index.html ({resolved})"

    if candidate.is_file():
        return candidate, fragment, None
    index = candidate / "index.html"
    if index.is_file():
        return index, fragment, None
    html = candidate.with_name(candidate.name + ".html")
    if html.is_file():
        return html, fragment, None
    return None, fragment, f"missing file or directory ({resolved})"


def check_site_links(
    dist: Path = DEFAULT_DIST, *, check_replacement: bool = True
) -> tuple[list[str], int, int]:
    dist = Path(dist).resolve()
    failures: list[str] = []
    if not dist.is_dir():
        return [f"site dist directory not found: {dist}"], 0, 0

    html_files = sorted(dist.rglob("*.html"))
    if not html_files:
        return [f"no HTML files found under {dist}"], 0, 0

    documents: dict[Path, Document] = {}
    for path in html_files:
        try:
            text = path.read_text(encoding="utf-8")
        except UnicodeDecodeError as exc:
            failures.append(f"{_relative_label(path, dist)}: not valid UTF-8 ({exc})")
            continue
        if check_replacement and "\ufffd" in text:
            failures.append(
                f"{_relative_label(path, dist)}: contains U+FFFD replacement character"
            )
        documents[path.resolve()] = parse_html(path, text)

    checked_links = 0
    for source, document in documents.items():
        source_label = _relative_label(source, dist)
        for tag, attr, raw_url in document.links:
            url = raw_url.strip()
            if not url or url.startswith("//"):
                continue
            parsed = urlsplit(url)
            if parsed.scheme.lower() in SKIP_SCHEMES:
                continue
            if parsed.scheme:
                continue
            checked_links += 1

            target, fragment, reason = _resolve_target(dist, source, url)
            if reason:
                failures.append(
                    f"{source_label}: <{tag} {attr}={raw_url!r}> {reason}"
                )
                continue
            if target is None:
                continue
            target = target.resolve()
            if target.suffix.lower() not in {".html", ".htm"}:
                if fragment:
                    failures.append(
                        f"{source_label}: fragment #{fragment} targets non-HTML asset "
                        f"{_relative_label(target, dist)}"
                    )
                continue
            if not fragment:
                continue
            target_doc = documents.get(target)
            if target_doc is None:
                failures.append(
                    f"{source_label}: anchor #{fragment} targets unparsed HTML file "
                    f"{_relative_label(target, dist)}"
                )
            elif fragment not in target_doc.ids:
                failures.append(
                    f"{source_label}: missing anchor #{fragment} in "
                    f"{_relative_label(target, dist)} (from {raw_url!r})"
                )

    return failures, checked_links, len(html_files)


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--dist",
        default=str(DEFAULT_DIST),
        help="Built static site directory (default: site/dist)",
    )
    parser.add_argument(
        "--no-replacement-check",
        action="store_true",
        help="Skip scanning HTML for U+FFFD replacement characters",
    )
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    failures, checked_links, html_count = check_site_links(
        Path(args.dist), check_replacement=not args.no_replacement_check
    )
    if failures:
        print(
            f"Site link check failed ({len(failures)} issue(s)):", file=sys.stderr
        )
        for failure in failures:
            print(f"- {failure}", file=sys.stderr)
        return 1
    print(
        f"Site links and anchors are valid: {checked_links} internal links across "
        f"{html_count} HTML files."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
