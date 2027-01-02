#!/usr/bin/env python3
"""Measure whole processes in fresh directories. All timings are milliseconds."""
import argparse
import json
import math
import os
from pathlib import Path
import platform
import shutil
import statistics
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
XENO = Path(os.environ.get("XENO", ROOT / "target/release/xeno")).resolve()
SEEDS = (17, 59)


def tool(name):
    if shutil.which("rustup"):
        path = subprocess.run(["rustup", "which", name], capture_output=True, text=True)
        if path.returncode == 0:
            return path.stdout.strip()
    return shutil.which(name) or name


RUSTC = tool("rustc")
CC = os.environ.get("CC", "cc")


def run(command, stdin=b"", cwd=ROOT, env=None):
    start = time.perf_counter_ns()
    result = subprocess.run(command, input=stdin, capture_output=True, cwd=cwd, env=env)
    elapsed = (time.perf_counter_ns() - start) / 1e6
    if result.returncode:
        raise RuntimeError(f"{command}: {result.stderr.decode(errors='replace')}")
    return elapsed, result.stdout, result.stderr


def version(*args):
    return run(args)[1].decode().splitlines()[0]


def orders(opts, names):
    for index in range(-opts.warmups, opts.samples):
        yield index >= 0, names if index % 2 == 0 else names[::-1]


def record(row, key, value, timed):
    if timed:
        row.setdefault(key + "_ms", []).append(value)


def finish(rows):
    for row in rows.values():
        row["median_ms"] = {
            key[:-3]: statistics.median(values)
            for key, values in row.items() if key.endswith("_ms")
        }
    return rows


def programs(helpers, body):
    # The generated helper functions are byte-identical. Only the entry ABI differs.
    xeno = f"{helpers}\nfn main() -> i64 {{\n    let mut x = io::read();\n{body}    return x;\n}}\n"
    rust = f"""{helpers}
fn main() {{
    use std::io::Read;
    let mut input = [0; 1];
    std::io::stdin().read_exact(&mut input).unwrap();
    let mut x = i64::from(input[0]);
{body}    println!("{{}}", x);
}}
"""
    return {"xeno": xeno, "rust": rust}


def functions(size, edit=0):
    helpers = []
    body = []
    expected = list(SEEDS)
    for i in range(size):
        add = i % 7 + (edit if i == size - 1 else 0)
        helpers.append(f"""fn f{i}(x: i64) -> i64 {{
    if x % 11 == {i % 11} {{ return x / 3 + {i + add}; }}
    return x + {add};
}}""")
        body.append(f"    x = f{i}(x);\n")
        expected = [
            (x // 3 + i if x % 11 == i % 11 else x) + add for x in expected
        ]
    return programs("\n".join(helpers), "".join(body)), expected


def build_cmd(lang, src, out, stage):
    if lang == "xeno":
        if stage == "check":
            return [XENO, "check", src]
        flags = ["--release"] if stage == "release" else []
        return [XENO, "build", src, *flags, "-o", out]
    level = 3 if stage == "release" else 0
    emit = "metadata" if stage == "check" else "link"
    return [RUSTC, "--edition=2024", "-C", "panic=abort", "-C", "debuginfo=0",
            "-C", "overflow-checks=yes", "-C", f"opt-level={level}",
            f"--emit={emit}", src, "-o", out]


def execute(exe, seed, expected):
    elapsed, out, err = run([exe], bytes([seed]))
    if out != f"{expected}\n".encode() or err:
        raise ValueError(f"{exe} seed {seed}: expected {expected}, got {out!r}, {err!r}")
    return elapsed


def compile_case(opts, size):
    sources, expected = functions(size)
    rows = {lang: {"source_bytes": len(text.encode())} for lang, text in sources.items()}
    for stage in ("check", "build"):
        for timed, names in orders(opts, list(rows)):
            for lang in names:
                with tempfile.TemporaryDirectory() as folder:
                    root = Path(folder)
                    src = root / ("main.rs" if lang == "rust" else "main.xeno")
                    src.write_text(sources[lang])
                    out = root / "app"
                    elapsed = run(build_cmd(lang, src, out, stage))[0]
                    record(rows[lang], stage, elapsed, timed)
                    if stage == "build":
                        for seed, value in zip(SEEDS, expected):
                            execute(out, seed, value)
                        rows[lang]["outputs"] = expected
                        rows[lang]["binary_bytes"] = out.stat().st_size
    return finish(rows)


def workloads(scale):
    n = 100000 * scale
    body = f"""    let mut i = 0;
    while i < {n} {{
        x = (x * 48271) % 2147483647;
        i = i + 1;
    }}
"""
    expected = [(x * pow(48271, n, 2147483647)) % 2147483647 for x in SEEDS]
    yield "recurrence", n, programs("", body), expected

    n = 10000 * scale
    body = f"""    let mut i = 0;
    let mut total = 0;
    while i < {n} {{
        let mut a = i + x + 1;
        let mut b = i % 32749 + x * 13 + 1;
        while b != 0 {{
            let r = a % b;
            a = b;
            b = r;
        }}
        total = total + a;
        i = i + 1;
    }}
    x = total;
"""
    expected = [
        sum(math.gcd(i+x+1, i%32749+x*13+1) for i in range(n))
        for x in SEEDS
    ]
    yield "gcd", n, programs("", body), expected

    n = 40000 * scale
    body = f"""    let mut data = vec::new();
    let mut i = 0;
    while i < {n} {{
        vec::push(&mut data, i * 7 + x);
        i = i + 1;
    }}
    let mut total = 0;
    while vec::len(&data) > 0 {{
        total = total + vec::pop(&mut data);
    }}
    x = total;
"""
    sources = programs("", body)
    sources["rust"] = (sources["rust"].replace("vec::new()", "Vec::new()")
                       .replace("vec::push(&mut data, ", "data.push(")
                       .replace("vec::len(&data) > 0", "!data.is_empty()")
                       .replace("vec::pop(&mut data)", "data.pop().unwrap()"))
    expected = [n * x + 7*n*(n-1)//2 for x in SEEDS]
    yield "vector", n, sources, expected


def execution_order(opts):
    for i, (timed, names) in enumerate(orders(opts, ["xeno", "rust"]), -opts.warmups):
        yield timed, names, (i // 2) % len(SEEDS)


def runtime_case(opts, n, sources, expected):
    rows = {lang: {"iterations": n} for lang in sources}
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        for timed, names in orders(opts, list(sources)):
            for lang in names:
                src = root / ("main.rs" if lang == "rust" else "main.xeno")
                src.write_text(sources[lang])
                exe = root / lang
                exe.unlink(missing_ok=True)
                elapsed = run(build_cmd(lang, src, exe, "release"))[0]
                record(rows[lang], "release", elapsed, timed)
                for seed, value in zip(SEEDS, expected):
                    execute(exe, seed, value)
                rows[lang]["outputs"] = expected
                rows[lang]["binary_bytes"] = exe.stat().st_size
        for timed, names, slot in execution_order(opts):
            for lang in names:
                elapsed = execute(root / lang, SEEDS[slot], expected[slot])
                record(rows[lang], "execute", elapsed, timed)
    return finish(rows)


def project_case(opts):
    rows = {"xeno": {}, "rust": {}}
    for timed, names in orders(opts, list(rows)):
        for lang in names:
            with tempfile.TemporaryDirectory() as folder:
                sample = project_trial(Path(folder), lang, opts.size)
                for stage, elapsed in sample.items():
                    record(rows[lang], stage, elapsed, timed)
                rows[lang]["outputs"] = [42, 42, 44, 42]
    return finish(rows)


def project_sources(root, lang, size):
    rust = lang == "rust"
    graph = {"app": ["alpha", "beta"], "alpha": ["shared"], "beta": ["shared"], "shared": []}
    manifest = "Cargo.toml" if rust else "Xeno.toml"
    extension = ".rs" if rust else ".xeno"
    helpers = "\n".join(
        f"fn f{i}(x: i64) -> i64 {{ if x < 0 {{ return x + {i}; }} return x; }}"
        for i in range(size)
    )
    calls = "".join(f"    value = f{i}(value);\n" for i in range(size))
    for name, deps in graph.items():
        path = root / name
        (path / "src").mkdir(parents=True)
        meta = f"[package]\nname='{name}'\nversion='1.0.0'\n"
        if rust:
            meta += "edition='2024'\n[profile.dev]\npanic='abort'\ndebug=0\noverflow-checks=true\n"
        meta += "[dependencies]\n" + "".join(f"{dep}={{path='../{dep}'}}\n" for dep in deps)
        (path / manifest).write_text(meta)
        if name == "app":
            src = programs("", "    x = alpha::apply(x) + beta::apply(x);\n")[lang]
            (path / "src" / ("main" + extension)).write_text(src)
        elif name != "shared":
            src = f"""{helpers}
pub fn apply(x: i64) -> i64 {{
    let mut value = shared::base(x);
{calls}    return value;
}}
"""
            (path / "src" / ("lib" + extension)).write_text(src)

    leaf = root / "shared/src" / ("lib" + extension)

    def edit(add):
        leaf.write_text(f"""fn private(x: i64) -> i64 {{ return x + {add}; }}
pub fn base(x: i64) -> i64 {{ return private(x); }}
""")

    return edit


def project_trial(root, lang, size, *, use_cache=True):
    rust = lang == "rust"
    env = os.environ.copy()
    env.update(XENO_CACHE_DIR=str(root / "cache"), CARGO_TARGET_DIR=str(root / "target"),
               RUSTC=RUSTC, RUSTC_WRAPPER="", RUSTC_WORKSPACE_WRAPPER="", RUSTFLAGS="",
               CARGO_INCREMENTAL="1")
    if not use_cache:
        env.pop("XENO_CACHE_DIR")
        env.update(HOME=str(root), XDG_CACHE_HOME=str(root / "other-cache"))
    edit = project_sources(root, lang, size)
    app = root / "app"
    edit(0)
    if rust:
        cargo = tool("cargo")
        run([cargo, "generate-lockfile", "--offline"], cwd=app, env=env)
        command = [cargo, "build", "--offline", "--locked", "--quiet"]
        exe = root / "target/debug/app"
    else:
        run([XENO, "lock"], cwd=app, env=env)
        command = [XENO, "build", "--locked"]
        exe = app / ".xeno/app"
    times = {}
    for stage, change, answer in [("cold", None, 42), ("unchanged", None, 42),
                                  ("edit", 1, 44), ("restore", 0, 42)]:
        if change is not None:
            edit(change)
        elapsed, _, stderr = run(command, cwd=app, env=env)
        if not rust and (b"cached " in stderr) != (use_cache and stage in ("unchanged", "restore")):
            raise RuntimeError(f"unexpected Xeno cache result: {stage}, {stderr!r}")
        times[stage] = elapsed
        execute(exe, 21, answer)
    return times


def stage_cases(opts):
    cargo = tool("cargo")
    cmd = [cargo, "build", "--offline", "--locked", "--release", "--example", "compiler-stages",
           "--message-format=json"]
    messages = [json.loads(line) for line in run(cmd)[1].splitlines()]
    tool_path = next(msg["executable"] for msg in messages if msg.get("executable"))
    rows = {}
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder) / "main.xeno"
        for size in opts.sizes:
            path.write_text(functions(size)[0]["xeno"])
            rows[size] = {}
            for timed, _ in orders(opts, ("xeno",)):
                for line in run([tool_path, path])[1].decode().splitlines():
                    stage, ns = line.split()
                    record(rows[size], stage, int(ns)/1e6, timed)
    return finish(rows)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--samples", type=int, default=7)
    parser.add_argument("--warmups", type=int, default=2)
    cases = parser.add_subparsers(dest="mode", required=True)
    for mode in ("compile", "stages"):
        comp = cases.add_parser(mode)
        comp.add_argument("--sizes", type=int, nargs="+", default=[64, 512, 2048])
    runtime = cases.add_parser("run")
    runtime.add_argument("--scale", type=int, default=100)
    project = cases.add_parser("project")
    project.add_argument("--size", type=int, default=256)
    opts = parser.parse_args()
    if opts.samples < 1 or opts.warmups < 0:
        parser.error("samples must be positive and warmups nonnegative")
    if any(n <= 0 for n in getattr(opts, "sizes", [])) or min(getattr(opts, "size", 1), getattr(opts, "scale", 1)) <= 0:
        parser.error("sizes and scale must be positive")
    if not XENO.is_file():
        parser.error("run cargo build --release --locked first or set XENO")
    data = {
        "options": vars(opts),
        "system": platform.platform(),
        "cpu": next((line.split(":", 1)[1].strip() for line in Path("/proc/cpuinfo").read_text().splitlines()
                     if line.startswith("model name")), "unknown"),
        "affinity": sorted(os.sched_getaffinity(0)),
        "rustc": version(RUSTC, "--version"),
        "cc": version(CC, "--version"),
        "commit": version("git", "rev-parse", "HEAD"),
        "seeds": [21] if opts.mode == "project" else SEEDS,
        "cargo": version(tool("cargo"), "--version"),
    }
    if opts.mode == "compile":
        data["results"] = {n: compile_case(opts, n) for n in opts.sizes}
    elif opts.mode == "project":
        data["results"] = project_case(opts)
    elif opts.mode == "stages":
        data["results"] = stage_cases(opts)
    elif opts.mode == "run":
        data["order"] = [{"first": names[0], "seed": SEEDS[slot]}
                         for timed, names, slot in execution_order(opts) if timed]
        data["results"] = {name: runtime_case(opts, n, src, expected)
                           for name, n, src, expected in workloads(opts.scale)}
    print(json.dumps(data, indent=2))


if __name__ == "__main__":
    main()
