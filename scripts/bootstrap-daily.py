#!/usr/bin/env python3
"""Exercise installed Xeno tools on one evolving offline project per compiler."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile


WASM_RUNNER = Path(__file__).resolve().with_name("wasm.cjs")


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def snapshot(path):
    stat = path.stat()
    return stat.st_dev, stat.st_ino, stat.st_mtime_ns, digest(path)


def vendor(project, minor, fee):
    package = project / f"vendor/fees/1.{minor}.0"
    (package / "src").mkdir(parents=True)
    (package / "Xeno.toml").write_text(f'[package]\nname = "fees"\nversion = "1.{minor}.0"\n')
    source = package / "src/lib.xeno"
    source.write_text(f"pub fn fee() -> i64 ensures result == {fee}; {{ return {fee}; }}\n")
    return source


def exercise(root, compiler, opts):
    tool = root / "xeno"
    shutil.copyfile(compiler, tool)
    tool.chmod(0o700)
    cache = root / "cache"
    cache.mkdir(mode=0o700)
    env = {"PATH": "/nonexistent", "TMPDIR": str(root), "XDG_CACHE_HOME": str(root / "xdg"),
           "XENO_CACHE_DIR": str(cache), "CARGO_TARGET_DIR": str(root / "target")}

    def run(*args, exe=tool, out=b"", error=None):
        cmd = [exe, *args]
        result = subprocess.run(cmd, cwd=root, env=env, input=b"", capture_output=True, timeout=60)
        if error is not None:
            ok = result.returncode == 1 and error in result.stdout + result.stderr
        else:
            progress = exe == tool and args and args[0] in ("test", "build")
            ok = (result.returncode == 0 and (out is None or result.stdout == out)
                  and (progress or not result.stderr))
        if not ok:
            raise RuntimeError(f"{compiler} {cmd}: {result!r}")
        return result

    for name in ("bill", "scale", "unit"):
        run("init", name, *([] if name == "bill" else ["--lib"]))
    project = root / "bill"
    main = project / "src/main.xeno"
    source = "fn main() -> i64 ensures result >= 42; { return scale::pair() + fees::fee(); }\n"
    main.write_text(source)
    (root / "unit/src/lib.xeno").write_text("pub fn amount() -> i64 ensures result == 17; { return 17; }\n")
    (root / "scale/src/lib.xeno").write_text(
        "pub fn pair() -> i64 ensures result == 34; { return unit::amount() + unit::amount(); }\n")
    run("add", "unit", "--project", "scale", "--path", "../unit", "--version", "^0.1", "--offline")
    run("add", "scale", "--project", "bill", "--path", "../scale", "--offline")
    vendor(project, 0, 8)
    run("add", "fees@^1", "--project", "bill", "--offline")
    locked = ["bill", "--locked", "--offline"]
    lock = project / "Xeno.lock"
    first = snapshot(lock)
    tree = b"fees 1.0.0\nunit 0.1.0\nscale 0.1.0 -> unit\nbill 0.1.0 -> fees, scale\n"
    for exe in ([tool, opts.seed] if opts.seed else [tool]):
        run("tree", *locked, exe=exe, out=tree)
        run("check", "bill/Xeno.toml", "--locked", exe=exe)
        run("run", *locked, exe=exe, out=b"42\n")
    proof = ["--total", "--solver", opts.solver]
    jit = ["--jit", "--node", opts.node]
    (project / "tests").mkdir()

    def test_all_engines(test, expected):
        (project / "tests/amount.xeno").write_text(test)
        for engine in ([], ["--native"], jit):
            result = run("test", *locked, *proof, *engine, out=expected)
            if not result.stderr.endswith(b"1 passed\n") or b"total correctness" not in result.stderr:
                raise RuntimeError(f"missing test summary: {result!r}")

    test_all_engines(source, b"42\n")
    run("run", *locked, *jit, out=b"42\n")
    run("build", *locked, "--emit", "wasm", "-o", "bill.wasm")
    run("--liftoff-only", WASM_RUNNER, "bill.wasm", exe=opts.node, out=b"42\n")
    checked = run("build", *locked, *proof, out=None)
    if b"total correctness" not in checked.stdout:
        raise RuntimeError("missing build-time verification")
    app = project / ".xeno/bill"
    run(exe=app, out=b"42\n")
    run("build", *locked, "--emit", "obj", "-o", "bill.o")
    run("link", "--emit", "exe", "bill.o", "-o", "relinked")
    run(exe=root / "relinked", out=b"42\n")
    if (root / "relinked").read_bytes() != app.read_bytes():
        raise RuntimeError("retained-object relink changed the application")

    newer = vendor(project, 1, 11)
    if b"cached " not in run("build", *locked).stderr:
        raise RuntimeError("locked rebuild did not report a cache hit")
    if snapshot(lock) != first:
        raise RuntimeError("locked operations modified Xeno.lock")
    run(exe=app, out=b"42\n")
    run("update", "bill", "--offline")
    run("tree", *locked, out=tree.replace(b"1.0.0", b"1.1.0"))
    run("build", *locked)
    run(exe=app, out=b"45\n")
    if opts.seed:
        run("run", *locked, exe=opts.seed, out=b"45\n")
    saved = snapshot(lock), snapshot(app)
    original = newer.read_bytes()
    newer.write_bytes(original.replace(b"11", b"10"))
    run("build", *locked, error=b"checksum mismatch")
    if saved != (snapshot(lock), snapshot(app)):
        raise RuntimeError("rejected package contents changed the lock or application")
    newer.write_bytes(original)

    # This snapshot builds without a proof. A cache hit must not bypass the new obligation.
    main.write_text(source.replace(">= 42", "== 42"))
    run("build", *locked)
    saved = snapshot(lock), snapshot(app)
    run("build", *locked, *proof, error=b"postcondition obligation counterexample")
    if saved != (snapshot(lock), snapshot(app)):
        raise RuntimeError("failed verification changed the lock or application")
    main.write_text(source)
    verified = run("verify", *locked, *proof, "--emit-smt", "bill.smt2", out=None)
    if b"total correctness" not in verified.stdout or b"(check-sat)" not in (root / "bill.smt2").read_bytes():
        raise RuntimeError("missing verification evidence")

    (project / "src/lib.xeno").write_text(
        'pub extern "C" fn invoice() -> i64 { return scale::pair() + fees::fee(); }\n')
    test_all_engines("fn main() -> i64 { return bill::invoice(); }\n", b"45\n")
    products = {"header": "bill.h", "obj": "bill-lib.o", "static": "libbill.a", "shared": "libbill.so"}
    (root / "client.xeno").write_text(
        'extern "C" fn invoice() -> i64; fn main() -> i64 { return invoice(); }\n')
    for kind, file in products.items():
        run("build", *locked, "--lib", "--emit", kind, "-o", file)
        if kind != "header":
            run("build", "client.xeno", "--allow-ffi", "--link", file, "-o", kind)
            run(exe=root / kind, out=b"45\n")
    return {name: digest(root / name) for name in
            ["bill/Xeno.lock", "bill.wasm", "bill.o", "relinked", "bill.smt2", *products.values()]}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("compilers", nargs="+", type=Path)
    parser.add_argument("--seed", type=Path, help="optional installed Rust seed for read-only comparison")
    parser.add_argument("--node", default=shutil.which("node"))
    parser.add_argument("--solver", default=shutil.which("z3"))
    opts = parser.parse_args()
    if not opts.node or not opts.solver:
        parser.error("provide Node and Z3 paths")
    opts.node, opts.solver = Path(opts.node).absolute(), Path(opts.solver).absolute()
    if opts.seed:
        opts.seed = opts.seed.absolute()
    reports = {}
    for compiler in opts.compilers:
        key = digest(compiler)
        if key in reports:
            parser.error(f"duplicate compiler image: {compiler}")
        with tempfile.TemporaryDirectory(dir=os.environ.get("TMPDIR")) as tmp:
            outputs = exercise(Path(tmp), compiler, opts)
        if reports:
            baseline = next(iter(reports.values()))
            changed = [name for name in outputs if baseline[name] != outputs[name]]
            if changed:
                raise RuntimeError(f"{compiler}: differing outputs: {', '.join(changed)}")
        reports[key] = outputs
    print(json.dumps(reports, indent=2))


if __name__ == "__main__":
    main()
