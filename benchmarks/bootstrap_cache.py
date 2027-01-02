#!/usr/bin/env python3
"""Compare the same self-hosted compiler with and without its project cache."""
import argparse
import hashlib
import json
from pathlib import Path
import tempfile

import bench


def rebuild(root, cached):
    project = root / "tools"
    env = {"PATH": "/nonexistent", "TMPDIR": str(root)}
    if cached:
        env["XENO_CACHE_DIR"] = str(root / "cache")
    bench.run([bench.XENO, "bootstrap", "-o", project], env=env)
    entry = project / "src/main.xeno"
    source = entry.read_bytes()
    product = root / "xeno"
    timings = {}
    hashes = {}
    for stage in ("cold", "unchanged", "edit", "restore"):
        if stage == "edit":
            entry.write_bytes(source + b"\n// rebuild after edit\n")
        if stage == "restore":
            entry.write_bytes(source)
        product.unlink(missing_ok=True)
        cmd = [bench.XENO, "build", project, "--locked", "--offline", "-o", product]
        elapsed, _, report = bench.run(cmd, env=env)
        if (b"cached " in report) != (cached and stage in ("unchanged", "restore")):
            raise RuntimeError(f"unexpected cache status for {stage}: {report!r}")
        timings[stage] = elapsed
        hashes[stage] = hashlib.sha256(product.read_bytes()).hexdigest()
        _, output, _ = bench.run([product, "run", "examples/offline", "--locked"], env=env)
        if output != b"42\n":
            raise RuntimeError(f"incorrect compiler output: {output!r}")
    if not hashes["cold"] == hashes["unchanged"] == hashes["restore"]:
        raise RuntimeError("restored compiler differs from the original")
    return timings, hashes


def compare(opts, size):
    rows = {"off": {}, "on": {}}
    expected = None
    for timed, names in bench.orders(opts, list(rows)):
        for mode in names:
            with tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                if size is None:
                    times, result = rebuild(root, mode == "on")
                else:
                    times = bench.project_trial(root, "xeno", size, use_cache=mode == "on")
                    result = hashlib.sha256((root / "app/.xeno/app").read_bytes()).hexdigest()
                if expected is not None and result != expected:
                    raise RuntimeError(f"outputs differ for {size}, {mode}")
                expected = result
                for stage, elapsed in times.items():
                    bench.record(rows[mode], stage, elapsed, timed)
    return {"sha256": expected, **bench.finish(rows)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("compiler", type=Path)
    parser.add_argument("--samples", type=int, default=8)
    parser.add_argument("--warmups", type=int, default=2)
    parser.add_argument("--sizes", type=int, nargs="+", default=[4, 256, 2048])
    args = parser.parse_args()
    if args.samples < 1 or args.warmups < 0 or min(args.sizes) < 1:
        parser.error("expected positive sample counts and sizes, and nonnegative warmups")
    bench.XENO = args.compiler.resolve(strict=True)
    if b"xeno bootstrap " not in bench.run([bench.XENO, "--help"])[1]:
        parser.error("expected a self-hosted toolchain with bootstrap support")
    results = {str(n): compare(args, n) for n in args.sizes}
    results["compiler"] = compare(args, None)
    print(json.dumps({"compiler_sha256": hashlib.sha256(bench.XENO.read_bytes()).hexdigest(),
                      "samples": args.samples, "warmups": args.warmups, "results": results},
                     indent=2))


if __name__ == "__main__":
    main()
