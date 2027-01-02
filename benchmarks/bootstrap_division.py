#!/usr/bin/env python3
"""Compare two self-hosted Xeno compilers, their rebuilds and native executables."""
import argparse
import json
import os
from pathlib import Path
import platform
import resource
import shutil
import tempfile

import bench
from selfhost_bench import compile_once, digest, order


def workloads(scale):
    yield from bench.workloads(scale)
    count = 100000 * scale
    for name, dividend, value in (
        ("small", "4294901760 + k", lambda k: 4294901760 + k),
        ("wide", "4398046511104 + k", lambda k: 4398046511104 + k),
        ("negative", "-4294901760 - k", lambda k: -4294901760 - k),
        ("mixed", "(k * k * 197) & 8589934591", lambda k: (k * k * 197) % (1 << 33)),
    ):
        body = f"""    let mut i = 0;
    let mut total = 0;
    while i < {count} {{
        let k = i & 65535;
        let d = (k & 255) + x + 1;
        total = total + ({dividend}) / d;
        i = i + 1;
    }}
    x = total;
"""
        answers = []
        cycles, tail = divmod(count, 65536)
        for seed in bench.SEEDS:
            # Count each residue independently. Both languages truncate toward zero.
            total = sum((cycles + (k < tail)) * (abs(value(k)) // (k % 256 + seed + 1))
                        for k in range(65536))
            answers.append(-total if name == "negative" else total)
        yield name, count, bench.programs("", body), answers


def cpu_ms():
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    return 1000 * (usage.ru_utime + usage.ru_stime)


def rebuild(opts, hosts):
    rows = {name: {} for name in hosts}
    for i in range(-opts.warmups, opts.samples):
        for name in order(list(hosts), i):
            compiler = hosts[name]
            row = rows[name]
            with tempfile.TemporaryDirectory() as folder:
                exe = Path(folder) / "app"
                args = ["build", compiler.parent / "project", "--locked", "--offline"]
                cc = ["--release", "--cc", shutil.which(opts.release_cc)] if opts.release_cc else []
                start = cpu_ms()
                elapsed, out, err = bench.run([compiler, *args, *cc, "-o", exe])
                bench.record(row, "cpu", cpu_ms() - start, i >= 0)
                if out or err:
                    raise ValueError(f"unexpected diagnostics: {out!r} {err!r}")
                image = exe
                if opts.release_cc:
                    image = Path(folder) / "rebuilt"
                    _, out, err = bench.run([exe, *args, "-o", image])
                if out or err or image.read_bytes() != compiler.read_bytes():
                    raise ValueError(f"{compiler} did not reproduce itself: {out!r} {err!r}")
                sha = digest(exe)
                if row.setdefault("sha256", sha) != sha:
                    raise ValueError(f"{compiler} rebuild bytes differ between samples")
                row["bytes"] = exe.stat().st_size
                bench.record(row, "build", elapsed, i >= 0)
    return bench.finish(rows)


def runtime(opts, hosts, count, sources, answers):
    rows = {}
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        for target in ("elf", "gcc", "clang", "rust_dev", "rust_opt"):
            cc = target if target in ("gcc", "clang") else None
            stage = "release" if cc or target == "rust_opt" else "build"
            for name, compiler in ({"": None} if target.startswith("rust") else hosts).items():
                key = f"{target}_{name}" if name else target
                _, exe = compile_once(root, sources, answers, compiler, stage, cc)
                rows[key] = {"sha256": digest(exe), "bytes": exe.stat().st_size}
                exe.replace(root / key)
        for i in range(-opts.warmups, opts.samples):
            for seed, answer in zip(bench.SEEDS, answers, strict=True):
                for key in order(list(rows), i):
                    start = cpu_ms()
                    elapsed = bench.execute(root / key, seed, answer)
                    bench.record(rows[key], "cpu", cpu_ms() - start, i >= 0)
                    bench.record(rows[key], "execute", elapsed, i >= 0)
    return {"iterations": count, "outputs": answers, "results": bench.finish(rows)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path, help="directory containing xeno and its project")
    parser.add_argument("after", type=Path, help="directory containing xeno and its project")
    parser.add_argument("mode", choices=("rebuild", "run"))
    parser.add_argument("--warmups", type=int, default=2)
    parser.add_argument("--samples", type=int, default=16)
    parser.add_argument("--scale", type=int, default=100)
    parser.add_argument("--release-cc", choices=("gcc", "clang"), help="optimize the rebuild")
    opts = parser.parse_args()
    if opts.warmups < 0 or opts.samples <= 0 or not 1 <= opts.scale <= 300:
        parser.error("need nonnegative warmups, positive samples and scale in 1..300")
    if opts.release_cc and opts.mode != "rebuild":
        parser.error("--release-cc applies to rebuild only")
    hosts = {name: getattr(opts, name).resolve() / "xeno" for name in ("before", "after")}
    hashes = {name: digest(path) for name, path in hosts.items()}
    if hashes["before"] == hashes["after"]:
        parser.error("supply distinct self-hosted compilers")
    data = {
        "commit": bench.version("git", "rev-parse", "HEAD"),
        "bootstrap_tree": bench.version("git", "rev-parse", "HEAD:bootstrap"),
        "hosts": hashes,
        "system": platform.platform(),
        "cpu": next(line.split(":", 1)[1].strip() for line in Path("/proc/cpuinfo").read_text()
                    .splitlines() if line.startswith("model name")),
        "affinity": sorted(os.sched_getaffinity(0)),
        "load_start": os.getloadavg(),
        "rustc": bench.version(bench.RUSTC, "--version"),
        "gcc": bench.version("gcc", "--version"),
        "clang": bench.version("clang", "--version"),
        "seeds": bench.SEEDS,
        "samples": opts.samples, "warmups": opts.warmups,
    }
    if opts.mode == "run":
        data["results"] = {name: runtime(opts, hosts, n, src, expected)
                           for name, n, src, expected in workloads(opts.scale)}
    else:
        data["release_cc"] = opts.release_cc
        data["rebuild"] = rebuild(opts, hosts)
    data["load_end"] = os.getloadavg()
    print(json.dumps(data, indent=2))


if __name__ == "__main__":
    main()
