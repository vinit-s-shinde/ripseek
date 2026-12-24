import concurrent.futures, json, subprocess, urllib.request, tarfile, io, re, sys, hashlib
from pathlib import Path

def build(entry):
    name = entry["id"]
    dest = root / entry["revision"]
    url = f"https://codeload.github.com/{entry['repo']}/tar.gz/{entry['revision']}"
    if not dest.exists():
        with urllib.request.urlopen(url, timeout=120) as response:
            with tarfile.open(fileobj=io.BytesIO(response.read())) as archive:
                archive.extractall(dest, filter="data")
    src = next(dest.iterdir()) / entry["directory"] / "src"
    parser = src / "parser.c"
    abi = int(re.search(rb"#define LANGUAGE_VERSION\s+(\d+)", parser.read_bytes())[1])
    files = [parser, *src.glob("scanner.c")]
    filename = f"{name}-{target}.{suffix}"
    output = out / filename
    symbol = entry["symbol"]
    flags = ["-shared", "-fPIC"]
    if sys.platform == "win32":
        compiler = subprocess.check_output(["clang", "-dumpmachine"], text=True)
        flags = ["-shared", f"-Wl,/EXPORT:{symbol}" if "msvc" in compiler else "-Wl,--export-all-symbols"]
    subprocess.run(["clang", "-Os", *flags, "-I", src, *files, "-o", output], check=True)
    data = output.read_bytes()
    print(name, abi, len(data), flush=True)
    return dict(id=name, target=target, asset=filename, abi=abi, size=len(data), sha256=hashlib.sha256(data).hexdigest(), version=entry["revision"], minimum="1.3.0")

if __name__ == "__main__":
    root = Path(sys.argv[1]).resolve()
    out = root / "assets"
    out.mkdir(parents=True, exist_ok=True)
    target = sys.argv[2]
    suffix = {"win32":"dll", "darwin":"dylib", "linux":"so"}[sys.platform]
    entries = json.loads(Path("src/grammars.json").read_text())
    with concurrent.futures.ThreadPoolExecutor(3) as pool:
        jobs = [pool.submit(build, entry) for entry in entries]
        concurrent.futures.wait(jobs)
        for job, entry in zip(jobs, entries):
            if job.exception():
                print(entry["id"], job.exception())
        results = [job.result() for job in jobs]
    (out / f"{target}.json").write_text(json.dumps(results, indent=2))
