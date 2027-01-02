#!/usr/bin/env python3
"""Measure growing and draining vectors with the same byte values at four widths."""
import argparse
import hashlib
from itertools import permutations
import json
import os
from pathlib import Path
import platform
import tempfile

import bench


def source(ty, n):
    body = """    let mut v = NEW;
    let mut i = 0;
    while i < COUNT {
        let byte = (i + x) & 255;
        PUSH;
        i = i + 1;
    }
    let mut total = 0;
    while LEN > 0 {
        total = total + POP;
    }
    x = total;
""".replace("COUNT", str(n))
    xeno = (body.replace("NEW", f"vec::new({ty})")
            .replace("PUSH", f"vec::push(&mut v, {ty}(byte))")
            .replace("LEN", "vec::len(&v)").replace("POP", "i64(vec::pop(&mut v))"))
    rust = (body.replace("NEW", f"Vec::<{ty}>::new()")
            .replace("PUSH", f"v.push({ty}::try_from(byte).unwrap())")
            .replace("LEN", "v.len()").replace("POP", "i64::try_from(v.pop().unwrap()).unwrap()"))
    return {"xeno": bench.programs("", xeno)["xeno"], "rust": bench.programs("", rust)["rust"]}


def measure(width, n, orders):
    sources = source(f"u{width}", n)
    groups, rest = divmod(n, 256)
    expected = [groups * sum(range(256)) + sum((i + x) & 255 for i in range(rest))
                for x in bench.SEEDS]
    rows = {}
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        for name in orders[0]:
            lang = "rust" if name == "rust_opt" else "xeno"
            path = root / ("main.rs" if lang == "rust" else "main.xeno")
            path.write_text(sources[lang])
            binary = root / name
            stage = "build" if name == "direct" else "release"
            bench.run(bench.build_cmd(lang, path, binary, stage))
            rows[name] = {"bytes": binary.stat().st_size}
            for seed, answer in zip(bench.SEEDS, expected):
                bench.execute(binary, seed, answer)
        for order in orders:
            for seed, answer in zip(bench.SEEDS, expected):
                for name in order:
                    elapsed = bench.execute(root / name, seed, answer)
                    bench.record(rows[name], "execute", elapsed, True)
    return {"outputs": expected, "payload_bytes": n * width // 8, "results": bench.finish(rows)}


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--elements", type=int, default=4_000_013)
    cli.add_argument("--rounds", type=int, default=4)
    args = cli.parse_args()
    if min(args.rounds, args.elements) < 1:
        cli.error("elements and rounds must be positive")
    orders = list(permutations(["direct", "release", "rust_opt"])) * args.rounds
    data = {
        "commit": bench.version("git", "rev-parse", "HEAD"),
        "seed_sha256": hashlib.sha256(bench.XENO.read_bytes()).hexdigest(),
        "system": platform.platform(),
        "cpu": next(line.split(":", 1)[1].strip() for line in Path("/proc/cpuinfo").read_text()
                    .splitlines() if line.startswith("model name")),
        "affinity": sorted(os.sched_getaffinity(0)),
        "rustc": bench.version(bench.RUSTC, "--version"),
        "cc": bench.version(bench.CC, "--version"),
        "seeds": bench.SEEDS,
        "elements": args.elements,
        "orders_per_pair_of_seeds": orders,
        "runs": {f"u{width}": measure(width, args.elements, orders) for width in (8,16,32,64)},
    }
    print(json.dumps(data, separators=(",", ":")))
