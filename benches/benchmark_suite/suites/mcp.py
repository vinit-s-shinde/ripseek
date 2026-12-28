"""Warm MCP stdio benchmark suite and minimal JSON-RPC client."""

from __future__ import annotations

import json
import queue
import re
import statistics
import subprocess
import threading
import time
from pathlib import Path
from typing import Any, Sequence

from ..common import remove_file
from ..constants import MCP_PROTOCOL_VERSION, PACK_QUERY, TOKEN
from ..corpus import read_session_path
from ..process import (
    capture_failure_message,
    failed_row,
    finalize_timed_row,
    process_peak_mb,
    run_capture_once,
)
from ..runner import benchmark_feature_case, output_bytes_extra

class McpError(RuntimeError):
    pass


class McpClient:
    """Minimal newline-delimited JSON-RPC client for ``ripseek serve --mcp``."""

    def __init__(self, binary: Path, corpus_root: Path, timeout: int) -> None:
        self.timeout = timeout
        self.spawn_started = time.perf_counter()
        self._next_id = 0
        self._closed = False
        self._stderr_chunks: list[bytes] = []
        self._stdout_queue: queue.Queue[bytes | None] = queue.Queue()
        try:
            self.process = subprocess.Popen(
                [
                    str(binary),
                    "serve",
                    "--mcp",
                    "--root",
                    str(corpus_root),
                ],
                cwd=str(corpus_root),
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
            )
        except OSError as error:
            raise McpError(f"failed to start MCP server: {error}") from error
        threading.Thread(target=self._drain_stdout, daemon=True).start()
        threading.Thread(target=self._drain_stderr, daemon=True).start()

    def _drain_stdout(self) -> None:
        try:
            while True:
                line = self.process.stdout.readline()
                if not line:
                    break
                self._stdout_queue.put(line)
        except Exception:
            pass
        finally:
            self._stdout_queue.put(None)

    def _drain_stderr(self) -> None:
        try:
            while True:
                chunk = self.process.stderr.read(4096)
                if not chunk:
                    break
                self._stderr_chunks.append(chunk)
        except Exception:
            pass

    def _stderr_text(self) -> str:
        return b"".join(self._stderr_chunks).decode("utf-8", errors="replace")

    def _send(self, payload: dict[str, Any]) -> None:
        if self.process.stdin is None:
            raise McpError("MCP server stdin is closed")
        try:
            line = (json.dumps(payload, separators=(",", ":")) + "\n").encode("utf-8")
            self.process.stdin.write(line)
            self.process.stdin.flush()
        except (OSError, ValueError) as error:
            raise McpError(f"failed to write to MCP server: {error}") from error

    def request(
        self,
        method: str,
        params: dict[str, Any] | None = None,
        timeout: float | None = None,
    ) -> dict[str, Any]:
        request_id = self.send_request(method, params)
        deadline = time.perf_counter() + (timeout if timeout is not None else self.timeout)
        while True:
            decoded = self.receive_response(deadline, method)
            if decoded.get("id") == request_id:
                return decoded

    def send_request(self, method: str, params: dict[str, Any] | None = None) -> int:
        self._next_id += 1
        request_id = self._next_id
        message: dict[str, Any] = {
            "jsonrpc": "2.0",
            "id": request_id,
            "method": method,
        }
        if params is not None:
            message["params"] = params
        self._send(message)
        return request_id

    def receive_response(self, deadline: float, method: str) -> dict[str, Any]:
        while True:
            remaining = deadline - time.perf_counter()
            if remaining <= 0:
                raise McpError(
                    f"MCP request {method} timed out"
                )
            try:
                raw = self._stdout_queue.get(timeout=remaining)
            except queue.Empty as error:
                raise McpError(
                    f"MCP request {method} timed out"
                ) from error
            if raw is None:
                raise McpError(
                    f"MCP server closed stdout while waiting for {method}: "
                    f"{self._stderr_text()[:500]}"
                )
            try:
                decoded = json.loads(raw.decode("utf-8"))
            except (UnicodeDecodeError, json.JSONDecodeError) as error:
                raise McpError(f"invalid JSON from MCP server: {error}") from error
            if "id" in decoded:
                return decoded

    def notify(self, method: str, params: dict[str, Any] | None = None) -> None:
        message: dict[str, Any] = {"jsonrpc": "2.0", "method": method}
        if params is not None:
            message["params"] = params
        self._send(message)

    def initialize(self) -> dict[str, Any]:
        response = self.request(
            "initialize",
            {
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": {"name": "ripseek-benchmark", "version": "1.0"},
            },
        )
        if "error" in response:
            raise McpError(f"initialize failed: {response['error']}")
        result = response.get("result") or {}
        self.notify("notifications/initialized")
        return result

    def call_tool(self, name: str, arguments: dict[str, Any]) -> tuple[float, str]:
        started = time.perf_counter()
        response = self.request(
            "tools/call",
            {"name": name, "arguments": arguments},
        )
        elapsed_ms = (time.perf_counter() - started) * 1000.0
        if "error" in response:
            raise McpError(f"tools/call {name} failed: {response['error']}")
        result = response.get("result") or {}
        content = result.get("content") or []
        text = "".join(
            str(part.get("text", ""))
            for part in content
            if isinstance(part, dict)
        )
        if result.get("isError"):
            raise McpError(f"tools/call {name} returned isError: {text[:500]}")
        return elapsed_ms, text

    def peak_memory_mb(self) -> float | None:
        try:
            return process_peak_mb(self.process.pid)
        except Exception:
            return None

    def close(self) -> None:
        if self._closed:
            return
        self._closed = True
        try:
            if self.process.stdin is not None:
                self.process.stdin.close()
        except Exception:
            pass
        try:
            self.process.wait(timeout=5)
        except Exception:
            try:
                self.process.kill()
            except Exception:
                pass
            try:
                self.process.wait(timeout=5)
            except Exception:
                pass


def start_mcp_server(
    binary: Path, corpus_root: Path, timeout: int
) -> tuple[McpClient, dict[str, Any]]:
    client = McpClient(binary, corpus_root, timeout)
    try:
        init_result = client.initialize()
        return client, init_result
    except Exception:
        client.close()
        raise


def run_mcp_fresh_tool(
    binary: Path,
    corpus_root: Path,
    timeout: int,
    tool: str,
    arguments: dict[str, Any],
) -> dict[str, Any]:
    started = time.perf_counter()
    client = McpClient(binary, corpus_root, timeout)
    try:
        init_result = client.initialize()
        call_ms, text = client.call_tool(tool, arguments)
        peak_mb = client.peak_memory_mb()
    finally:
        client.close()
    e2e_ms = (time.perf_counter() - started) * 1000.0
    return {
        "e2e_ms": e2e_ms,
        "call_ms": call_ms,
        "text": text,
        "peak_mb": peak_mb,
        "init_result": init_result,
    }


def benchmark_mcp_initialize(
    binary: Path,
    corpus_root: Path,
    runs: int,
    timeout: int,
) -> tuple[dict[str, Any], dict[str, Any]]:
    case = {
        "id": "mcp_initialize",
        "tool": "mcp",
        "mode": "initialize handshake (fresh server)",
        "commandLabel": "serve --mcp --root . -> initialize -> notifications/initialized",
        "family": "mcp",
        "baseline": True,
        "note": (
            "Fresh server per run; includes process spawn, initialize, "
            "notifications/initialized, and shutdown."
        ),
    }
    captured: dict[str, Any] = {}
    # Warmup fresh server handshake.
    try:
        client = McpClient(binary, corpus_root, timeout)
        try:
            warm_init = client.initialize()
            client.peak_memory_mb()
            captured.update(warm_init)
        finally:
            client.close()
    except Exception as error:
        return failed_row(case, str(error)), captured

    times: list[float] = []
    peaks: list[float] = []
    codes: list[int] = []
    errors: list[str] = []
    for _ in range(max(1, runs)):
        started = time.perf_counter()
        client: McpClient | None = None
        try:
            client = McpClient(binary, corpus_root, timeout)
            init_result = client.initialize()
            peak_mb = client.peak_memory_mb()
            captured.update(init_result)
        except Exception as error:
            errors.append(str(error))
            if client is not None:
                client.close()
            continue
        finally:
            if client is not None:
                client.close()
        elapsed_ms = (time.perf_counter() - started) * 1000.0
        times.append(elapsed_ms)
        if peak_mb is not None:
            peaks.append(peak_mb)
        codes.append(0)
    row = finalize_timed_row(
        case,
        times,
        peaks,
        codes,
        errors,
        {"initializeRuns": len(times)},
    )
    return row, captured


def build_mcp_specs(
    binary: Path,
    rust_file: str,
) -> list[dict[str, Any]]:
    b = str(binary)
    return [
        {
            "id": "search",
            "cli_mode": f"search -a -F {TOKEN} src/rust src/java (multi-path)",
            "cli_command": [b, "-a", "-F", TOKEN, "src/rust", "src/java"],
            "cli_note": "Fresh CLI process per run; 100-result agent cap.",
            "mcp_tool": "search",
            "mcp_args": {
                "pattern": TOKEN,
                "paths": ["src/rust", "src/java"],
                "fixed_strings": True,
            },
        },
        {
            "id": "search_shape",
            "cli_mode": f"search -a -F --shape {TOKEN} src/rust src/java",
            "cli_command": [b, "-a", "-F", "--shape", TOKEN, "src/rust", "src/java"],
            "cli_note": "Fresh CLI process per run; fresh index.bin present.",
            "mcp_tool": "search",
            "mcp_args": {
                "pattern": TOKEN,
                "paths": ["src/rust", "src/java"],
                "fixed_strings": True,
                "shape": True,
            },
        },
        {
            "id": "map",
            "cli_mode": "map --max-lines 120 --max-per-file 3",
            "cli_command": [b, "map", ".", "--max-lines", "120", "--max-per-file", "3"],
            "cli_note": "Fresh CLI process per run; fresh index.bin present.",
            "mcp_tool": "map",
            "mcp_args": {"path": ".", "max_lines": 120, "max_per_file": 3},
        },
        {
            "id": "sym",
            "cli_mode": "sym Service0 --path .",
            "cli_command": [b, "sym", "Service0", "--path", "."],
            "cli_note": "Exact symbol lookup, full body, fresh index.bin present.",
            "mcp_tool": "sym",
            "mcp_args": {"name": "Service0", "path": "."},
        },
        {
            "id": "impact",
            "cli_mode": "impact --depth 2 handle_request_0 (Rust)",
            "cli_command": [
                b,
                "impact",
                "handle_request_0",
                "--file",
                rust_file,
                "--depth",
                "2",
                ".",
            ],
            "cli_note": "Blast-radius analysis at depth 2 with a fresh index.bin.",
            "mcp_tool": "impact",
            "mcp_args": {
                "symbol": "handle_request_0",
                "file": rust_file,
                "depth": 2,
            },
        },
        {
            "id": "pack",
            "cli_mode": "pack --max-tokens 400",
            "cli_command": [
                b,
                "pack",
                "--query",
                PACK_QUERY,
                "--max-tokens",
                "400",
                ".",
            ],
            "cli_note": f"Context packing query: {PACK_QUERY}",
            "mcp_tool": "pack",
            "mcp_args": {"query": PACK_QUERY, "max_tokens": 400},
        },
        {
            "id": "memory",
            "cli_mode": "memory check <rust file>",
            "cli_command": [b, "memory", "check", rust_file],
            "cli_note": "Scoped memory check for one Rust file.",
            "mcp_tool": "memory",
            "mcp_args": {"action": "check", "paths": [rust_file]},
        },
    ]


def benchmark_mcp_tool(
    binary: Path,
    corpus_root: Path,
    spec: dict[str, Any],
    runs: int,
    timeout: int,
    captured_init: dict[str, Any],
) -> list[dict[str, Any]]:
    rows: list[dict[str, Any]] = []
    tool_id = spec["id"]
    cli_id = f"cli_{tool_id}"
    cli_case = {
        "id": cli_id,
        "tool": "ripseek",
        "mode": spec["cli_mode"],
        "command": spec["cli_command"],
        "commandLabel": " ".join(str(part) for part in spec["cli_command"]),
        "family": f"mcp_{tool_id}",
        "baseline": True,
        "note": spec.get("cli_note"),
    }
    rows.append(
        benchmark_feature_case(
            cli_case,
            corpus_root,
            runs,
            timeout,
            warmups=1,
            extract=output_bytes_extra,
        )
    )

    first_case = {
        "id": f"mcp_{tool_id}_first",
        "tool": "mcp",
        "mode": f"{tool_id} first call (fresh server, spawn+init+call)",
        "commandLabel": (
            f"serve --mcp --root . -> initialize -> tools/call {spec['mcp_tool']}"
        ),
        "family": f"mcp_{tool_id}",
        "baseline": False,
        "compareTo": cli_id,
        "note": "Fresh server per run; end-to-end includes spawn, initialize, and the first call.",
    }
    # Discarded fresh-server warmup.
    try:
        warm_result = run_mcp_fresh_tool(
            binary, corpus_root, timeout, spec["mcp_tool"], spec["mcp_args"]
        )
        captured_init.update(warm_result.get("init_result") or {})
    except Exception as error:
        rows.append(failed_row(first_case, str(error)))
    else:
        first_times: list[float] = []
        call_times: list[float] = []
        first_peaks: list[float] = []
        first_codes: list[int] = []
        first_errors: list[str] = []
        last_text: str | None = None
        for _ in range(runs):
            try:
                outcome = run_mcp_fresh_tool(
                    binary,
                    corpus_root,
                    timeout,
                    spec["mcp_tool"],
                    spec["mcp_args"],
                )
            except Exception as error:
                first_errors.append(str(error))
                continue
            captured_init.update(outcome.get("init_result") or {})
            first_times.append(outcome["e2e_ms"])
            call_times.append(outcome["call_ms"])
            if outcome.get("peak_mb") is not None:
                first_peaks.append(outcome["peak_mb"])
            first_codes.append(0)
            last_text = outcome.get("text", "")
        call_median = (
            round(statistics.median(call_times), 2) if call_times else None
        )
        extra: dict[str, Any] = {
            "firstCallOnlyMs": call_median,
            "e2eIncludesSpawnInit": True,
            "note": (
                "Fresh server per run; end-to-end includes spawn + initialize + "
                f"first call. Call-only median: {call_median} ms."
            ),
        }
        if last_text is not None:
            extra["outputBytes"] = len(last_text.encode("utf-8"))
        rows.append(
            finalize_timed_row(
                first_case,
                first_times,
                first_peaks,
                first_codes,
                first_errors,
                extra,
            )
        )

    warm_case = {
        "id": f"mcp_{tool_id}_warm",
        "tool": "mcp",
        "mode": f"{tool_id} warm call (repeated, initialized server)",
        "commandLabel": (
            f"initialized serve --mcp --root . -> repeated tools/call {spec['mcp_tool']}"
        ),
        "family": f"mcp_{tool_id}",
        "baseline": False,
        "compareTo": cli_id,
        "note": "One initialized server; one warmup call discarded; repeated tools/call latency excludes spawn/initialize.",
    }
    client: McpClient | None = None
    try:
        client, init_result = start_mcp_server(binary, corpus_root, timeout)
        captured_init.update(init_result)
        # Discard one call to warm the index/AST caches.
        client.call_tool(spec["mcp_tool"], spec["mcp_args"])
        warm_times: list[float] = []
        warm_peaks: list[float] = []
        warm_codes: list[int] = []
        warm_errors: list[str] = []
        last_text = ""
        for _ in range(runs):
            call_ms, text = client.call_tool(spec["mcp_tool"], spec["mcp_args"])
            warm_times.append(call_ms)
            warm_codes.append(0)
            last_text = text
        peak_mb = client.peak_memory_mb()
        if peak_mb is not None:
            warm_peaks.append(peak_mb)
        extra = {
            "callOnly": True,
            "outputBytes": len(last_text.encode("utf-8")),
        }
        rows.append(
            finalize_timed_row(
                warm_case,
                warm_times,
                warm_peaks,
                warm_codes,
                warm_errors,
                extra,
            )
        )
    except Exception as error:
        rows.append(failed_row(warm_case, str(error)))
    finally:
        if client is not None:
            client.close()
    return rows


def benchmark_mcp_read(
    binary: Path,
    corpus_root: Path,
    targets: Sequence[str],
    runs: int,
    timeout: int,
    captured_init: dict[str, Any],
) -> list[dict[str, Any]]:
    rows: list[dict[str, Any]] = []
    cli_session = "bench-mcp-cli"
    mcp_session = "bench-mcp"
    cli_session_path = read_session_path(corpus_root, cli_session)
    mcp_session_path = read_session_path(corpus_root, mcp_session)
    cli_command = [str(binary), "read", "--session", cli_session, *targets]

    cli_fresh_case = {
        "id": "cli_read",
        "tool": "ripseek",
        "mode": f"read --session <{len(targets)} targets> (fresh, full content)",
        "command": cli_command,
        "commandLabel": "read --session bench-mcp-cli <targets>",
        "family": "mcp_read",
        "baseline": True,
        "note": "Fresh CLI process and freshly reset session; full content.",
    }
    rows.append(
        benchmark_feature_case(
            cli_fresh_case,
            corpus_root,
            runs,
            timeout,
            warmups=1,
            prepare=lambda: remove_file(cli_session_path),
            extract=lambda result: {
                **output_bytes_extra(result),
                "returnedUnchangedStub": "unchanged @" in result.stdout_text,
            },
        )
    )

    cli_stub_case = {
        "id": "cli_read_unchanged",
        "tool": "ripseek",
        "mode": f"read --session <{len(targets)} targets> (unchanged @hash stub, fresh CLI)",
        "command": cli_command,
        "commandLabel": "read --session bench-mcp-cli <targets> (second read)",
        "family": "mcp_read_stub",
        "baseline": True,
        "note": "Fresh CLI process; same session now returns unchanged @<hash> stubs.",
    }

    # Seed the CLI session so fresh CLI invocations time the unchanged stub.
    remove_file(cli_session_path)
    seed = run_capture_once(cli_command, corpus_root, timeout)
    if not seed.ok or seed.code != 0 or not cli_session_path.exists():
        seed_error = (
            capture_failure_message(seed, 0)
            if (not seed.ok or seed.code != 0)
            else "CLI read session file was not created"
        )
        rows.append(failed_row(cli_stub_case, seed_error))
    else:
        rows.append(
            benchmark_feature_case(
                cli_stub_case,
                corpus_root,
                runs,
                timeout,
                warmups=1,
                extract=lambda result: {
                    **output_bytes_extra(result),
                    "returnedUnchangedStub": "unchanged @" in result.stdout_text,
                },
            )
        )

    mcp_args = {"targets": list(targets), "session": mcp_session}
    first_case = {
        "id": "mcp_read_first",
        "tool": "mcp",
        "mode": "read --session first call (fresh server, spawn+init+call)",
        "commandLabel": (
            "serve --mcp --root . -> initialize -> tools/call read --session"
        ),
        "family": "mcp_read",
        "baseline": False,
        "compareTo": "cli_read",
        "note": "Fresh server and freshly reset session; returns full content.",
    }
    try:
        remove_file(mcp_session_path)
        warm_result = run_mcp_fresh_tool(
            binary, corpus_root, timeout, "read", mcp_args
        )
        if "unchanged @" in warm_result.get("text", ""):
            raise McpError("first MCP read unexpectedly returned an unchanged stub")
        captured_init.update(warm_result.get("init_result") or {})
    except Exception as error:
        rows.append(failed_row(first_case, str(error)))
    else:
        first_times: list[float] = []
        call_times: list[float] = []
        first_peaks: list[float] = []
        first_codes: list[int] = []
        first_errors: list[str] = []
        last_text: str | None = None
        for _ in range(runs):
            remove_file(mcp_session_path)
            try:
                outcome = run_mcp_fresh_tool(
                    binary, corpus_root, timeout, "read", mcp_args
                )
            except Exception as error:
                first_errors.append(str(error))
                continue
            text = outcome.get("text", "")
            if "unchanged @" in text:
                first_errors.append(
                    "first MCP read unexpectedly returned an unchanged stub"
                )
                continue
            captured_init.update(outcome.get("init_result") or {})
            first_times.append(outcome["e2e_ms"])
            call_times.append(outcome["call_ms"])
            if outcome.get("peak_mb") is not None:
                first_peaks.append(outcome["peak_mb"])
            first_codes.append(0)
            last_text = text
        call_median = (
            round(statistics.median(call_times), 2) if call_times else None
        )
        extra: dict[str, Any] = {
            "firstCallOnlyMs": call_median,
            "e2eIncludesSpawnInit": True,
            "returnedUnchangedStub": False,
            "note": (
                "Fresh server and reset session; end-to-end includes spawn + "
                f"initialize + first call. Call-only median: {call_median} ms."
            ),
        }
        if last_text is not None:
            extra["outputBytes"] = len(last_text.encode("utf-8"))
        rows.append(
            finalize_timed_row(
                first_case,
                first_times,
                first_peaks,
                first_codes,
                first_errors,
                extra,
            )
        )

    warm_case = {
        "id": "mcp_read_warm",
        "tool": "mcp",
        "mode": "read --session warm call (initialized server, unchanged @hash stub)",
        "commandLabel": (
            "initialized serve --mcp --root . -> repeated tools/call read --session"
        ),
        "family": "mcp_read_stub",
        "baseline": False,
        "compareTo": "cli_read_unchanged",
        "note": (
            "Warm MCP read returns the unchanged @<hash> stub, not full content; "
            "compare with the CLI unchanged-stub row."
        ),
    }
    client: McpClient | None = None
    try:
        remove_file(mcp_session_path)
        client, init_result = start_mcp_server(binary, corpus_root, timeout)
        captured_init.update(init_result)
        _, first_text = client.call_tool("read", mcp_args)
        if "unchanged @" in first_text:
            raise McpError("first MCP read unexpectedly returned an unchanged stub")
        _, warmup_text = client.call_tool("read", mcp_args)
        if "unchanged @" not in warmup_text:
            raise McpError("second MCP read did not return an unchanged @<hash> stub")
        warm_times: list[float] = []
        warm_peaks: list[float] = []
        warm_codes: list[int] = []
        warm_errors: list[str] = []
        last_stub = warmup_text
        for _ in range(runs):
            call_ms, text = client.call_tool("read", mcp_args)
            if "unchanged @" not in text:
                warm_errors.append(
                    "warm MCP read did not return an unchanged @<hash> stub"
                )
                continue
            warm_times.append(call_ms)
            warm_codes.append(0)
            last_stub = text
        peak_mb = client.peak_memory_mb()
        if peak_mb is not None:
            warm_peaks.append(peak_mb)
        hashes = list(
            dict.fromkeys(re.findall(r"unchanged @([0-9a-fA-F]+)", last_stub))
        )
        stub_bytes = len(last_stub.encode("utf-8"))
        extra = {
            "callOnly": True,
            "returnsUnchangedStub": True,
            "outputBytes": stub_bytes,
            "stubBytes": stub_bytes,
            "stubHashes": hashes,
        }
        rows.append(
            finalize_timed_row(
                warm_case,
                warm_times,
                warm_peaks,
                warm_codes,
                warm_errors,
                extra,
            )
        )
    except Exception as error:
        rows.append(failed_row(warm_case, str(error)))
    finally:
        if client is not None:
            client.close()

    # Remove the CLI baseline row if seeding failed and it was appended twice.
    filtered: list[dict[str, Any]] = []
    seen_ids: set[str] = set()
    for row in rows:
        if row["id"] in seen_ids:
            continue
        seen_ids.add(row["id"])
        filtered.append(row)
    return filtered


def benchmark_mcp_suite(
    binary: Path,
    corpus_root: Path,
    rust_file: str,
    delta_targets: Sequence[str],
    runs: int,
    startup_runs: int,
    timeout: int,
) -> tuple[list[dict[str, Any]], dict[str, Any]]:
    captured_init: dict[str, Any] = {}
    initialize_row, init_capture = benchmark_mcp_initialize(
        binary, corpus_root, startup_runs, timeout
    )
    captured_init.update(init_capture)
    rows: list[dict[str, Any]] = [initialize_row]
    cli_equivalents: dict[str, str] = {
        "initialize": "serve --mcp --root . + JSON-RPC initialize"
    }
    specs = build_mcp_specs(binary, rust_file)
    for spec in specs:
        cli_equivalents[spec["id"]] = " ".join(
            str(part) for part in spec["cli_command"]
        )
        rows.extend(
            benchmark_mcp_tool(
                binary,
                corpus_root,
                spec,
                runs,
                timeout,
                captured_init,
            )
        )
    rows.extend(
        benchmark_mcp_read(
            binary,
            corpus_root,
            delta_targets,
            runs,
            timeout,
            captured_init,
        )
    )
    server_info = captured_init.get("serverInfo")
    summary = {
        "protocolVersion": MCP_PROTOCOL_VERSION,
        "serverInfo": server_info if isinstance(server_info, dict) else None,
        "transport": "newline-delimited JSON-RPC over stdio",
        "initializeRuns": startup_runs,
        "firstCallMode": (
            "fresh server per run; medianMs is end-to-end spawn + initialize + "
            "tools/call + shutdown; firstCallOnlyMs is call-only"
        ),
        "warmCallMode": (
            "one initialized server; one warmup call discarded; medianMs is "
            "tools/call latency only"
        ),
        "readNote": (
            "Warm MCP read calls return the unchanged @<hash> stub; compare "
            "mcp_read_warm with cli_read_unchanged."
        ),
        "cliEquivalents": cli_equivalents,
    }
    return rows, summary
