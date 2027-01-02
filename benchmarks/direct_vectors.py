#!/usr/bin/env python3
"""Break down direct ELF vector costs. Keep timing and correctness checks separate."""

import argparse
import hashlib
from itertools import permutations
import json
import os
from pathlib import Path
import platform
import resource
import statistics
import tempfile

import bench
from fast_integers import build


def programs(body, functions=""):
    sources = bench.programs(functions, body)
    sources["rust"] = (sources["rust"].replace("vec::new()", "Vec::new()")
                       .replace("vec::push(&mut v, ", "v.push(")
                       .replace("vec::push(v, ", "v.push(")
                       .replace("vec::pop(&mut v)", "v.pop().unwrap()")
                       .replace("vec::pop(v)", "v.pop().unwrap()")
                       .replace("vec::len(&v)>0", "!v.is_empty()")
                       .replace("vec::len(v)>0", "!v.is_empty()")
                       .replace("vec::get(&v,i-1)", "*v.last().unwrap()"))
    return sources


def workloads(batch, repeats):
    n = batch * repeats
    new = "    let mut v=vec::new();\n"
    fill = f"""    let mut i=0;
    while i<{n} {{
        vec::push(&mut v, i*7+x);
        i=i+1;
    }}
"""
    yield "fill", programs(new + fill + "    x=vec::get(&v,i-1);\n"), [
        (n - 1) * 7 + x for x in bench.SEEDS
    ]
    total = "    let mut s=0;\n"
    drain = "    while vec::len(&v)>0 {s=s+vec::pop(&mut v);}\n"
    inner = fill.replace(f"i<{n}", f"i<{batch}") + drain
    body = new + total + f"    let mut j=0; while j<{repeats} {{\n{inner}    j=j+1;}}\n    x=s;\n"
    yield "reuse", programs(body), [n * x + 7 * n * (batch - 1) // 2 for x in bench.SEEDS]
    expected = [n * x + 7 * n * (n - 1) // 2 for x in bench.SEEDS]
    helper = (fill + total + drain).replace("&mut v,", "v,").replace("&v)", "v)")
    work = f"fn work(v:&mut Vec<i64>,x:i64)->i64 {{\n{helper}    return s;\n}}"
    yield "borrow", programs(new + "    x=work(&mut v,x);\n", work), expected
    scalar = fill.replace("vec::push(&mut v, i*7+x);", "s=s+(i*7+x);")
    yield "scalar", programs(total + scalar + "    x=s;\n"), expected


def library(count):
    functions, calls = [], ["    let mut data=vec::new();\n"]
    expected = list(bench.SEEDS)
    for index in range(count):
        functions.append(f"""fn f{index}(v:&mut Vec<i64>,x:i64)->i64 {{
    let mut i=0;
    while i<16 {{
        vec::push(v, x+i);
        i=i+1;
    }}
    let mut s=0;
    while vec::len(v)>0 {{s=s+vec::pop(v);}}
    return s%65521;
}}""")
        calls.append(f"    x=f{index}(&mut data,x);\n")
        expected = [(16 * x + 120) % 65521 for x in expected]
    return programs("".join(calls), "\n".join(functions)), expected


def cold(compilers, orders, count):
    sources, expected = library(count)
    rows = {t: {} for t in orders[0]}
    for index in range(-2, 12):
        for tool in orders[index % len(orders)]:
            with tempfile.TemporaryDirectory() as tmp:
                elapsed, size = build(tool, compilers, Path(tmp), sources, expected)
            bench.record(rows[tool], "build", elapsed, index >= 0)
            rows[tool]["bytes"] = size
    return {"functions": count, "outputs": expected, "results": bench.finish(rows)}


def run(compilers, orders, sources, expected):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        rows = {}
        for tool in orders[0]:
            _, size = build(tool, compilers, root, sources, expected)
            rows[tool] = {"bytes": size, "minor_faults": []}
        for order in orders:
            for seed, value in zip(bench.SEEDS, expected):
                for tool in order:
                    row = rows[tool]
                    start = resource.getrusage(resource.RUSAGE_CHILDREN)
                    elapsed = bench.execute(root / tool, seed, value)
                    end = resource.getrusage(resource.RUSAGE_CHILDREN)
                    bench.record(row, "execute", elapsed, True)
                    bench.record(row, "user", 1000 * (end.ru_utime - start.ru_utime), True)
                    bench.record(row, "system", 1000 * (end.ru_stime - start.ru_stime), True)
                    row["minor_faults"].append(end.ru_minflt - start.ru_minflt)
        for row in rows.values():
            row["median_minor_faults"] = statistics.median(row["minor_faults"])
        return {"outputs": expected, "results": bench.finish(rows)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    args = parser.parse_args()
    compilers = {"before": args.before.resolve(), "current": bench.XENO}
    hashes = {name: hashlib.sha256(path.read_bytes()).hexdigest() for name, path in compilers.items()}
    if len(set(hashes.values())) != 2:
        parser.error("supply distinct Xeno builds")
    cold_orders = list(permutations([*compilers, "rust_dev"]))
    run_orders = list(permutations([*compilers, "rust_opt"])) * 4
    batch, repeats = 1000, 4000
    cases = list(workloads(batch, repeats))
    cases.append(next((name, sources, answers) for name, _, sources, answers in bench.workloads(100)
                      if name == "vector"))
    data = {
        "commit": bench.version("git", "rev-parse", "HEAD"),
        "system": platform.platform(),
        "cpu": next(line.split(":", 1)[1].strip() for line in Path("/proc/cpuinfo").read_text()
                    .splitlines() if line.startswith("model name")),
        "affinity": sorted(os.sched_getaffinity(0)),
        "rustc": bench.version(bench.RUSTC, "--version"),
        "sha256": hashes,
        "seeds": bench.SEEDS,
        "batch": batch,
        "repeats": repeats,
        "cold_orders": cold_orders * 2,
        "orders_per_pair_of_seeds": run_orders,
        "cold": cold(compilers, cold_orders, 256),
        "run": {name: run(compilers, run_orders, sources, expected)
                for name, sources, expected in cases},
    }
    print(json.dumps(data, indent=2))


if __name__ == "__main__":
    main()
