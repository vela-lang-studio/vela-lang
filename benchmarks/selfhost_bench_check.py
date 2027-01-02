#!/usr/bin/env python3
"""Exercise the benchmark on real self-hosted compilers and rustc."""
import json
from pathlib import Path
import subprocess
import sys


def measure(*args):
    command = [sys.executable, Path(__file__).with_name("selfhost_bench.py"),
               sys.argv[1], "--warmups", "0", "--samples", "1", *args]
    return json.loads(subprocess.check_output(command))


def main():
    if len(sys.argv) != 2:
        raise SystemExit("usage: selfhost_bench_check.py COMPILER_DIRECTORY")
    data = measure("cold", "--sizes", "4")
    assert len(set(data["hosts"].values())) == 3
    case = data["results"]["4"]
    assert case["outputs"] == [23, 65]
    for name in ("direct", "gcc", "clang", "rust"):
        row = case["results"][name]
        assert len(row["check_ms"]) == len(row["build_ms"]) == 1
        assert min(row["median_ms"].values()) > 0
    assert len({case["results"][h]["sha256"] for h in data["hosts"]}) == 1
    for cc in ("gcc", "clang"):
        data = measure("cold", "--sizes", "4", "--release-cc", cc)
        case = data["results"]["4"]
        assert case["outputs"] == [23, 65]
        assert data["release_cc"] == cc
        for name in ("direct", "gcc", "clang", "rust"):
            row = case["results"][name]
            assert len(row["release_ms"]) == 1 and "build_ms" not in row
        assert len({case["results"][h]["sha256"] for h in data["hosts"]}) == 1
    data = measure("run", "--scale", "1")
    assert data["results"]["vector"]["outputs"] == [5600540000, 5602220000]
    for name in ("recurrence", "gcd", "vector"):
        case = data["results"][name]
        assert case["outputs"][0] != case["outputs"][1]
        for target in ("elf", "cc_gcc", "cc_clang", "rust_dev", "rust_opt"):
            row = case["results"][target]
            assert len(row["execute_ms"]) == 2 and min(row["execute_ms"]) > 0
    error = subprocess.run(
        [sys.executable, Path(__file__).with_name("selfhost_bench.py"),
         sys.argv[1], "cold", "--sizes", "4", "4"],
        capture_output=True, text=True,
    )
    assert error.returncode == 2 and "duplicate" in error.stderr, error
    command = [sys.executable, Path(__file__).with_name("selfhost_lookup.py"),
               Path(sys.argv[1]) / "xeno", "--sizes", "4"]
    data = json.loads(subprocess.check_output(command))
    case = data["results"]["4"]
    assert case["outputs"] == [25, 67]
    assert case["extra_linear_probes"] == 12
    assert len(case["results"]["first"]["check_ms"]) == len(case["results"]["last"]["check_ms"]) == 8
    print("passed")


if __name__ == "__main__":
    main()
