#!/usr/bin/env python3
"""Repeat the cold-build helpers and exercise decimal digits and signed byte offsets."""
import argparse
import json
import os
from pathlib import Path
import platform

import bench
from bootstrap_division import runtime
from selfhost_bench import digest


def chain(size, count):
    rounds, extra = divmod(count, size)
    if extra:
        raise ValueError("each iteration must call every helper")
    helpers = bench.functions(size)[0]["xeno"].split("fn main()")[0]
    # Keep the long call sequence outside the loop in both languages.
    helpers += "fn chain(seed:i64) -> i64 {\n    let mut x = seed;\n"
    helpers += "".join(f"    x = f{i}(x);\n" for i in range(size))
    helpers += "    return x;\n}\n"
    body = f"""    let mut i = 0;
    let mut sum = 0;
    while i < {rounds} {{
        x = chain(x);
        sum = sum + x;
        x = x + 1;
        i = i + 1;
    }}
    x = sum;
"""
    answers = []
    for x in bench.SEEDS:
        total = 0
        for _ in range(rounds):
            for i in range(size):
                x = (x // 3 + i if x % 11 == i % 11 else x) + i % 7
            total += x
            x += 1
        answers.append(total)
    return f"chain-{size}", count, bench.programs(helpers, body), answers


def digits(count):
    body = f"""    let mut i = 0;
    let mut sum = 0;
    while i < {count} {{
        let mut n = i + x;
        while n > 0 {{
            let digit = 48 + n % 10;
            sum = sum + digit;
            n = n / 10;
        }}
        i = i + 1;
    }}
    x = sum;
"""
    answers = [sum(sum(map(ord, str(i + seed))) for i in range(count)) for seed in bench.SEEDS]
    return "digits", count, bench.programs("", body), answers


def mask(count):
    body = f"""    let mut i = 0;
    let mut sum = 0;
    while i < {count} {{
        let delta = ((x + i) & 255) - 128;
        sum = sum + delta;
        i = i + 1;
    }}
    x = sum;
"""
    cycles, tail = divmod(count, 256)
    answers = [cycles * -128 + sum((i + seed) % 256 - 128 for i in range(tail))
               for seed in bench.SEEDS]
    return "mask", count, bench.programs("", body), answers


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("--warmups", type=int, default=2)
    parser.add_argument("--samples", type=int, default=16)
    opts = parser.parse_args()
    hosts = {"before": opts.before.resolve(), "after": opts.after.resolve()}
    hashes = {name: digest(tool) for name, tool in hosts.items()}
    if hashes["before"] == hashes["after"] or opts.warmups < 0 or opts.samples <= 0:
        parser.error("need distinct compilers, positive samples and nonnegative warmups")
    os.environ.pop("XENO_CACHE_DIR", None)
    data = {
        "commit": bench.version("git", "rev-parse", "HEAD"),
        "system": platform.platform(), "hosts": hashes, "load_start": os.getloadavg(),
        "affinity": sorted(os.sched_getaffinity(0)), "seeds": bench.SEEDS,
        "rustc": bench.version(bench.RUSTC, "--version"),
        "gcc": bench.version("gcc", "--version"), "clang": bench.version("clang", "--version"),
        "warmups": opts.warmups, "samples": opts.samples, "results": {},
    }
    for case in [chain(n, 6553600) for n in (64, 512, 2048, 4096)] + [digits(1000000), mask(10000000)]:
        name, count, sources, answers = case
        data["results"][name] = runtime(opts, hosts, count, sources, answers)
    data["load_end"] = os.getloadavg()
    print(json.dumps(data, indent=2))


if __name__ == "__main__":
    main()
