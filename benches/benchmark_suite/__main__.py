"""Allow ``python -m benchmark_suite`` from the benches directory."""

from .cli import main

if __name__ == "__main__":
    raise SystemExit(main())
