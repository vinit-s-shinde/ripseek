"""Exercise the actual CLI and warm MCP server with native release artifacts."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def run(*args, failure=False):
    result = subprocess.run([exe, *args], text=True, capture_output=True, cwd=workspace)
    if result.returncode != (2 if failure else 0):
        raise RuntimeError((args, result.stdout, result.stderr))
    return result.stdout + result.stderr


def rpc(method, params):
    message = dict(jsonrpc="2.0", method=method, params=params)
    if method != "notifications/initialized":
        message["id"] = next(ids)
    server.stdin.write(json.dumps(message) + "\n")
    server.stdin.flush()
    if "id" in message:
        while True:
            reply = json.loads(server.stdout.readline())
            if reply.get("id") == message["id"]:
                return reply["result"]


def outline(path):
    return rpc("tools/call", {"name": "map", "arguments": {"path": path}})


def check(entry):
    name = entry["id"]
    spec = specs[name]
    filename = "sample." + spec["extensions"][0]
    source = workspace / filename
    source.write_text(spec["sample"], encoding="utf8")
    pack = catalog.parent / entry["asset"]
    assert hashlib.sha256(pack.read_bytes()).hexdigest() == entry["sha256"]
    missing = outline(filename)
    assert missing.get("isError") and f"lang install {name}" in str(missing), missing
    assert "example" in run("example", filename)
    assert "lang install" in run("map", filename, failure=True)
    assert f"lang install {name}" in run("--shape", "example", filename, failure=True)
    run("lang", "add", pack, "--catalog", catalog)
    assert name in run("lang", "list", "--installed")
    assert "example" in run("--shape", "example", filename)
    result = outline(filename)
    assert not result.get("isError") and "example" in str(result), result
    assert entry["sha256"] in run("lang", "info", name)
    assert "example" in run("sym", "example", "--path", filename)
    assert "example" in run("map", filename, "--json")
    run("index", ".")
    assert "example" in run("sym", "example", "--path", filename)
    assert "example" in run("pack", "--query", "example")
    assert "example" in run("impact", "example")
    bad = workspace / "bad.json"
    for key, value in [("sha256", "0"*64), ("abi", 999), ("size", 0),
                       ("target", "wrong"), ("asset", "../" + pack.name), ("minimum", "999.0.0")]:
        bad.write_text(json.dumps([{**entry, key: value}]))
        run("lang", "add", pack, "--catalog", bad, failure=True)
    bad.unlink()
    assert "example" in run("map", filename)
    run("lang", "remove", name)
    assert outline(filename).get("isError")
    source.unlink()
    print("Verified", name, flush=True)


if __name__ == "__main__":
    exe = Path(sys.argv[1]).resolve()
    catalog = Path(sys.argv[2]).resolve()
    specs = {s["id"]: s for s in json.loads(Path("src/grammars.json").read_text())}
    entries = json.loads(catalog.read_text())
    assert {entry["id"] for entry in entries} == set(specs)
    ids = iter(range(1, 10000))
    with tempfile.TemporaryDirectory() as temp:
        workspace = Path(temp).resolve() / "workspace"
        workspace.mkdir()
        os.environ["RIPSEEK_GRAMMAR_DIR"] = str(workspace.parent / "cache")
        with subprocess.Popen([exe, "serve", "--mcp", "--root", "."], cwd=workspace,
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as server:
            rpc("initialize", dict(protocolVersion="2025-11-25", capabilities={},
                                   clientInfo=dict(name="grammar-ci", version="1")))
            rpc("notifications/initialized", {})
            for entry in entries:
                check(entry)
            server.stdin.close()
            server.wait(timeout=20)
