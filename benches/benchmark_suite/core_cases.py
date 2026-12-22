"""Baseline mixed-heavy-v1 cases for startup, search, map, and read."""

from __future__ import annotations

import shutil
from pathlib import Path
from typing import Any, Sequence

from .constants import GREP_REGEX, REGEX, TOKEN
from .environment import host_os, powershell_command

def startup_cases(binary: Path) -> list[dict[str, Any]]:
    cases: list[dict[str, Any]] = [
        {
            "id": "ripseek_version",
            "tool": "ripseek",
            "mode": "--version",
            "command": [str(binary), "--version"],
            "family": "startup",
            "baseline": True,
        }
    ]
    if host_os() == "windows":
        shell = powershell_command()
        if shell:
            tool = "pwsh" if Path(shell[0]).name.lower().startswith("pwsh") else "powershell"
            cases.append(
                {
                    "id": f"{tool}_startup",
                    "tool": tool,
                    "mode": "-NoProfile -Command exit",
                    "command": [*shell, "exit"],
                    "family": "startup",
                    "baseline": False,
                    "compareTo": "ripseek_version",
                }
            )
        if shutil.which("powershell") and not any(
            item["id"] == "powershell_startup" for item in cases
        ):
            cases.append(
                {
                    "id": "powershell_startup",
                    "tool": "powershell",
                    "mode": "-NoProfile -Command exit",
                    "command": [
                        shutil.which("powershell") or "powershell",
                        "-NoLogo",
                        "-NoProfile",
                        "-Command",
                        "exit",
                    ],
                    "family": "startup",
                    "baseline": False,
                    "compareTo": "ripseek_version",
                }
            )
    else:
        cases.append(
            {
                "id": "grep_startup",
                "tool": "grep",
                "mode": "--version",
                "command": ["grep", "--version"],
                "family": "startup",
                "baseline": False,
                "compareTo": "ripseek_version",
            }
        )
    return cases


def search_cases(binary: Path) -> list[dict[str, Any]]:
    cases: list[dict[str, Any]] = [
        {
            "id": "rs_agent",
            "tool": "ripseek",
            "mode": "-a -F (agent, capped 100)",
            "command": [str(binary), "-a", "-F", TOKEN, "."],
            "family": "agent",
            "baseline": True,
            "compareTo": "rs_count_literal",
            "note": "Early-exit mode; compare with the full count row, not as identical work.",
        },
        {
            "id": "rs_count_literal",
            "tool": "ripseek",
            "mode": "-c -F (count, literal)",
            "command": [str(binary), "-c", "-F", TOKEN, "."],
            "family": "literal",
            "baseline": True,
        },
        {
            "id": "rs_count_literal_no_ignore",
            "tool": "ripseek",
            "mode": "-c -F --no-ignore",
            "command": [str(binary), "-c", "-F", TOKEN, "--no-ignore", "."],
            "family": "literal_full",
            "baseline": True,
            "note": "Same file set as the OS built-ins: ignored dependency trees included.",
        },
        {
            "id": "rs_count_regex",
            "tool": "ripseek",
            "mode": "-c (complex regex)",
            "command": [str(binary), "-c", REGEX, "."],
            "family": "regex",
            "baseline": True,
        },
        {
            "id": "rs_count_ext",
            "tool": "ripseek",
            "mode": "-c -e rs -F (extension filter)",
            "command": [str(binary), "-c", "-e", "rs", "-F", TOKEN, "."],
            "family": "ext",
            "baseline": True,
        },
    ]

    if host_os() == "windows":
        cases.extend(
            [
                {
                    "id": "findstr_literal",
                    "tool": "findstr",
                    "mode": "/S /N /C (literal)",
                    "command": ["findstr", "/S", "/N", f"/C:{TOKEN}", "*"],
                    "family": "literal",
                    "baseline": False,
                    "compareTo": "rs_count_literal",
                    "note": "Not ignore-aware; scans node_modules and target too.",
                },
            ]
        )
        shell = powershell_command()
        if shell:
            tool = "pwsh" if Path(shell[0]).name.lower().startswith("pwsh") else "powershell"
            cases.append(
                {
                    "id": f"{tool}_literal",
                    "tool": tool,
                    "mode": "Get-ChildItem | Select-String",
                    "command": [
                        *shell,
                        "Get-ChildItem -LiteralPath . -Recurse -File -ErrorAction SilentlyContinue | Select-String -SimpleMatch -Pattern 'TARGET_TOKEN' -ErrorAction SilentlyContinue",
                    ],
                    "family": "literal",
                    "baseline": False,
                    "compareTo": "rs_count_literal",
                    "note": "Not ignore-aware; scans node_modules and target too.",
                }
            )
            cases.append(
                {
                    "id": f"{tool}_regex",
                    "tool": tool,
                    "mode": "Get-ChildItem | Select-String -Pattern",
                    "command": [
                        *shell,
                        "Get-ChildItem -LiteralPath . -Recurse -File -ErrorAction SilentlyContinue | Select-String -Pattern 'pub\\s+async\\s+fn\\s+handler_\\d+' -ErrorAction SilentlyContinue",
                    ],
                    "family": "regex",
                    "baseline": False,
                    "compareTo": "rs_count_regex",
                    "note": "Not ignore-aware; scans node_modules and target too.",
                }
            )
    else:
        cases.extend(
            [
                {
                    "id": "grep_literal",
                    "tool": "grep",
                    "mode": "-rcF (literal count)",
                    "command": ["grep", "-rcF", TOKEN, "."],
                    "family": "literal",
                    "baseline": False,
                    "compareTo": "rs_count_literal",
                    "note": "Not ignore-aware; scans node_modules and target too.",
                },
                {
                    "id": "grep_regex",
                    "tool": "grep",
                    "mode": "-rcE (regex count)",
                    "command": ["grep", "-rcE", GREP_REGEX, "."],
                    "family": "regex",
                    "baseline": False,
                    "compareTo": "rs_count_regex",
                    "note": "Not ignore-aware; scans node_modules and target too.",
                },
            ]
        )
    return cases


def map_cases(binary: Path) -> list[dict[str, Any]]:
    cases: list[dict[str, Any]] = [
        {
            "id": "rs_map_text",
            "tool": "ripseek",
            "mode": "map --max-lines 300",
            "command": [str(binary), "map", ".", "--max-lines", "300"],
            "family": "map",
            "baseline": True,
        },
        {
            "id": "rs_map_json",
            "tool": "ripseek",
            "mode": "map --json --max-lines 300",
            "command": [str(binary), "map", ".", "--json", "--max-lines", "300"],
            "family": "map_json",
            "baseline": True,
        },
    ]

    if host_os() == "windows":
        cases.append(
            {
                "id": "findstr_definitions",
                "tool": "findstr",
                "mode": "/S /N /R definition regex",
                "command": [
                    "findstr",
                    "/S",
                    "/N",
                    "/R",
                    "/C:^pub fn",
                    "/C:^class ",
                    "/C:^def ",
                    "/C:^export ",
                    "/C:^interface ",
                    "/C:^struct ",
                    "/C:^enum ",
                    "/C:^trait ",
                    "/C:^impl ",
                    "*",
                ],
                "family": "map",
                "baseline": False,
                "compareTo": "rs_map_text",
                "note": "Line-oriented approximation; no AST, no signatures, no bodies stripped.",
            }
        )
        shell = powershell_command()
        if shell:
            tool = "pwsh" if Path(shell[0]).name.lower().startswith("pwsh") else "powershell"
            cases.append(
                {
                    "id": f"{tool}_definitions",
                    "tool": tool,
                    "mode": "Get-ChildItem | Select-String definition regex",
                    "command": [
                        *shell,
                        "Get-ChildItem -LiteralPath . -Recurse -File -ErrorAction SilentlyContinue | Select-String -Pattern '^\\s*(pub\\s+)?(async\\s+)?(fn|class|struct|interface|enum|trait|impl|def|function)\\b' -ErrorAction SilentlyContinue",
                    ],
                    "family": "map",
                    "baseline": False,
                    "compareTo": "rs_map_text",
                    "note": "Line-oriented approximation; no AST, no signatures, no bodies stripped.",
                }
            )
            cases.append(
                {
                    "id": f"{tool}_walk",
                    "tool": tool,
                    "mode": "Get-ChildItem -Recurse -File",
                    "command": [
                        *shell,
                        "Get-ChildItem -LiteralPath . -Recurse -File -ErrorAction SilentlyContinue",
                    ],
                    "family": "walk",
                    "baseline": True,
                    "note": "Traversal-only baseline: no parsing or symbol extraction.",
                }
            )
    else:
        cases.append(
            {
                "id": "grep_definitions",
                "tool": "grep",
                "mode": "-rnE definition regex",
                "command": [
                    "grep",
                    "-rnE",
                    r"^[[:space:]]*(pub[[:space:]]+)?(async[[:space:]]+)?(fn|class|struct|interface|enum|trait|impl|def|function)[[:space:]]",
                    ".",
                ],
                "family": "map",
                "baseline": False,
                "compareTo": "rs_map_text",
                "note": "Line-oriented approximation; no AST, no signatures, no bodies stripped.",
            }
        )
        cases.append(
            {
                "id": "find_walk",
                "tool": "find",
                "mode": "-type f",
                "command": ["find", ".", "-type", "f"],
                "family": "walk",
                "baseline": True,
                "note": "Traversal-only baseline: no parsing or symbol extraction.",
            }
        )
    return cases


def read_cases(binary: Path, targets: Sequence[dict[str, Any]]) -> list[dict[str, Any]]:
    specs = [f"{target['path']}:{target['start']}-{target['end']}" for target in targets]
    cases: list[dict[str, Any]] = [
        {
            "id": "rs_read_text",
            "tool": "ripseek",
            "mode": f"read <{len(specs)} targets>",
            "command": [str(binary), "read", *specs],
            "family": "read",
            "baseline": True,
        },
        {
            "id": "rs_read_json",
            "tool": "ripseek",
            "mode": f"read --json <{len(specs)} targets>",
            "command": [str(binary), "read", "--json", *specs],
            "family": "read_json",
            "baseline": True,
        },
    ]

    if host_os() == "windows":
        shell = powershell_command()
        if shell:
            tool = "pwsh" if Path(shell[0]).name.lower().startswith("pwsh") else "powershell"
            entries = ", ".join(
                f"@{{ Path = '{target['path']}'; Start = {target['start']}; End = {target['end']} }}"
                for target in targets
            )
            script = (
                f"$targets = @({entries}); "
                "foreach ($target in $targets) { "
                "Get-Content -LiteralPath $target.Path -ErrorAction SilentlyContinue | "
                "Select-Object -Skip ($target.Start - 1) -First ($target.End - $target.Start + 1) }"
            )
            cases.append(
                {
                    "id": f"{tool}_read",
                    "tool": tool,
                    "mode": "Get-Content | Select-Object",
                    "command": [*shell, script],
                    "family": "read",
                    "baseline": False,
                    "compareTo": "rs_read_text",
                    "note": "One shell process; each file is read with Get-Content.",
                }
            )
    else:
        lines = ["while IFS='|' read -r path start end; do sed -n \"${start},${end}p\" \"$path\"; done <<'EOF'"]
        lines.extend(
            f"{target['path']}|{target['start']}|{target['end']}" for target in targets
        )
        lines.append("EOF")
        cases.append(
            {
                "id": "sed_read",
                "tool": "sed",
                "mode": "sed -n START,ENDp (loop)",
                "command": ["bash", "-c", "\n".join(lines)],
                "family": "read",
                "baseline": False,
                "compareTo": "rs_read_text",
                "note": "One shell process; one sed invocation per file.",
            }
        )
    return cases
