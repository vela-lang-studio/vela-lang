#!/usr/bin/env python3
"""Move one frequently called declaration without changing the calls or arithmetic."""
import argparse
import json
import os
from pathlib import Path
import tempfile

import bench
from selfhost_bench import compile_once, digest


def position(compiler, n):
    functions = [f"fn f{i:04}(x: i64) -> i64 {{ return x + 1; }}" for i in range(n)]
    calls = "".join(f"    x = f{i:04}(x);\n" for i in range(n)) + "    x = f0000(x);\n" * n
    first = bench.programs("\n".join(functions), calls)
    last = bench.programs("\n".join(functions[1:] + functions[:1]), calls)
    assert len(first["xeno"]) == len(last["xeno"]) and first["xeno"] != last["xeno"]
    sources = {"first": first, "last": last}
    answers = [x + 2 * n for x in bench.SEEDS]
    rows = {key: {} for key in sources}
    for index in range(-2, 8):
        for key in ("first", "last") if index % 2 == 0 else ("last", "first"):
            with tempfile.TemporaryDirectory() as folder:
                if index == -2:
                    compile_once(Path(folder), sources[key], answers, compiler, "build", None)
                elapsed, _ = compile_once(Path(folder), sources[key], answers, compiler, "check", None)
                bench.record(rows[key], "check", elapsed, index >= 0)
    # A forward scan would inspect n-1 more entries per extra call to f0000.
    return {"outputs": answers, "source_bytes": len(first["xeno"].encode()),
            "extra_linear_probes": n * (n - 1), "results": bench.finish(rows)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("compiler", type=Path)
    parser.add_argument("--sizes", type=int, nargs="+", default=[256, 512, 1024, 2048])
    args = parser.parse_args()
    if min(args.sizes) < 2 or len(args.sizes) != len(set(args.sizes)):
        parser.error("use distinct sizes of at least two declarations")
    compiler = args.compiler.resolve()
    data = {
        "compiler_sha256": digest(compiler),
        "commit": bench.version("git", "rev-parse", "HEAD"),
        "affinity": sorted(os.sched_getaffinity(0)),
        "seeds": bench.SEEDS,
        "samples": 8, "warmups": 2,
        "results": {n: position(compiler, n) for n in args.sizes},
    }
    print(json.dumps(data, indent=2))


if __name__ == "__main__":
    main()
