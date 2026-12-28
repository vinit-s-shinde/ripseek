"""Measure a cold handshake, first impact, and overlapping warm impact/read RPCs."""

import argparse
import json
import math
import statistics
import subprocess
import tempfile
import time
from pathlib import Path

from benchmark_suite.suites.mcp import McpClient, McpError


def measure(binary: Path, root: Path, samples: dict[str, list[float]]) -> int:
    client = McpClient(binary, root, timeout=60)
    try:
        client.initialize()
        samples["spawn_initialize"].append((time.perf_counter() - client.spawn_started) * 1000)
        elapsed, _ = client.call_tool("impact", {"symbol": "anchor"})
        samples["first_impact"].append(elapsed)
        pending = {}
        for name, args in [
            ("impact", {"symbol": "anchor"}),
            ("impact", {"symbol": "anchor"}),
            ("read", {"targets": ["probe.txt:1"]}),
        ]:
            started = time.perf_counter()
            rpc = client.send_request("tools/call", {"name": name, "arguments": args})
            pending[rpc] = (name, started)
        deadline = time.perf_counter() + client.timeout
        read_before_last_impact = False
        while pending:
            response = client.receive_response(deadline, "tools/call")
            name, started = pending.pop(response["id"])
            if "error" in response or response["result"].get("isError"):
                raise McpError(str(response)[:500])
            samples["concurrent_" + name].append((time.perf_counter() - started) * 1000)
            if name == "read":
                read_before_last_impact = bool(pending)
        return int(read_before_last_impact)
    finally:
        client.close()


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--runs", type=int, default=20)
    args = parser.parse_args()
    if args.runs < 1:
        parser.error("--runs must be positive")
    binary = args.binary.resolve()
    samples = {key: [] for key in (
        "spawn_initialize", "first_impact", "concurrent_impact", "concurrent_read"
    )}
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        (root / "probe.txt").write_text("ready\n", encoding="utf-8")
        (root / "lib.rs").write_text("pub fn anchor() {}\n" + "".join(
            f"pub fn unrelated_{i}() {{}}\n" for i in range(10_000)
        ), encoding="utf-8")
        subprocess.run([binary, "index", "."], cwd=root, check=True, stdout=subprocess.DEVNULL)
        overlaps = sum(measure(binary, root, samples) for _ in range(args.runs))
    results = {}
    for key, times in samples.items():
        results[key] = {
            "samples": len(times),
            "median_ms": round(statistics.median(times), 3),
            "p95_ms": round(sorted(times)[math.ceil(0.95 * len(times)) - 1], 3),
        }
    print(json.dumps({"reads_before_last_impact": overlaps, "latency": results}, indent=2))


if __name__ == "__main__":
    main()
