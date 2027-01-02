#!/usr/bin/env python3
"""Compare complete release builds, and replay their C stages independently."""
import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import platform
import shutil
import tempfile

import bench
from bootstrap_division import cpu_ms
import direct_vectors
from selfhost_bench import digest, order


def workload(name, root, before):
    if name == "compiler":
        return [before.parent / "project", "--locked", "--offline"], None, [42]
    if name == "offline":
        return ["examples/offline", "--locked", "--offline"], None, [42]
    if name == "window":
        return ["examples/verified/vector_window.xeno"], None, [42]
    if name.startswith("v"):
        sources, answers = direct_vectors.library(int(name[1:]))
    else:
        sources, answers = bench.functions(int(name))
    src, rust = root / "main.xeno", root / "main.rs"
    src.write_text(sources["xeno"])
    rust.write_text(sources["rust"])
    return [src], rust, answers


def observe(row, stage, command, timed, stdin=b""):
    start = cpu_ms()
    elapsed, out, err = bench.run(command, stdin)
    cpu = cpu_ms() - start
    if out or err:
        raise ValueError(f"{command}: unexpected diagnostics {out!r} {err!r}")
    bench.record(row, stage, elapsed, timed)
    bench.record(row, "cpu" if stage == "build" else stage + "_cpu", cpu, timed)


def replay(hosts, compilers, args, root):
    sources, stages = {}, {}
    for side, tool in hosts.items():
        source = root / (side + ".c")
        row = sources[side] = {}
        observe(row, "emit", [tool, "build", *args, "--emit", "c", "-o", source], True)
        code = source.read_bytes()
        row.update(bytes=len(code), dynamic_64=code.count(b"__builtin_constant_p("),
                   sha256=sha256(code).hexdigest())
        for name, cc in compilers.items():
            row = stages[side + "_" + name] = {}
            obj, exe = root / "code.o", root / "exe"
            observe(row, "compile", [cc, "-std=c11", "-O3", "-pipe", "-c", "-x", "c",
                                     "-", "-o", obj], True, code)
            observe(row, "link", [cc, obj, "-o", exe], True)
            row.update(sha256=digest(exe), bytes=exe.stat().st_size, object_bytes=obj.stat().st_size)
    return sources, stages


def measure(opts, hosts, name, root):
    args, rust, answers = workload(name, root, hosts["before"])
    compilers = {cc: shutil.which(cc) for cc in ("gcc", "clang")}
    tools = {side + "_" + cc: (tool, path) for cc, path in compilers.items()
             for side, tool in hosts.items()}
    sources, stages = replay(hosts, compilers, args, root)
    rows = {key: {} for key in tools}
    if rust:
        rows["rust"] = {}
    for i in range(-opts.warmups, opts.samples):
        for key in order(list(rows), i):
            with tempfile.TemporaryDirectory(dir=root) as folder:
                exe = Path(folder) / "app"
                if key == "rust":
                    command = bench.build_cmd("rust", rust, exe, "release")
                else:
                    tool, cc = tools[key]
                    command = [tool, "build", *args, "--release", "--cc", cc, "-o", exe]
                row = rows[key]
                observe(row, "build", command, i >= 0)
                row["bytes"] = exe.stat().st_size
                if key != "rust":
                    row["sha256"] = digest(exe)
                    if row["sha256"] != stages[key]["sha256"]:
                        raise ValueError(f"{key} release output differs from independent C build")
                if rust:
                    for seed, expected in zip(bench.SEEDS, answers, strict=True):
                        bench.execute(exe, seed, expected)
                else:
                    command = [exe]
                    if name == "compiler":
                        rebuilt = exe.with_name("rebuilt")
                        bench.run([exe, "build", *args, "-o", rebuilt])
                        if rebuilt.read_bytes() != (hosts["before"].parent / "xeno").read_bytes():
                            raise ValueError(f"{key} failed to reproduce the input compiler")
                        command += ["run", "examples/offline", "--locked", "--offline"]
                    if bench.run(command)[1:] != (b"42\n", b""):
                        raise ValueError(f"{key} {name} produced an incorrect result")
    return {"outputs": answers, "c": sources, "replay": stages, "results": bench.finish(rows)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("--warmups", type=int, default=1)
    parser.add_argument("--samples", type=int, default=10)
    parser.add_argument("--cases", nargs="+", default=["64", "512", "2048", "v32", "offline", "window"])
    opts = parser.parse_args()
    if opts.warmups < 0 or opts.samples < 1 or len(set(opts.cases)) != len(opts.cases):
        parser.error("need nonnegative warmups, positive samples and distinct cases")
    for case in opts.cases:
        size = case.removeprefix("v")
        if case not in ("window", "offline", "compiler") and (not size.isdecimal() or int(size) <= 0):
            parser.error("expected a function count, v<count>, offline, window or compiler")
    os.environ.pop("XENO_CACHE_DIR", None)
    hosts = {"before": opts.before.resolve(), "after": opts.after.resolve()}
    hashes = {key: digest(tool) for key, tool in hosts.items()}
    if hashes["before"] == hashes["after"]:
        parser.error("supply two distinct self-hosted compilers")
    data = {
        "commit": bench.version("git", "rev-parse", "HEAD"),
        "hosts": hashes, "system": platform.platform(),
        "affinity": sorted(os.sched_getaffinity(0)), "load_start": os.getloadavg(),
        "samples": opts.samples, "warmups": opts.warmups, "seeds": bench.SEEDS,
        "rustc": bench.version(bench.RUSTC, "--version"),
        "gcc": bench.version("gcc", "--version"), "clang": bench.version("clang", "--version"),
        "results": {},
    }
    for name in opts.cases:
        with tempfile.TemporaryDirectory() as folder:
            data["results"][name] = measure(opts, hosts, name, Path(folder))
    data["load_end"] = os.getloadavg()
    print(json.dumps(data, indent=2))


if __name__ == "__main__":
    main()
