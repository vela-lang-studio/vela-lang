#!/usr/bin/env python3
"""Measure checked file copies, repeated reads and a native build in two self-hosted tools."""
import argparse
import json
import os
from pathlib import Path
import platform
import tempfile

import bench
from bootstrap_division import cpu_ms
from selfhost_bench import digest, order


def measure(opts, hosts, args, expected, output=None, contents=None):
    rows = {name: {} for name in hosts}
    for i in range(-opts.warmups, opts.samples):
        for name in order(list(hosts), i):
            start = cpu_ms()
            ms, out, err = bench.run([hosts[name], *args])
            cpu = cpu_ms() - start
            if out != expected or err:
                raise ValueError(f"{name} {args}: {out!r} {err!r}")
            if output is not None:
                if output.read_bytes() != contents:
                    raise ValueError(f"{name} {args}: unexpected output file")
                output.unlink()
            bench.record(rows[name], "elapsed", ms, i >= 0)
            bench.record(rows[name], "cpu", cpu, i >= 0)
    return bench.finish(rows)


def cases(opts, hosts, root):
    path = root / "bytes"
    output = root / "copy"
    results = {}
    for size in (4096, 131072):
        data = bytes(range(256)) * (size // 256)
        path.write_bytes(data)
        path.chmod(0o600)
        args = ["run", "examples/copy.xeno", "--", path, output]
        results[f"copy_{size}"] = measure(opts, hosts, args, f"{size}\n".encode(), output, data)

    # Reuse the same vector. Read one network-order field per transfer.
    source = root / "read.xeno"
    answer = sum(int.from_bytes(data[i * 913:i * 913 + 2], "big") for i in range(28))
    for op in ("read", "read_private"):
        source.write_text(f"""fn main() -> i64 {{
    let path = env::arg(0);
    let mut data = vec::new(u8);
    let mut i = 0;
    let mut total = 0;
    while i < 28 {{
        assert fs::{op}(&path, &mut data);
        assert vec::len(&data) == 131072;
        let at = i * 913;
        total = total + i64(bytes::load_u16_be(&data[at..at + 2]));
        i = i + 1;
    }}
    return total;
}}
""")
        args = ["run", source, "--", path]
        results[op] = measure(opts, hosts, args, f"{answer}\n".encode())

    args = ["build", "examples/offline", "--locked", "--offline", "-o", output]
    bench.run([hosts["xeno_before"], *args])
    if bench.run([output])[1:] != (b"42\n", b""):
        raise ValueError("unexpected offline project result")
    reference = output.read_bytes()
    output.unlink()
    results["build"] = measure(opts, hosts, args, b"", output, reference)
    return results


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
    }
    with tempfile.TemporaryDirectory() as folder:
        data["results"] = cases(opts, hosts, Path(folder))
    data["load_end"] = os.getloadavg()
    print(json.dumps(data, indent=2))


if __name__ == "__main__":
    main()
