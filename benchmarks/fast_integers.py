#!/usr/bin/env python3
"""Compare direct ELF builds and runs, keeping compile and execution samples separate."""
import argparse
import hashlib
from itertools import permutations
import json
import os
from pathlib import Path
import platform
import tempfile

import bench


def build(tool, compilers, root, sources, expected):
    lang = "vela" if tool in compilers else "rust"
    src = root / ("main.vela" if lang == "vela" else "main.rs")
    src.write_text(sources[lang])
    exe = root / tool
    stage = "release" if tool == "rust_opt" else "build"
    command = bench.build_cmd(lang, src, exe, stage)
    if lang == "vela":
        command[0] = compilers[tool]
    elapsed, _, _ = bench.run(command)
    for seed, answer in zip(bench.SEEDS, expected):
        bench.execute(exe, seed, answer)
    return elapsed, exe.stat().st_size


def cold(size, compilers, orders):
    sources, expected = bench.functions(size)
    rows = {name: {} for name in orders[0]}
    for index in range(-2, 12):
        for name in orders[index % len(orders)]:
            with tempfile.TemporaryDirectory() as folder:
                elapsed, length = build(name, compilers, Path(folder), sources, expected)
                bench.record(rows[name], "build", elapsed, index >= 0)
                rows[name]["bytes"] = length
    return {"outputs": expected, "results": bench.finish(rows)}


def execute(n, sources, expected, compilers, orders):
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        rows = {}
        for name in orders[0]:
            _, length = build(name, compilers, root, sources, expected)
            rows[name] = {"bytes": length}
        # One warmup per seed was performed during each build.
        for order in orders:
            for seed, answer in zip(bench.SEEDS, expected):
                for name in order:
                    elapsed = bench.execute(root / name, seed, answer)
                    bench.record(rows[name], "execute", elapsed, True)
    return {"iterations": n, "outputs": expected, "results": bench.finish(rows)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path, help="previous release build of the seed")
    options = parser.parse_args()
    compilers = {"before": options.before.resolve(), "current": bench.VELA}
    digests = {name: hashlib.sha256(path.read_bytes()).hexdigest()
               for name, path in compilers.items()}
    if len(set(digests.values())) != 2:
        parser.error("supply two distinct Vela builds")
    cold_orders = list(permutations([*compilers, "rust_dev"]))
    run_orders = list(permutations([*compilers, "rust_dev", "rust_opt"]))
    data = {
        "commit": bench.version("git", "rev-parse", "HEAD"),
        "sha256": digests,
        "system": platform.platform(),
        "cpu": next(line.split(":", 1)[1].strip() for line in Path("/proc/cpuinfo").read_text()
                    .splitlines() if line.startswith("model name")),
        "affinity": sorted(os.sched_getaffinity(0)),
        "rustc": bench.version(bench.RUSTC, "--version"),
        "seeds": bench.SEEDS,
        "cold_orders": cold_orders * 2,
        "cold": {size: cold(size, compilers, cold_orders) for size in [64, 512, 2048]},
        "orders_per_pair_of_seeds": run_orders,
        "run": {name: execute(n, programs, expected, compilers, run_orders)
                for name, n, programs, expected in bench.workloads(100)},
    }
    print(json.dumps(data, indent=2))


if __name__ == "__main__":
    main()
