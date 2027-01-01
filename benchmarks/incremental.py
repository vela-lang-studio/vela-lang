#!/usr/bin/env python3
"""Time the same four-package edit with two Vela builds and Cargo."""
import argparse
import hashlib
import itertools
import json
import os
from pathlib import Path
import platform
import tempfile

import bench


def check_relocation(root, size):
    # Remove the private function so all the callers have new addresses.
    leaf = root / "shared/src/lib.vela"
    leaf.write_text("pub fn base(x:i64)->i64 { return x + 2; }\n")
    app = root / "app"
    exe = app / ".vela/app"
    images = []
    for cache, expected in [
        ("cache", "compiled=1 reused=3 checked_functions=1"),
        ("clean", f"compiled=4 reused=0 checked_functions={2 * size + 4}"),
    ]:
        env = dict(os.environ, VELA_CACHE_DIR=str(root / cache))
        _, _, status = bench.run([bench.VELA, "build", "--locked"], cwd=app, env=env)
        if f"ELF packages {expected}" not in status.decode().splitlines():
            raise RuntimeError(f"unexpected package counts: {status!r}")
        bench.execute(exe, 21, 46)
        images.append(exe.read_bytes())
    if images[0] != images[1]:
        raise RuntimeError("incremental executable differs from a clean build")


def compare(options, size, current):
    tools = {"before": options.before, "incremental": current, "cargo": None}
    orders = list(itertools.permutations(tools))
    rows = {name: {"outputs": [42, 42, 44, 42]} for name in tools}
    for index in range(-2, options.samples):
        for name in orders[index % len(orders)]:
            with tempfile.TemporaryDirectory() as folder:
                root = Path(folder)
                bench.VELA = tools[name] or current
                timings = bench.project_trial(root, "rust" if name == "cargo" else "vela", size)
                for stage, elapsed in timings.items():
                    bench.record(rows[name], stage, elapsed, index >= 0)
                if name == "incremental":
                    check_relocation(root, size)
                    rows[name]["relocated_output"] = 46
    return bench.finish(rows)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path, help="path to the previous Vela compiler")
    parser.add_argument("--sizes", type=int, nargs="+", default=[256, 2048])
    parser.add_argument("--samples", type=int, default=12)
    options = parser.parse_args()
    options.before = options.before.resolve()
    current = bench.VELA
    if options.samples < 1 or min(options.sizes) < 1:
        parser.error("sample counts and sizes must be positive")
    tools = {"before": options.before, "incremental": current}
    digests = {name: hashlib.sha256(path.read_bytes()).hexdigest() for name, path in tools.items()}
    if len(set(digests.values())) != 2:
        parser.error("supply two different compiler binaries")
    data = {
        "commit": bench.version("git", "rev-parse", "HEAD"),
        "sha256": digests,
        "system": platform.platform(),
        "cpu": next(line.split(":", 1)[1].strip() for line in Path("/proc/cpuinfo").read_text()
                    .splitlines() if line.startswith("model name")),
        "affinity": sorted(os.sched_getaffinity(0)),
        "rustc": bench.version(bench.RUSTC, "--version"),
        "cargo": bench.version(bench.tool("cargo"), "--version"),
        "warmups": 2,
        "samples": options.samples,
        "seed": 21,
        "results": {size: compare(options, size, current) for size in options.sizes},
    }
    print(json.dumps(data, indent=2))


if __name__ == "__main__":
    main()
