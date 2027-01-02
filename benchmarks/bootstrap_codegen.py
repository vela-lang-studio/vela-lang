#!/usr/bin/env python3
"""Measure two self-hosted development backends with checked native programs."""
import argparse
import json
import os
from pathlib import Path
import platform
import tempfile

import bench
import direct_vectors
import loop_cost
import packed_vectors
from bootstrap_division import cpu_ms, runtime
from selfhost_bench import digest, order


def workloads():
    yield from loop_cost.cases()
    n = 6_000_000
    step = "fn step(a:i64,b:i64)->i64 {return (a*17+b)&65535;}"
    body = f"    let mut i=0; while i<{n} {{x=step(x,i); i=i+1;}}\n"
    answers = []
    for seed in bench.SEEDS:
        for i in range(n):
            seed = (17 * seed + i) % 65536
        answers.append(seed)
    yield "calls", n, bench.programs(step, body), answers

    body = f"""    let mut v=vec::new();
    let mut i=0;
    while i<1024 {{vec::push(&mut v,i+x); i=i+1;}}
    i=0;
    let mut total=0;
    while i<{n} {{
        let j=(i*93)&1023;
        let value=vec::get(&v,j);
        vec::set(&mut v,j,value+1);
        total=total+value;
        i=i+1;
    }}
    x=total;
"""
    sources = bench.programs("", body)
    sources["rust"] = (sources["rust"].replace("vec::new()", "Vec::new()")
                       .replace("vec::push(&mut v,", "v.push(")
                       .replace("vec::get(&v,j)", "v[j as usize]")
                       .replace("vec::set(&mut v,j,value+1)", "v[j as usize]=value+1"))
    # Odd stride visits each slot once per cycle, incrementing its next value.
    cycles, rest = divmod(n, 1024)
    base = cycles * sum(range(1024)) + 1024 * cycles * (cycles - 1) // 2
    base += sum((i * 93) % 1024 + cycles for i in range(rest))
    yield "indexed", n, sources, [base + x * n for x in bench.SEEDS]

    n = 2_000_013
    cycles, rest = divmod(n, 256)
    answers = [cycles * sum(range(256)) + sum((i + x) % 256 for i in range(rest))
               for x in bench.SEEDS]
    for ty in ("u8", "u16", "u32", "u64"):
        yield ty, n, packed_vectors.source(ty, n), answers


def cold(opts, tools, sources, answers):
    rows = {name: {} for name in [*tools, "rust"]}
    images = {}
    for i in range(-opts.warmups, opts.samples):
        for key in order(list(rows), i):
            with tempfile.TemporaryDirectory() as folder:
                root = Path(folder)
                exe = root / "app"
                rust = key == "rust"
                src = root / ("main.rs" if rust else "main.xeno")
                lang = "rust" if rust else "xeno"
                src.write_text(sources[lang])
                cmd = bench.build_cmd(lang, src, exe, "build")
                if not rust:
                    cmd[0] = tools[key]
                start = cpu_ms()
                elapsed, out, err = bench.run(cmd)
                row = rows[key]
                bench.record(row, "cpu", cpu_ms() - start, i >= 0)
                bench.record(row, "build", elapsed, i >= 0)
                if out or err:
                    raise RuntimeError(f"unexpected build output: {out!r} {err!r}")
                for seed, answer in zip(bench.SEEDS, answers, strict=True):
                    bench.execute(exe, seed, answer)
                row["bytes"] = exe.stat().st_size
                if not rust:
                    side = key.split("_")[0]
                    sha = digest(exe)
                    if images.setdefault(side, sha) != sha:
                        raise RuntimeError(f"development images differ for {side}")
    return {"outputs": answers, "sha256": images, "results": bench.finish(rows)}


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("before", type=Path)
    cli.add_argument("after", type=Path)
    cli.add_argument("mode", choices=["run", "cold"])
    cli.add_argument("--warmups", type=int, default=2)
    cli.add_argument("--samples", type=int, default=16)
    opts = cli.parse_args()
    if opts.warmups < 0 or opts.samples < 1:
        cli.error("expected nonnegative warmups and positive samples")
    hosts = {side: getattr(opts, side).resolve() / "xeno" for side in ("before", "after")}
    if digest(hosts["before"]) == digest(hosts["after"]):
        cli.error("supply distinct self-hosted compilers")
    tools = hosts.copy()
    if opts.mode == "cold":
        for cc in ("gcc", "clang"):
            for side, host in hosts.items():
                tools[f"{side}_{cc}"] = host.parent / cc
    data = {
        "commit": bench.version("git", "rev-parse", "HEAD"),
        "bootstrap_tree": bench.version("git", "rev-parse", "HEAD:bootstrap"),
        "hosts": {name: digest(exe) for name, exe in tools.items()},
        "system": platform.platform(),
        "cpu": next(line.split(":", 1)[1].strip() for line in Path("/proc/cpuinfo").read_text()
                    .splitlines() if line.startswith("model name")),
        "affinity": sorted(os.sched_getaffinity(0)),
        "rustc": bench.version(bench.RUSTC, "--version"),
        "gcc": bench.version("gcc", "--version"),
        "clang": bench.version("clang", "--version"),
        "seeds": bench.SEEDS, "samples": opts.samples, "warmups": opts.warmups,
        "mode": opts.mode, "load_start": os.getloadavg(), "results": {},
    }
    results = data["results"]
    if opts.mode == "cold":
        for size in (64, 1024, 4096):
            results[str(size)] = cold(opts, tools, *bench.functions(size))
        results["vectors"] = cold(opts, tools, *direct_vectors.library(256))
    else:
        for name, count, sources, answers in workloads():
            row = runtime(opts, hosts, count, sources, answers)
            for cc in ("gcc", "clang"):
                if row["results"][cc + "_before"]["sha256"] != row["results"][cc + "_after"]["sha256"]:
                    raise RuntimeError(f"{name} changed {cc} output")
            results[name] = row
    data["load_end"] = os.getloadavg()
    print(json.dumps(data, separators=(",", ":")))


if __name__ == "__main__":
    main()
