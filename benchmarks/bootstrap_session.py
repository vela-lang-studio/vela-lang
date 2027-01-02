#!/usr/bin/env python3
"""Compare fresh Xeno builds and one session on five identical project snapshots."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tempfile
import time

import bench


def project(root, size, env):
    if size is not None:
        write = bench.project_sources(root, "xeno", size)
        write(0)
        app = root / "app"
        bench.run([bench.XENO, "lock", "--offline"], cwd=app, env=env)
        return app, app / ".xeno/app", write
    app = root / "tools"
    bench.run([bench.XENO, "bootstrap", "-o", app], env=env)
    leaf = app / "c/src/lib.xeno"
    initial = leaf.read_bytes()

    def edit(value):
        prefix = f"fn session_probe()->i64{{return {value};}}\n".encode() if value else b""
        leaf.write_bytes(prefix + initial)

    return app, app / ".xeno/xeno", edit


def trial(root, size, mode):
    env = {"PATH": "/nonexistent", "TMPDIR": str(root)}
    app, exe, edit = project(root, size, env)
    command = [bench.XENO, "build", app, "--locked", "--offline"]
    times, hashes, hits = {}, {}, {}
    child = None
    try:
        for stage, change in (("cold", None), ("unchanged", None), ("edit", 1),
                              ("second", 2), ("restore", 0)):
            if change is not None:
                edit(change)
            start = time.perf_counter_ns()
            if mode == "full":
                _, out, err = bench.run(command, env=env)
                if out or not err.startswith(b"built "):
                    raise RuntimeError(f"unexpected build report: {out!r} {err!r}")
            else:
                if child is None:
                    child = subprocess.Popen([*command, "--session"], cwd=bench.ROOT,
                                             env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
                child.stdin.write(b"build\n")
                child.stdin.flush()
                response = child.stdout.readline()
                report = re.fullmatch(rb"built reused=([0-9]+)\n", response)
                if not report:
                    raise RuntimeError(f"unexpected session response: {response!r}")
                hits[stage] = int(report[1])
                if stage == "restore":
                    trailing, _ = child.communicate(timeout=30)
                    if child.returncode or trailing:
                        raise RuntimeError(f"unexpected end of session: {child.returncode}, {trailing!r}")
            times[stage] = (time.perf_counter_ns() - start) / 1e6
            hashes[stage] = hashlib.sha256(exe.read_bytes()).hexdigest()
            if size is None:
                _, out, err = bench.run([exe, "run", "examples/offline", "--locked"], env=env)
                if out != b"42\n" or err:
                    raise RuntimeError("rebuilt compiler failed its offline project")
            else:
                bench.execute(exe, 21, 42 + 2 * (change or 0))
    finally:
        if child is not None and child.poll() is None:
            child.kill()
            child.wait()
    if not hashes["cold"] == hashes["unchanged"] == hashes["restore"] or len(set(hashes.values())) != 3:
        raise RuntimeError("an edit failed to change the program or to restore its initial bytes")
    if hits and (hits["cold"] or not 0 < hits["edit"] == hits["second"] < hits["unchanged"]
                 or hits["unchanged"] != hits["restore"]):
        raise RuntimeError(f"unexpected reuse: {hits}")
    times["total"] = sum(times.values())
    return times, hashes, hits


def compare(opts, size):
    rows = {"full": {}, "session": {}}
    expected = reused = None
    for timed, order in bench.orders(opts, list(rows)):
        for mode in order:
            with tempfile.TemporaryDirectory() as directory:
                times, result, hits = trial(Path(directory), size, mode)
            if expected is not None and expected != result:
                raise RuntimeError(f"program bytes differ for {size}, {mode}")
            expected = result
            if hits:
                if reused and reused != hits:
                    raise RuntimeError(f"inconsistent reuse for {size}")
                reused = hits
            for key, ms in times.items():
                bench.record(rows[mode], key, ms, timed)
    return {"sha256": expected, "reused": reused, **bench.finish(rows)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("compiler", type=Path)
    parser.add_argument("--samples", type=int, default=8)
    parser.add_argument("--warmups", type=int, default=2)
    parser.add_argument("--sizes", type=int, nargs="+", default=[4, 256, 2048])
    opts = parser.parse_args()
    if opts.samples < 1 or opts.warmups < 0 or min(opts.sizes) < 1:
        parser.error("expected positive sample counts and sizes, and nonnegative warmups")
    bench.XENO = opts.compiler.resolve(strict=True)
    if b"--session" not in bench.run([bench.XENO, "--help"])[1]:
        parser.error("expected a self-hosted compiler with session support")
    results = {str(size): compare(opts, size) for size in opts.sizes}
    results["compiler"] = compare(opts, None)
    print(json.dumps({"compiler_sha256": hashlib.sha256(bench.XENO.read_bytes()).hexdigest(),
                      "samples": opts.samples, "warmups": opts.warmups, "results": results},
                     indent=2))


if __name__ == "__main__":
    main()
