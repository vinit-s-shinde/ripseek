"""Unindexed vs indexed comparisons for map, sym, shape, and dedup."""

from __future__ import annotations

from pathlib import Path
from typing import Any

from ..constants import TOKEN

def build_indexed_cases(binary: Path) -> tuple[list[dict[str, Any]], list[dict[str, Any]]]:
    b = str(binary)
    specs: list[tuple[str, str, list[str], str]] = [
        (
            "map",
            "map --max-lines 120",
            [b, "map", ".", "--max-lines", "120"],
            "map_plain",
        ),
        (
            "map_max_per_file",
            "map --max-lines 120 --max-per-file 3",
            [b, "map", ".", "--max-lines", "120", "--max-per-file", "3"],
            "map_cap",
        ),
        (
            "sym_full",
            "sym handle_request_0 --path .",
            [b, "sym", "handle_request_0", "--path", "."],
            "sym_full",
        ),
        (
            "sym_signature",
            "sym handle_request_0 --path . --signature-only",
            [b, "sym", "handle_request_0", "--path", ".", "--signature-only"],
            "sym_signature",
        ),
        (
            "search_shape",
            f"search -a -F --shape {TOKEN} src/rust src/java",
            [b, "-a", "-F", "--shape", TOKEN, "src/rust", "src/java"],
            "search_shape",
        ),
        (
            "search_dedup",
            f"search -a -F --dedup {TOKEN} src/rust src/java",
            [b, "-a", "-F", "--dedup", TOKEN, "src/rust", "src/java"],
            "search_dedup",
        ),
    ]
    unindexed: list[dict[str, Any]] = []
    indexed: list[dict[str, Any]] = []
    for key, base_mode, command, family in specs:
        unindexed_id = f"{key}_unindexed"
        indexed_id = f"{key}_indexed"
        unindexed.append(
            {
                "id": unindexed_id,
                "tool": "ripseek",
                "mode": f"{base_mode} (no index.bin)",
                "command": command,
                "commandLabel": base_mode,
                "family": family,
                "baseline": True,
                "indexed": False,
                "note": "Measured while .ripseek/index.bin is absent.",
            }
        )
        indexed.append(
            {
                "id": indexed_id,
                "tool": "ripseek",
                "mode": f"{base_mode} (with index.bin)",
                "command": command,
                "commandLabel": base_mode,
                "family": family,
                "baseline": False,
                "compareTo": unindexed_id,
                "indexed": True,
                "note": "Measured with a fresh .ripseek/index.bin.",
            }
        )
    return unindexed, indexed
