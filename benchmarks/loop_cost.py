#!/usr/bin/env python3
"""Recheck direct ELF loop changes against the old seed and checked rustc builds."""

import argparse
import hashlib
from itertools import permutations
import json
import os
from pathlib import Path
import platform

import bench
import direct_vectors
import fast_integers


def cases():
    for name, sources, answers in direct_vectors.workloads(1000, 4000):
        yield name, 4_000_000, sources, answers
    yield from bench.workloads(100)

    # Include a descending induction variable and a negative accumulator.
    n = 4_000_000
    sources = bench.programs("", f"""    let mut s=0;
    let mut j={n};
    while j>0 {{
        s=s-(j*3+x);
        j=j-1;
    }}
    x=s;
""")
    yield "descending", n, sources, [-n * x - 3 * n * (n + 1) // 2 for x in bench.SEEDS]

    batch, rounds = 511, 8192
    n = batch * rounds
    sources = direct_vectors.programs(
        "    let mut v=vec::new(); x=cycle(&mut v,x);\n",
        f"""fn cycle(v:&mut Vec<i64>,x:i64)->i64 {{
    let mut s=0; let mut j=0;
    while j<{rounds} {{
        let mut i=1;
        while i<{batch*3} {{
            vec::push(v, i*11-x);
            i=i+3;
        }}
        while vec::len(v)>0 {{s=s+vec::pop(v);}}
        j=j+1;
    }}
    return s;
}}""")
    total = 11 * n * (2 + (batch - 1) * 3) // 2
    yield "borrow_reuse", n, sources, [total - n * x for x in bench.SEEDS]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    options = parser.parse_args()
    tools = {"before": options.before.resolve(), "current": bench.VELA}
    hashes = {k: hashlib.sha256(path.read_bytes()).hexdigest() for k, path in tools.items()}
    if len(set(hashes.values())) != 2:
        parser.error("supply distinct release builds of the Vela seed")
    cold = list(permutations([*tools, "rust_dev"]))
    runtime = list(permutations([*tools, "rust_opt"]))
    data = {
        "commit": bench.version("git", "rev-parse", "HEAD"),
        "sha256": hashes,
        "system": platform.platform(),
        "cpu": next(line.split(":", 1)[1].strip() for line in Path("/proc/cpuinfo").read_text()
                    .splitlines() if line.startswith("model name")),
        "affinity": sorted(os.sched_getaffinity(0)),
        "rustc": bench.version(bench.RUSTC, "--version"),
        "seeds": bench.SEEDS,
        "cold_orders": cold * 2,
        "orders_per_pair_of_seeds": runtime * 4,
        "cold": {str(size): fast_integers.cold(size, tools, cold) for size in (64, 512, 2048)},
        "run": {name: fast_integers.execute(n, sources, answers, tools, runtime * 4)
                for name, n, sources, answers in cases()},
    }
    data["cold"]["vector"] = direct_vectors.cold(tools, cold, 256)
    for group, key, count in [("cold", "build_ms", 12), ("run", "execute_ms", 48)]:
        for case in data[group].values():
            for row in case["results"].values():
                assert len(row[key]) == count and min(row[key]) > 0 and row["bytes"] > 0
    print(json.dumps(data, separators=(",", ":")))


if __name__ == "__main__":
    main()
