#!/usr/bin/env python3
"""Cross-platform benchmark harness for ripseek.

The implementation lives in the ``benchmark_suite`` package next to this
script. This entry point preserves the existing CLI:

    python benches/benchmark.py run   --binary target/release/ripseek
    python benches/benchmark.py merge --input-dir bench-results
"""

from __future__ import annotations

from benchmark_suite.cli import main

if __name__ == "__main__":
    raise SystemExit(main())
