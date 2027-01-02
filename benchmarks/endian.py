#!/usr/bin/env python3
"""Compare checked, overlapping big-endian reads and little-endian writes."""
import hashlib
from itertools import permutations
import json
import os
from pathlib import Path
import platform
import tempfile

import bench

SAMPLES = 48
WARMUPS = 4
ITERATIONS = 2_000_000


def oracle(seed):
    data = bytearray((i ^ seed) & 255 for i in range(1032))
    x = seed
    for i in range(ITERATIONS):
        pos = (i * 17) & 1023
        x ^= int.from_bytes(data[pos:pos + 8], "big") ^ i
        data[pos:pos + 8] = x.to_bytes(8, "little")
    return x >> 1


def measure():
    expected = [oracle(seed) for seed in bench.SEEDS]
    rows = {name: {"outputs": expected} for name in ("gcc", "clang", "rust", "rust_matched")}
    orders = list(permutations(rows))
    # Run both inputs in each order before changing the compiler order.
    inputs = len(bench.SEEDS)
    rounds = [(i >= 0, orders[(i // inputs) % len(orders)], i % inputs)
              for i in range(-WARMUPS, SAMPLES)]
    with tempfile.TemporaryDirectory() as folder:
        for i, (timed, order, _) in enumerate(rounds):
            for name in order:
                root = Path(folder) / str(i) / name
                root.mkdir(parents=True)
                lang = "rust" if name.startswith("rust") else "xeno"
                src = Path(__file__).with_suffix(".rs" if lang == "rust" else ".xeno")
                exe = root / "app"
                env = dict(os.environ, XENO_CACHE_DIR=str(root / "cache"))
                if lang == "xeno":
                    env["CC"] = name
                command = bench.build_cmd(lang, src, exe, "release")
                if name == "rust_matched":
                    command.extend(["--cfg", "matched"])
                elapsed, _, _ = bench.run(command, env=env)
                bench.record(rows[name], "release", elapsed, timed)
                for seed, value in zip(bench.SEEDS, expected):
                    bench.execute(exe, seed, value)
                exe.replace(Path(folder) / name)
        for timed, order, slot in rounds:
            for name in order:
                elapsed = bench.execute(Path(folder) / name, bench.SEEDS[slot], expected[slot])
                bench.record(rows[name], "execute", elapsed, timed)
    bench.finish(rows)
    rust = rows["rust"]["median_ms"]["execute"]
    matched = rows["rust_matched"]["median_ms"]["execute"]
    for row in rows.values():
        row["relative_to_rust"] = row["median_ms"]["execute"] / rust
        row["relative_to_matched"] = row["median_ms"]["execute"] / matched
    return {
        "commit": bench.version("git", "rev-parse", "HEAD"),
        "xeno_sha256": hashlib.sha256(bench.XENO.read_bytes()).hexdigest(),
        "system": platform.platform(),
        "cpu": next(line.split(":", 1)[1].strip() for line in Path("/proc/cpuinfo").read_text()
                    .splitlines() if line.startswith("model name")),
        "affinity": sorted(os.sched_getaffinity(0)),
        "rustc": bench.version(bench.RUSTC, "--version"),
        "gcc": bench.version("gcc", "--version"),
        "clang": bench.version("clang", "--version"),
        "samples": SAMPLES,
        "warmups": WARMUPS,
        "iterations": ITERATIONS,
        "seeds": bench.SEEDS,
        "order": [" ".join(order) for timed, order, _ in rounds if timed],
        "results": rows,
    }


if __name__ == "__main__":
    print(json.dumps(measure(), indent=2))
