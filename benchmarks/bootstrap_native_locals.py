#!/usr/bin/env python3
"""Compare checked native programs across the original, eager and loop-only register policies."""

import json
import os
from pathlib import Path
import platform
import sys
import tempfile

import bench
import endian
from bootstrap_division import cpu_ms
from selfhost_bench import compile_once, digest, order

SAMPLES = 12
WARMUPS = 2


def workloads():
    n = 10_000_000
    init = "let mut a=x; let mut b=x+1; let mut c=x+2;"
    cases = [
        ("unused", "let mut a=x+0; let mut b=x+1; let mut c=x+2; return a+1;", 1),
        ("read", init + " return a-b+c;", 1),
        ("update", init + " a=a+1; b=b+1; c=c+1; return a-b+c;", 2),
        ("branch", init + " if x<0 {return b;} return a-b+c;", 1),
        ("zero_iterations", init + " while a<0 {a=a+1;} return a-b+c;", 1),
        ("one_iteration", init + " while a<b {a=a+1;} return a-b+c;", 2),
    ]
    for name, body, increment in cases:
        sources = bench.programs("fn step(x:i64)->i64 {" + body + "}",
                                 f"let mut k=0; while k<{n} {{x=step(x); k=k+1;}}")
        yield name, n, sources, [seed + n * increment for seed in bench.SEEDS]
    source = Path(endian.__file__).with_suffix(".xeno").read_text()
    yield "endian", endian.ITERATIONS, {"xeno": source}, [endian.oracle(s) for s in bench.SEEDS]


def measure(tools, sources, expected):
    rows = {key: {} for key in tools}
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        for name, compiler in tools.items():
            _, exe = compile_once(root, sources, expected, compiler, "build", None)
            rows[name].update(sha256=digest(exe), bytes=exe.stat().st_size)
            exe.replace(root / name)
        for i in range(-WARMUPS, SAMPLES):
            for seed, answer in zip(bench.SEEDS, expected, strict=True):
                for name in order(list(rows), i):
                    start = cpu_ms()
                    elapsed = bench.execute(root / name, seed, answer)
                    bench.record(rows[name], "cpu", cpu_ms() - start, i >= 0)
                    bench.record(rows[name], "execute", elapsed, i >= 0)
    return bench.finish(rows)


if __name__ == "__main__":
    if len(sys.argv) != 4:
        raise SystemExit("usage: bootstrap_native_locals.py BEFORE_COMPILER EAGER_COMPILER AFTER_COMPILER")
    tools = dict(zip(("before", "eager", "after"),
                     (Path(arg).resolve(strict=True) for arg in sys.argv[1:]), strict=True))
    hashes = {name: digest(path) for name, path in tools.items()}
    if len(set(hashes.values())) != len(tools):
        raise SystemExit("supply three distinct self-hosted compilers")
    data = {
        "commit": bench.version("git", "rev-parse", "HEAD"),
        "bootstrap_tree": bench.version("git", "rev-parse", "HEAD:bootstrap"),
        "hosts": hashes, "system": platform.platform(),
        "cpu": next(line.split(":", 1)[1].strip() for line in Path("/proc/cpuinfo").read_text().splitlines()
                    if line.startswith("model name")),
        "affinity": sorted(os.sched_getaffinity(0)),
        "seeds": bench.SEEDS, "samples": SAMPLES, "warmups": WARMUPS,
        "load_start": os.getloadavg(), "results": {},
    }
    for name, count, sources, answers in workloads():
        data["results"][name] = {"iterations": count, "outputs": answers,
                                 "results": measure(tools, sources, answers)}
    data["load_end"] = os.getloadavg()
    print(json.dumps(data, separators=(",", ":")))
