#!/usr/bin/env python3
"""Prepare release metadata from Conventional Commits.

Updates ``Cargo.toml``, ``server.json``, ``site/src/data/releases.ts``,
``site/src/content/docs/docs/releases.md``, ``status.md``, and ``CHANGELOG.md``
idempotently for a requested version. Maintainers can then review the changes,
open a pull request, and tag after merge.

Usage:
    python scripts/release_prep.py --version 1.3.0 --since-ref v1.2.2
"""

from __future__ import annotations

import argparse
import datetime as dt
import re
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path
from typing import Iterable

from . import versioning
from .common import (
    ROOT,
    detect_newline,
    normalize_newlines,
    read_raw,
    restore_newlines,
    slug_for_version,
    strip_v_prefix,
    validate_version,
    write_raw,
)

GROUP_ORDER = (
    ("Features", {"feat"}),
    ("Fixes and performance", {"fix", "perf"}),
    ("Documentation and maintenance", {
        "docs",
        "test",
        "refactor",
        "chore",
        "ci",
        "build",
        "style",
        "revert",
        "other",
    }),
)
SCOPE_LABELS = {
    "mcp": "MCP",
    "ci": "CI",
    "cli": "CLI",
    "api": "API",
    "release": "Release",
}

CONVENTIONAL_RE = re.compile(
    r"^(?P<type>[A-Za-z]+)(?:\((?P<scope>[^)]+)\))?(?P<breaking>!)?:\s*(?P<desc>.+)$"
)


@dataclass(frozen=True)
class Commit:
    type: str
    scope: str | None
    breaking: bool
    description: str
    raw: str


def _sentence(text: str) -> str:
    cleaned = re.sub(r"\s+", " ", text).strip()
    if not cleaned:
        return cleaned
    cleaned = cleaned[0].upper() + cleaned[1:]
    if cleaned.endswith((".", "!", "?")):
        return cleaned
    return cleaned + "."


def parse_commit(subject: str) -> Commit:
    raw = subject.strip()
    match = CONVENTIONAL_RE.match(raw)
    if not match:
        return Commit(
            type="other",
            scope=None,
            breaking=False,
            description=_sentence(raw),
            raw=raw,
        )
    commit_type = match.group("type").lower()
    scope = (match.group("scope") or "").strip() or None
    breaking = bool(match.group("breaking"))
    description = _sentence(match.group("desc"))
    if breaking and not description.lower().startswith("breaking:"):
        description = f"Breaking: {description}"
    return Commit(
        type=commit_type,
        scope=scope,
        breaking=breaking,
        description=description,
        raw=raw,
    )


def parse_commits(subjects: Iterable[str]) -> list[Commit]:
    commits: list[Commit] = []
    for subject in subjects:
        cleaned = subject.strip()
        if not cleaned:
            continue
        commit = parse_commit(cleaned)
        if commit.type == "chore" and (commit.scope or "").lower() == "release":
            continue
        commits.append(commit)
    return commits


def group_commits(commits: Iterable[Commit]) -> list[tuple[str, list[Commit]]]:
    grouped = [(name, []) for name, _ in GROUP_ORDER]
    types = {name: types for name, types in GROUP_ORDER}
    for commit in commits:
        commit_type = commit.type if commit.type in {
            item for group_types in types.values() for item in group_types
        } else "other"
        for index, (name, _) in enumerate(GROUP_ORDER):
            if commit_type in types[name]:
                grouped[index][1].append(commit)
                break
    return [(name, items) for name, items in grouped if items]


def content_label(commit: Commit) -> str:
    if commit.scope:
        key = commit.scope.lower()
        if key in SCOPE_LABELS:
            return SCOPE_LABELS[key]
        return re.sub(r"[-_]+", " ", commit.scope).strip().title()
    labels = {
        "feat": "Feature",
        "fix": "Fix",
        "perf": "Performance",
        "docs": "Docs",
        "test": "Tests",
        "refactor": "Refactoring",
        "chore": "Maintenance",
        "ci": "CI",
        "build": "Build",
        "style": "Styling",
        "revert": "Revert",
        "other": "Change",
    }
    return labels.get(commit.type, commit.type.title())


def default_title(version: str, commits: list[Commit]) -> str:
    bare = strip_v_prefix(version)
    if not commits:
        return f"ripseek v{bare} — Release Notes"
    feature = next((c for c in commits if c.type == "feat"), commits[0])
    summary = feature.description.rstrip(".")
    return f"ripseek v{bare} — {summary}"


def default_description(version: str, commits: list[Commit]) -> str:
    bare = strip_v_prefix(version)
    if not commits:
        return f"Release updates for ripseek v{bare}."
    parts = [commit.description.rstrip(".") for commit in commits[:2] if commit.description]
    if not parts:
        return f"Release updates for ripseek v{bare}."
    return ". ".join(parts) + "."


def theme_from_title(version: str, title: str) -> str:
    bare = strip_v_prefix(version)
    pattern = re.compile(
        rf"^ripseek\s+v?{re.escape(bare)}\s*[—–-]\s*(?P<theme>.+)$", re.IGNORECASE
    )
    match = pattern.match(title.strip())
    return match.group("theme").strip() if match else title.strip()


def build_highlights(commits: list[Commit], *, limit: int = 6) -> list[str]:
    if not commits:
        return ["Release metadata and version updates"]
    return [commit.description for commit in commits[:limit]]


def build_release_content(version: str, commits: list[Commit]) -> str:
    bare = strip_v_prefix(version)
    lines = [f"## What's New in v{bare}", ""]
    if commits:
        for commit in commits:
            lines.append(f"- **{content_label(commit)}**: {commit.description}")
    else:
        lines.append(f"- **Release**: Version v{bare} published.")
    return "\n".join(lines) + "\n"


def build_changelog_section(
    version: str, groups: list[tuple[str, list[Commit]]]
) -> str:
    bare = strip_v_prefix(version)
    lines = [f"## v{bare}", ""]
    if not groups:
        lines.extend(["### Documentation and maintenance", "", "- Release metadata updated."])
    else:
        for group_name, commits in groups:
            lines.extend([f"### {group_name}", ""])
            lines.extend(f"- {commit.description}" for commit in commits)
            lines.append("")
    return "\n".join(lines).rstrip("\n") + "\n"


def build_docs_section(
    version: str,
    date: str,
    title: str,
    description: str,
    commits: list[Commit],
) -> str:
    bare = strip_v_prefix(version)
    theme = theme_from_title(version, title)
    lines = [f"## v{bare} — {theme}", "", f"Released {date}. {description}", ""]
    if commits:
        lines.extend(
            f"- **{content_label(commit)}:** {commit.description}" for commit in commits
        )
    else:
        lines.append("- Release metadata updated.")
    return "\n".join(lines) + "\n"


def escape_js_single(text: str) -> str:
    single_line = re.sub(r"[\r\n]+", " ", text).strip()
    return single_line.replace("\\", "\\\\").replace("'", "\\'")


def encode_template_literal(text: str) -> str:
    normalized = text.replace("\r\n", "\n").replace("\r", "\n")
    escaped = (
        normalized.replace("\\", "\\\\")
        .replace("`", "\\`")
        .replace("${", "\\${")
    )
    return escaped.replace("\n", "\\n")


def render_release_entry(
    version: str,
    date: str,
    title: str,
    description: str,
    highlights: list[str],
    content: str,
) -> str:
    bare = strip_v_prefix(version)
    slug = slug_for_version(bare)
    lines = [
        "\t{",
        f"\t\tslug: '{escape_js_single(slug)}',",
        f"\t\tversion: 'v{escape_js_single(bare)}',",
        f"\t\tdate: '{escape_js_single(date)}',",
        f"\t\ttitle: '{escape_js_single(title)}',",
        "\t\tdescription:",
        f"\t\t\t'{escape_js_single(description)}',",
        "\t\thighlights: [",
    ]
    lines.extend(f"\t\t\t'{escape_js_single(item)}'," for item in highlights)
    lines.extend(
        [
            "\t\t],",
            f"\t\tcontent: `{encode_template_literal(content)}`,",
            "\t},",
        ]
    )
    return "\n".join(lines)


def _find_matching_brace(text: str, brace_index: int) -> int:
    depth = 0
    index = brace_index
    while index < len(text):
        char = text[index]
        if char in {"'", '"', "`"}:
            quote = char
            index += 1
            while index < len(text):
                inner = text[index]
                if inner == "\\":
                    index += 2
                    continue
                if inner == quote:
                    break
                index += 1
        elif char == "{":
            depth += 1
        elif char == "}":
            depth -= 1
            if depth == 0:
                return index
        index += 1
    raise ValueError("Unbalanced braces while locating existing release entry")


def _release_entry_span(text: str, version: str) -> tuple[int, int] | None:
    bare = strip_v_prefix(version)
    match = re.search(
        rf"(?m)^\t\tversion: ['\"]v{re.escape(bare)}['\"],$", text
    )
    if not match:
        return None
    start = text.rfind("\t{\n", 0, match.start())
    if start == -1 or (start > 0 and text[start - 1] != "\n"):
        raise ValueError("Could not locate release entry start")
    close = _find_matching_brace(text, start + 1)
    end = close + 1
    if end < len(text) and text[end] == ",":
        end += 1
    if end < len(text) and text[end] == "\n":
        end += 1
    return start, end


def update_releases_ts(text: str, version: str, entry: str) -> str:
    normalized = normalize_newlines(text)
    span = _release_entry_span(normalized, version)
    if span is not None:
        start, end = span
        updated = normalized[:start] + entry + "\n" + normalized[end:]
    else:
        marker = "export const releasesData: ReleaseItem[] = [\n"
        if marker not in normalized:
            raise ValueError("releases.ts is missing the releasesData array")
        updated = normalized.replace(marker, marker + entry + "\n", 1)
    return updated


def _strip_latest_bold(row: str) -> str:
    return re.sub(r"^\|\s*\*\*(v[^|*]+)\*\*\s*\|", r"| \1 |", row)


def update_releases_md(
    text: str,
    version: str,
    date: str,
    title: str,
    description: str,
    commits: list[Commit],
) -> str:
    bare = strip_v_prefix(version)
    slug = slug_for_version(bare)
    theme = theme_from_title(version, title)
    normalized = normalize_newlines(text)

    normalized, heading_count = re.subn(
        r"(?m)^## Latest release: .*$",
        f"## Latest release: v{bare} (`master` branch)",
        normalized,
        count=1,
    )
    if heading_count != 1:
        raise ValueError("releases.md is missing the latest release heading")

    normalized, intro_count = re.subn(
        r"(?m)^(The current `master` branch is released as \*\*)v[^*]+(\*\*)",
        rf"\g<1>v{bare}\g<2>",
        normalized,
        count=1,
    )
    if intro_count != 1:
        raise ValueError("releases.md is missing the latest release summary line")

    lines = normalized.split("\n")
    try:
        header_index = next(
            index
            for index, line in enumerate(lines)
            if line.strip() == "| Version | Date | Theme | Release page |"
        )
    except StopIteration as exc:
        raise ValueError("releases.md is missing the releases table") from exc

    row_index = header_index + 2
    rows: list[str] = []
    while row_index < len(lines) and lines[row_index].startswith("|"):
        rows.append(lines[row_index])
        row_index += 1

    kept_rows = [
        _strip_latest_bold(row)
        for row in rows
        if f"[/releases/{slug}/]" not in row
    ]
    theme_cell = theme.replace("|", "\\|")
    new_row = f"| **v{bare}** | {date} | {theme_cell} | [/releases/{slug}/](/releases/{slug}/) |"
    lines[header_index + 2 : row_index] = [new_row] + kept_rows
    updated = "\n".join(lines)

    down_marker = "## Downloading and upgrading"
    if down_marker not in updated:
        raise ValueError("releases.md is missing the download section")
    before, after = updated.split(down_marker, 1)

    first_section = re.search(r"(?m)^## v\d", before)
    if first_section:
        prefix = before[: first_section.start()]
        sections_text = before[first_section.start() :]
    else:
        prefix = before
        sections_text = ""

    section_matches = list(re.finditer(r"(?m)^## .*$", sections_text))
    kept_sections: list[str] = []
    for index, match in enumerate(section_matches):
        end = (
            section_matches[index + 1].start()
            if index + 1 < len(section_matches)
            else len(sections_text)
        )
        section = sections_text[match.start() : end]
        if re.match(rf"^## v{re.escape(bare)}(?:\s|$)", section):
            continue
        kept_sections.append(section.strip("\n"))

    new_section = build_docs_section(version, date, title, description, commits)
    ordered = [new_section.strip("\n")] + kept_sections
    rebuilt = (
        prefix.rstrip("\n")
        + "\n\n"
        + "\n\n".join(ordered)
        + "\n\n"
        + down_marker
        + after
    )
    return rebuilt


def update_status_doc(text: str, version: str, date: str, description: str) -> str:
    bare = strip_v_prefix(version)
    summary = description.strip()
    if not summary.endswith("."):
        summary += "."
    normalized = normalize_newlines(text)
    normalized, latest_count = re.subn(
        r"(?m)^\*\*Latest published release:\*\* .*$",
        lambda _match: (
            f"**Latest published release:** v{bare} ({date}) — {summary}"
        ),
        normalized,
        count=1,
    )
    if latest_count != 1:
        raise ValueError("status.md is missing the latest published release line")
    normalized, updated_count = re.subn(
        r"(?m)^\*\*Status page updated:\*\* .*$",
        f"**Status page updated:** {date}.",
        normalized,
        count=1,
    )
    if updated_count != 1:
        raise ValueError("status.md is missing the status page updated line")
    return normalized


def update_changelog(text: str, version: str, section: str) -> str:
    bare = strip_v_prefix(version)
    normalized = normalize_newlines(text)
    matches = list(re.finditer(r"(?m)^## .*$", normalized))
    if matches:
        header = normalized[: matches[0].start()]
        sections: list[str] = []
        for index, match in enumerate(matches):
            end = (
                matches[index + 1].start()
                if index + 1 < len(matches)
                else len(normalized)
            )
            section_text = normalized[match.start() : end]
            if re.match(rf"^## v{re.escape(bare)}(?:\s|$)", section_text):
                continue
            sections.append(section_text.strip("\n"))
    else:
        header = normalized
        sections = []

    ordered = [section.strip("\n")] + sections
    return header.rstrip("\n") + "\n\n" + "\n\n".join(ordered) + "\n"


def _apply_text_update(path: Path, transform) -> bool:
    raw = read_raw(path)
    normalized = normalize_newlines(raw)
    updated = transform(normalized)
    if updated == normalized:
        return False
    write_raw(path, restore_newlines(updated, detect_newline(raw)))
    return True


def collect_commit_subjects(
    since_ref: str | None = None, repo: Path = ROOT
) -> list[str]:
    resolved_ref = since_ref
    if not resolved_ref:
        tags = subprocess.run(
            [
                "git",
                "-C",
                str(repo),
                "tag",
                "--merged",
                "HEAD",
                "--list",
                "v[0-9]*",
                "--sort=-v:refname",
            ],
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            check=False,
        )
        if tags.returncode != 0:
            raise ValueError(f"git tag failed: {tags.stderr.strip()}")
        candidates = [line.strip() for line in tags.stdout.splitlines() if line.strip()]
        resolved_ref = candidates[0] if candidates else None

    command = [
        "git",
        "-C",
        str(repo),
        "log",
        "--no-merges",
        "--reverse",
        "--format=%s",
    ]
    command.append(f"{resolved_ref}..HEAD" if resolved_ref else "HEAD")
    result = subprocess.run(
        command,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=False,
    )
    if result.returncode != 0:
        raise ValueError(f"git log failed: {result.stderr.strip()}")
    return [line.strip() for line in result.stdout.splitlines() if line.strip()]


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", required=True, help="Target version (X.Y.Z)")
    parser.add_argument(
        "--date",
        default=dt.date.today().isoformat(),
        help="Release date in YYYY-MM-DD format (default: today)",
    )
    parser.add_argument(
        "--title",
        help="Override the full release title (default derived from commits)",
    )
    parser.add_argument(
        "--description",
        help="Override the release description (default derived from commits)",
    )
    parser.add_argument(
        "--since-ref",
        help="Git ref to start commit notes from (default: latest reachable v* tag)",
    )
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)

    bare = strip_v_prefix(args.version.strip())
    failures = validate_version(bare, "version")
    if failures:
        for failure in failures:
            print(f"error: {failure}", file=sys.stderr)
        return 1

    try:
        dt.date.fromisoformat(args.date)
    except ValueError:
        print(
            f"error: --date {args.date!r} is not a valid YYYY-MM-DD date",
            file=sys.stderr,
        )
        return 1

    try:
        subjects = collect_commit_subjects(args.since_ref)
        commits = parse_commits(subjects)
        title = re.sub(r"\s+", " ", args.title or default_title(bare, commits)).strip()
        description = re.sub(
            r"\s+", " ", args.description or default_description(bare, commits)
        ).strip()
        groups = group_commits(commits)
        highlights = build_highlights(commits)
        content = build_release_content(bare, commits)
        entry = render_release_entry(
            bare, args.date, title, description, highlights, content
        )
        changelog_section = build_changelog_section(bare, groups)
        docs_section = build_docs_section(
            bare, args.date, title, description, commits
        )

        # Validate release file shapes before mutating any files.
        update_releases_md(
            read_raw(versioning.RELEASES_DOC),
            bare,
            args.date,
            title,
            description,
            commits,
        )
        update_status_doc(
            read_raw(versioning.STATUS_DOC), bare, args.date, description
        )
        update_changelog(read_raw(versioning.CHANGELOG), bare, changelog_section)
    except (ValueError, OSError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1

    changed: list[str] = []
    if versioning.write_cargo_version(bare):
        changed.append("Cargo.toml")
    if versioning.sync_server_json(bare):
        changed.append("server.json")

    updates = [
        (
            versioning.RELEASES_TS,
            lambda text: update_releases_ts(text, bare, entry),
        ),
        (
            versioning.RELEASES_DOC,
            lambda text: update_releases_md(
                text, bare, args.date, title, description, commits
            ),
        ),
        (
            versioning.STATUS_DOC,
            lambda text: update_status_doc(text, bare, args.date, description),
        ),
        (
            versioning.CHANGELOG,
            lambda text: update_changelog(text, bare, changelog_section),
        ),
    ]
    for path, transform in updates:
        if _apply_text_update(path, transform):
            changed.append(path.relative_to(ROOT).as_posix() if path.is_relative_to(ROOT) else str(path))

    validation_failures = []
    validation_failures.extend(versioning.check_server_json(bare))
    validation_failures.extend(versioning.check_release_metadata(bare))
    if validation_failures:
        print("Release prep validation failed:", file=sys.stderr)
        for failure in validation_failures:
            print(f"- {failure}", file=sys.stderr)
        return 1

    if changed:
        print(f"Prepared release v{bare}:")
        for item in changed:
            print(f"- {item}")
    else:
        print(f"Release metadata for v{bare} is already up to date.")
    print("Next: review the diff, run checks, commit, and tag after merging.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
