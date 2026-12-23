#!/usr/bin/env python3
"""Compatibility wrapper for ``scripts/release_tools/site_links.py``."""

from __future__ import annotations

import sys
from pathlib import Path

SCRIPTS_DIR = Path(__file__).resolve().parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

from release_tools.site_links import main

if __name__ == "__main__":
    raise SystemExit(main())
