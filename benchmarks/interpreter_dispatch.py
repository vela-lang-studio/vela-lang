#!/usr/bin/env python3
"""Check and time interpreter workloads, including a compiler running inside itself."""
import argparse
import json
import os
from pathlib import Path
import platform
import tempfile

import bench
from bootstrap_division import cpu_ms
from selfhost_bench import digest, order


def vector_sum():
    buf = bytearray(range(256)) * 4
    total = 0
    for i in range(26000):
        at = i * 93 % len(buf)
        total += buf[at]
        buf[at] ^= 123
    return total


def compact(seed):
    data = bytearray((i ^ seed) & 255 for i in range(1032))
    x = seed
    for i in range(1200):
        pos = i * 17 % 1024
        x ^= int.from_bytes(data[pos:pos + 8], "big") ^ i
        data[pos:pos + 8] = x.to_bytes(8, "little")
    return x >> 1


def cases(before, root):
    for name, seed, answer in (("vector", b"", vector_sum()), ("scalar", b"", sum(range(50000))),
                               ("compact", bytes([17]), compact(17))):
        yield name, [f"benchmarks/interpreter/{name}.xeno"], seed, f"{answer}\n".encode(), None
    stream = bytes(range(256)) * 85
    yield "reverse", ["examples/bytes.xeno"], stream, stream[::-1], None
    yield "offline", ["examples/offline", "--locked", "--offline"], b"", b"42\n", None
    yield "window", ["examples/verified/vector_window.xeno"], b"", b"42\n", None

    # Both versions interpret the same compiler sources, including the same help text.
    nested = [before / "project", "--locked", "--offline", "--"]
    tool = before / "xeno"
    help_text = bench.run([tool, "--help"])[1]
    yield "help", [*nested, "--help"], b"", help_text, None
    yield "run", [*nested, "run", "examples/offline", "--locked", "--offline"], b"", b"42\n", None
    src = root / "small.xeno"
    src.write_text("fn main()->i64{return 42;}\n")
    output = root / "elf"
    args = ["build", src.name, "-o", output.name]
    bench.run([tool, *args], cwd=root)
    if bench.run([output])[1:] != (b"42\n", b""):
        raise ValueError("unexpected answer from compiled program")
    image = output.read_bytes()
    output.unlink()
    yield "build", [*nested, *args], b"", b"", (output, image)


def measure(opts, hosts, args, stdin, expected, artifact):
    rows = {name: {} for name in hosts}
    cwd = artifact[0].parent if artifact else bench.ROOT
    for i in range(-opts.warmups, opts.samples):
        for name in order(list(hosts), i):
            start = cpu_ms()
            elapsed, out, err = bench.run([hosts[name], "run", *args], stdin, cwd=cwd)
            cpu = cpu_ms() - start
            if out != expected or err:
                raise ValueError(f"{name} {args}: {out[:80]!r} {err[:80]!r}")
            if artifact:
                exe, image = artifact
                if exe.read_bytes() != image:
                    raise ValueError(f"{name} nested build differs from direct compilation")
                exe.unlink()
            bench.record(rows[name], "elapsed", elapsed, i >= 0)
            bench.record(rows[name], "cpu", cpu, i >= 0)
    return bench.finish(rows)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("--warmups", type=int, default=2)
    parser.add_argument("--samples", type=int, default=12)
    opts = parser.parse_args()
    if opts.warmups < 0 or opts.samples < 1:
        parser.error("need nonnegative warmups and positive samples")
    os.environ.pop("XENO_CACHE_DIR", None)
    hosts = {f"{tool}_{stage}": getattr(opts, stage).resolve() / tool
             for tool in ("xeno", "gcc", "clang") for stage in ("before", "after")}
    hashes = {name: digest(path) for name, path in hosts.items()}
    if len(set(hashes.values())) != len(hosts):
        parser.error("supply six distinct compilers")
    data = {
        "commit": bench.version("git", "rev-parse", "HEAD"),
        "hosts": hashes, "system": platform.platform(),
        "affinity": sorted(os.sched_getaffinity(0)), "load_start": os.getloadavg(),
        "samples": opts.samples, "warmups": opts.warmups,
        "gcc": bench.version("gcc", "--version"), "clang": bench.version("clang", "--version"),
        "results": {},
    }
    with tempfile.TemporaryDirectory() as folder:
        for key, *case in cases(opts.before.resolve(), Path(folder)):
            data["results"][key] = measure(opts, hosts, *case)
    data["load_end"] = os.getloadavg()
    print(json.dumps(data, indent=2))


if __name__ == "__main__":
    main()
