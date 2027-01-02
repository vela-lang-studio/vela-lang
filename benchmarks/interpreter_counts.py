#!/usr/bin/env python3
"""Check instruction counts with temporary instrumented copies of the two compilers."""
import argparse
import json
import os
from pathlib import Path
import shutil
import tempfile

import bench
from interpreter_dispatch import cases


def observer(tool, root):
    project = shutil.copytree(tool / "project", root / "project")
    path = project / "interpreter/src/lib.xeno"
    text = path.read_text()
    # Slot 0 combines operators. Builtins occupy slots 28 + kind, above opcodes 1..27.
    for marker, inserted in [
        ("let mut steps = 0;", "let mut counts = [0; 64];"),
        ("steps = steps + 1;", """
            let mut index = op;
            if op < 0 { index = 0; }
            if op == 15 { index = 28 + a; }
            counts[index] = counts[index] + 1;
        """),
        ("vm_host_close(&host);", """
            io::print("!counts ");
            let mut n = 0;
            while n < 64 { io::print(counts[n]); io::write(32); n = n + 1; }
            io::println(steps);
        """),
    ]:
        if text.count(marker) != 1:
            raise ValueError(f"expected exactly one {marker!r} in {path}")
        text = text.replace(marker, inserted + marker)
    path.write_text(text)
    exe = root / "observer"
    bench.run([tool / "xeno", "build", project, "--locked", "--offline", "-o", exe])
    return exe


def trace(before, tool, root):
    results = {}
    for name, args, stdin, expected, artifact in cases(before, root):
        cwd = root if artifact else bench.ROOT
        _, out, err = bench.run([tool, "run", *args], stdin, cwd=cwd)
        prefix, _, tail = out.partition(b"!counts ")
        numbers, _, suffix = tail.partition(b"\n")
        if prefix + suffix != expected or err or not numbers:
            raise ValueError(f"{name}: unexpected observer output")
        if artifact:
            path, image = artifact
            if path.read_bytes() != image:
                raise ValueError("nested compilation disagrees with direct compilation")
            path.unlink()
        *counts, steps = map(int, numbers.split())
        if len(counts) != 64 or sum(counts) != steps:
            raise ValueError(f"{name}: incomplete instruction profile")
        results[name] = {"steps": steps, "counts": {i: n for i, n in enumerate(counts) if n}}
    return results


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    opts = parser.parse_args()
    os.environ.pop("XENO_CACHE_DIR", None)
    before = opts.before.resolve()
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        old = observer(before, root / "old")
        new = observer(opts.after.resolve(), root / "new")
        first = trace(before, old, root)
        if first != trace(before, new, root):
            raise ValueError("instruction profiles differ")
        print(json.dumps(first, indent=2))
