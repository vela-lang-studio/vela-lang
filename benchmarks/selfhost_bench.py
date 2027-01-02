#!/usr/bin/env python3
"""Compare self-hosted Xeno with rustc, in whole processes with checked outputs."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import tempfile

import bench


def digest(file):
    return hashlib.sha256(file.read_bytes()).hexdigest()


def order(names, index):
    cycles, shift = divmod(index, len(names))
    rotated = names[shift:] + names[:shift]
    return rotated[::-1] if cycles % 2 else rotated


def compile_once(root, sources, answers, compiler, stage, cc):
    lang = "xeno" if compiler else "rust"
    src = root / ("main.xeno" if compiler else "main.rs")
    src.write_text(sources[lang])
    exe = root / "app"
    command = bench.build_cmd(lang, src, exe, stage)
    if compiler:
        command[0] = compiler
        if cc:
            command.extend(["--cc", shutil.which(cc)])
    elapsed, _, err = bench.run(command)
    if err:
        raise RuntimeError(f"{command}: unexpected diagnostics {err!r}")
    if stage != "check":
        for seed, answer in zip(bench.SEEDS, answers, strict=True):
            bench.execute(exe, seed, answer)
    return elapsed, exe


def cold(opts, hosts, size):
    sources, answers = bench.functions(size)
    rows = {name: {} for name in [*hosts, "rust"]}
    stages = ("release",) if opts.release_cc else ("check", "build")
    images = set()
    for stage in stages:
        for index in range(-opts.warmups, opts.samples):
            for name in order(list(rows), index):
                with tempfile.TemporaryDirectory() as folder:
                    elapsed, exe = compile_once(Path(folder), sources, answers,
                                                hosts.get(name), stage, opts.release_cc)
                    row = rows[name]
                    bench.record(row, stage, elapsed, index >= 0)
                    if stage == "check":
                        continue
                    row["bytes"] = exe.stat().st_size
                    row["sha256"] = digest(exe)
                    if name in hosts:
                        images.add(row["sha256"])
    if len(images) != 1:
        raise ValueError(f"{size} functions produced different Xeno executables")
    return {"outputs": answers, "source_bytes": {k: len(v.encode()) for k, v in sources.items()},
            "results": bench.finish(rows)}


TARGETS = ["elf", "cc_gcc", "cc_clang", "rust_dev", "rust_opt"]


def runtime(opts, hosts, count, sources, answers):
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        rows = {target: {} for target in TARGETS}
        for target, row in rows.items():
            cc = target[3:] if target.startswith("cc_") else None
            stage = "release" if cc or target == "rust_opt" else "build"
            compilers = [None] if target.startswith("rust_") else hosts.values()
            for compiler in compilers:
                _, exe = compile_once(root, sources, answers, compiler, stage, cc)
                sha = digest(exe)
                if row.setdefault("sha256", sha) != sha:
                    raise ValueError(f"{target} executables differ between compilers")
                row["bytes"] = exe.stat().st_size
                exe.replace(root / target)
        for index in range(-opts.warmups, opts.samples):
            for seed, answer in zip(bench.SEEDS, answers, strict=True):
                for name in order(TARGETS, index):
                    elapsed = bench.execute(root / name, seed, answer)
                    bench.record(rows[name], "execute", elapsed, index >= 0)
        return {"iterations": count, "outputs": answers, "results": bench.finish(rows)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="directory containing xeno, gcc and clang Xeno builds")
    parser.add_argument("--warmups", type=int, default=2)
    parser.add_argument("--samples", type=int, default=8)
    modes = parser.add_subparsers(dest="mode", required=True)
    comp = modes.add_parser("cold")
    comp.add_argument("--sizes", type=int, nargs="+", default=[64, 512, 2048])
    comp.add_argument("--release-cc", choices=("gcc", "clang"), help="measure release builds only")
    modes.add_parser("run").add_argument("--scale", type=int, default=100)
    options = parser.parse_args()
    sizes = options.sizes if options.mode == "cold" else [options.scale]
    if options.warmups < 0 or min(options.samples, *sizes) <= 0:
        parser.error("samples, sizes and scale must be positive, warmups nonnegative")
    if len(set(sizes)) != len(sizes):
        parser.error("duplicate sizes would overwrite results")
    root = options.directory.resolve()
    hosts = {"direct": root / "xeno", "gcc": root / "gcc", "clang": root / "clang"}
    hashes = {key: digest(path) for key, path in hosts.items()}
    if len(set(hashes.values())) != len(hosts):
        parser.error("supply three distinct self-hosted compilers")
    names = TARGETS if options.mode == "run" else [*hosts, "rust"]
    data = {
        "commit": bench.version("git", "rev-parse", "HEAD"),
        "bootstrap_tree": bench.version("git", "rev-parse", "HEAD:bootstrap"),
        "hosts": hashes,
        "system": platform.platform(),
        "cpu": next(line.split(":", 1)[1].strip() for line in Path("/proc/cpuinfo").read_text()
                    .splitlines() if line.startswith("model name")),
        "affinity": sorted(os.sched_getaffinity(0)),
        "rustc": bench.version(bench.RUSTC, "--version"),
        "gcc": bench.version("gcc", "--version"),
        "clang": bench.version("clang", "--version"),
        "seeds": bench.SEEDS,
        "samples": options.samples, "warmups": options.warmups,
        "orders": [order(names, i) for i in range(options.samples)],
    }
    if options.mode == "cold":
        data["release_cc"] = options.release_cc
        data["results"] = {size: cold(options, hosts, size) for size in options.sizes}
    else:
        data["results"] = {name: runtime(options, hosts, n, sources, answers)
                           for name, n, sources, answers in bench.workloads(options.scale)}
    print(json.dumps(data, indent=2))


if __name__ == "__main__":
    main()
