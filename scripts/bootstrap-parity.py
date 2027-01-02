#!/usr/bin/env python3
"""Check observable seed and self-hosted CLI behavior in isolated workspaces."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile


REPO = Path(__file__).resolve().parents[1]
LOCKED = ("app", "--locked", "--offline")


def require(condition, context):
    if not condition:
        raise RuntimeError(context)


def verification(root, run, seed):
    private = root / "next.xeno"
    private.write_text("fn next(x:i64)->i64 requires x<100; ensures result==x+1; {return x+1;}")
    counts = {}
    for source, count in [(private, 5), (REPO / "std/math.xeno", 24),
                          (REPO / "std/mem.xeno", 24), (REPO / "std/bytes.xeno", 1338)]:
        script = root / source.with_suffix(".smt2").name
        result = run("verify", source, "--total", "--emit-smt", script, out=None)
        summary = f", {count} queries" if seed else f"checked {count} "
        require(summary.encode() in result.stdout and b"(total correctness)" in result.stdout,
                result.stdout)
        # Both emitters annotate each goal with its expected solver answer.
        expected = [line.split()[-1] for line in script.read_bytes().splitlines()
                    if line.startswith(b"; ") and b" expect " in line]
        require(len(expected) == count and set(expected) == {b"sat", b"unsat"}, script)
        replay = run("-t:5000", "-T:30", script, exe="z3", out=None)
        require(replay.stdout.splitlines() == expected, f"Z3 replay mismatch for {source}")
        counts[source.name] = len(expected)

    run("verify", "next.xeno", "--total", "--solver", shutil.which("z3"),
        out=None, error=b"--solver" if seed else None)
    run("run", private, error=b"missing main")
    for flag in ("--verified", "--total"):
        run("build", private, flag, "-o", "no-main",
            error=b"missing main" if seed else b"requires at least one exported C function")
        require(not (root / "no-main").exists(), "verified functions became an executable")
    for name in ("alignment", "byte_order", "packed_frame", "write_range"):
        run("run", REPO / f"examples/verified/{name}.xeno", out=b"42\n")
    (root / "hidden.xeno").write_text(
        "fn hidden()->i64 ensures result==1; {return 0;} pub fn ok(){return;}")
    bad = run("verify", "hidden.xeno", "--total", "--emit-smt", "bad.smt2",
              error=b"postcondition obligation counterexample in hidden()")
    require(b"hidden.xeno:1:32" in bad.stderr, bad)
    require(not (root / "bad.smt2").exists(), "published SMT after a failed proof")
    (root / "empty.xeno").write_text("struct Only {field:i64}")
    if seed:
        require(b"0 queries" in run("verify", "empty.xeno", "--total", out=None).stdout,
                "unexpected obligations for a struct")
    else:
        run("verify", "empty.xeno", "--total", error=b"missing SMT obligations")
    return counts


def commands(root, run, seed):
    source = b"fn main()->i64{return 42;}"
    (root / "good.xeno").write_bytes(source)
    bare = run(stdin=source, out=None)
    require(bare.stdout.startswith(b"usage:" if seed else b"\x7fELF"), "unexpected no-arg output")
    run("run", "good.xeno", "--jit", out=b"42\n")
    run("run", "good.xeno", "--jit", "--", "extra", error=b"JIT does not support program arguments")
    run("run", "good.xeno", "--jit", "--node", shutil.which("node"),
        out=b"42\n", error=b"--node" if seed else None)
    run("build", "good.xeno", "--emit", "wasm", "-o", "good.wasm")
    wasm = (root / "good.wasm").read_bytes()
    require(wasm.startswith(b"\0asm"), "missing wasm magic")
    run("build", "good.xeno", "--target", "wasm", "-o", "target.wasm",
        error=None if seed else b"unsupported option")
    alias = root / "target.wasm"
    require(alias.read_bytes() == wasm if seed else not alias.exists(), "unexpected --target output")

    output = root / "answer"
    run("build", "good.xeno", "-o", output)
    original = output.read_bytes()
    with output.open("rb") as old:
        run("build", "good.xeno", "-o", output, error=None if seed else b"cannot create output")
        replaced = os.fstat(old.fileno()).st_ino != output.stat().st_ino
        require(replaced == seed and original == output.read_bytes(), "explicit output changed")
    run(exe=output, out=b"42\n")

    (root / "bad.xeno").write_text("fn main()->i64{return missing;}")
    for verb, flags in [
        ("check", ()), ("build", ()), ("verify", ()), ("run", ()),
        ("build", ("--total",)), ("run", ("--jit",)), ("build", ("--emit", "wasm")),
        ("build", ("--emit", "c", "-o", "bad.c")),
        ("build", ("--release", "-o", "bad-app")),
    ]:
        bad = run(verb, "bad.xeno", *flags,
                  error=b"unknown binding" if seed else b"#error byte 22 unknown local")
        require(b"bad.xeno:1:23" in bad.stderr, (verb, flags, bad))
    (root / "export.xeno").write_bytes(b'pub extern "C" fn demo()->i64{\r\n  return absent;\r\n}')
    for kind in ("freestanding", "certified-obj"):
        bad = run("build", "export.xeno", "--emit", kind, "-o", "bad.o",
                  error=b"unknown binding" if seed else b"#error byte 41 unknown local")
        require(b"export.xeno:2:10" in bad.stderr, (kind, bad))
    for path in ("bad.c", "bad-app", "bad.o"):
        require(not (root / path).exists(), f"unexpected output after frontend failure: {path}")
    (root / "trap.xeno").write_text('fn main(){io::println("hello");assert false;return;}')
    for engine in [(), ("--jit",)]:
        trap = run("run", "trap.xeno", *engine, error=b"assertion failed")
        require(trap.stdout.startswith(b"hello\n") and (trap.stdout == b"hello\n") == seed, trap)
        require(b"trap.xeno:1:39" in trap.stderr, trap)


def projects(root, run, seed):
    run("init", "lib", "--lib")
    for engine in [(), ("--jit",)]:
        error = run("run", "lib", "--locked", *engine, error=b"application with main")
        require(b"lib/src/lib.xeno" in error.stdout + error.stderr, error)

    app = root / "app"
    shutil.copytree(REPO / "examples/offline", app, ignore=shutil.ignore_patterns(".xeno"))
    lock, manifest = app / "Xeno.lock", app / "Xeno.toml"
    original = lock.read_bytes()
    run("run", *LOCKED, out=b"42\n")
    for explicit_cache in (False, True):
        for attempt in (1, 2):
            build = run("build", *LOCKED, cache=explicit_cache)
            hit = attempt == 2 and (seed or explicit_cache)
            require(build.stderr.startswith(b"cached " if hit else b"built "), build)
    xdg_files = [entry for entry in (root / "xdg").rglob("*") if entry.is_file()]
    require(bool(xdg_files) == seed, "unexpected XDG cache")
    pattern = "*.part" if seed else "xeno-*.build"
    require(any((root / "cache").glob(pattern)), f"missing cache entries {pattern}")
    app_bin = app / ".xeno/answer"
    run(exe=app_bin, out=b"42\n")
    run("build", *LOCKED, "--session", stdin=b"build\nbuild\r\n",
        out=b"built reused=0\nbuilt reused=3\n", error=b"--session" if seed else None)
    require(lock.read_bytes() == original, "locked commands modified the lock")

    old = app_bin.read_bytes()
    manifest.write_bytes(manifest.read_bytes().replace(b"0.1.0", b"0.2.0", 1))
    stale = b"out of date" if seed else b"version differs from lock"
    run("build", *LOCKED, error=stale)
    require(app_bin.read_bytes() == old and lock.read_bytes() == original, "published a stale build")
    run("check", "app", error=None if seed else stale)
    require((lock.read_bytes() != original) == seed, "unexpected default lock refresh")
    run("update", "app", "--offline")
    require(b"answer 0.2.0 -> scale, units\n" in run("tree", *LOCKED, out=None).stdout,
            "update did not refresh package version")
    run("run", *LOCKED, out=b"42\n")


def exercise(root, compiler, seed):
    env = {"PATH": os.environ["PATH"], "TMPDIR": str(root), "XDG_CACHE_HOME": str(root / "xdg")}
    (root / "cache").mkdir(mode=0o700)

    def run(*args, exe=compiler, out=b"", error=None, stdin=b"", cache=True):
        local = dict(env, XENO_CACHE_DIR=str(root / "cache")) if cache else env
        cmd = [exe, *args]
        result = subprocess.run(cmd, cwd=root, env=local, input=stdin, capture_output=True, timeout=60)
        if error is not None:
            diagnostic = result.stderr if seed else result.stdout
            ok = result.returncode == 1 and error in diagnostic
        else:
            progress = exe == compiler and args and args[0] == "build"
            ok = (result.returncode == 0 and (out is None or result.stdout == out)
                  and (progress or not result.stderr))
        if not ok:
            raise RuntimeError(f"{cmd} exited {result.returncode}, "
                               f"stdout={result.stdout[:240]!r}, stderr={result.stderr[:240]!r}")
        return result

    version = run("--version", out=None).stdout
    counts = verification(root, run, seed)
    commands(root, run, seed)
    projects(root, run, seed)
    return {"version": version.decode().strip(), "replayed": counts}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--seed", type=Path, required=True)
    parser.add_argument("compiler", type=Path, nargs="+")
    opts = parser.parse_args()
    for name in ("node", "z3"):
        require(shutil.which(name), f"missing {name} on PATH")
    reports = {}
    for i, compiler in enumerate([opts.seed, *opts.compiler]):
        digest = hashlib.sha256(compiler.read_bytes()).hexdigest()
        require(digest not in reports, f"duplicate compiler {compiler}")
        with tempfile.TemporaryDirectory(prefix="xeno-parity-") as work:
            report = exercise(Path(work), compiler.resolve(), i == 0)
        if i:
            require(report == next(iter(reports.values())), f"{compiler} differs from seed")
        reports[digest] = report
    print(json.dumps(reports, indent=2))


if __name__ == "__main__":
    main()
