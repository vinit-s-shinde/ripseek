"""Call-graph impact and token-budgeted pack benchmark cases."""

from __future__ import annotations

from pathlib import Path
from typing import Any

from ..constants import PACK_QUERY

def build_impact_cases(
    binary: Path, rust_file: str, typescript_file: str
) -> list[dict[str, Any]]:
    b = str(binary)
    return [
        {
            "id": "impact_rust_depth2",
            "tool": "ripseek",
            "mode": "impact --depth 2 handle_request_0 (Rust)",
            "command": [b, "impact", "handle_request_0", "--file", rust_file, "--depth", "2", "."],
            "commandLabel": "impact handle_request_0 --file <rust> --depth 2 .",
            "family": "impact_rust",
            "baseline": True,
            "note": "Blast-radius diffusion at depth 2 with a fresh index.bin.",
        },
        {
            "id": "impact_rust_default",
            "tool": "ripseek",
            "mode": "impact (default depth 4) handle_request_0 (Rust)",
            "command": [b, "impact", "handle_request_0", "--file", rust_file, "."],
            "commandLabel": "impact handle_request_0 --file <rust> .",
            "family": "impact_rust",
            "baseline": False,
            "compareTo": "impact_rust_depth2",
            "note": "Default traversal depth (4) with a fresh index.bin.",
        },
        {
            "id": "impact_ts_depth2",
            "tool": "ripseek",
            "mode": "impact --depth 2 handleRequest0 (TypeScript)",
            "command": [b, "impact", "handleRequest0", "--file", typescript_file, "--depth", "2", "."],
            "commandLabel": "impact handleRequest0 --file <ts> --depth 2 .",
            "family": "impact_ts",
            "baseline": True,
            "note": "Blast-radius diffusion at depth 2 with a fresh index.bin.",
        },
        {
            "id": "impact_ts_default",
            "tool": "ripseek",
            "mode": "impact (default depth 4) handleRequest0 (TypeScript)",
            "command": [b, "impact", "handleRequest0", "--file", typescript_file, "."],
            "commandLabel": "impact handleRequest0 --file <ts> .",
            "family": "impact_ts",
            "baseline": False,
            "compareTo": "impact_ts_depth2",
            "note": "Default traversal depth (4) with a fresh index.bin.",
        },
    ]


def build_pack_cases(binary: Path) -> list[dict[str, Any]]:
    b = str(binary)
    return [
        {
            "id": f"pack_{budget}",
            "tool": "ripseek",
            "mode": f"pack --max-tokens {budget}",
            "command": [b, "pack", "--query", PACK_QUERY, "--max-tokens", str(budget), "."],
            "commandLabel": f"pack --query \"{PACK_QUERY}\" --max-tokens {budget} .",
            "family": "pack",
            "baseline": False,
            "maxTokens": budget,
            "note": f"Hard output budget of {budget} tokens with a fresh index.bin.",
        }
        for budget in (400, 1500, 4000)
    ]
