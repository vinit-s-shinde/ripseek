#!/usr/bin/env python3
"""Compatibility wrapper for ``scripts/release_tools/packaging_cli.py``."""

from __future__ import annotations

import sys
from pathlib import Path

SCRIPTS_DIR = Path(__file__).resolve().parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

from release_tools.packaging_cli import main

if __name__ == "__main__":
    raise SystemExit(main())
