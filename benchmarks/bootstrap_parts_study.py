#!/usr/bin/env python3
"""Compare two successive in-memory Xeno builds to unmodified native output."""

import argparse
import hashlib
import os
import shutil
from pathlib import Path
import subprocess
import tempfile


def run(*cmd, data=b"", status=0):
    p = subprocess.run(cmd, cwd=work, input=data, capture_output=True, timeout=60)
    if p.returncode != status:
        raise RuntimeError(f"{cmd} returned {p.returncode}: {p.stdout!r} {p.stderr!r}")
    return p


def project(name, lower, middle, root):
    path = work / name
    for folder, package, kind, dependency, source in (
        ("lower", "lower", "lib", "", lower),
        ("middle", "middle", "lib", 'lower = { path = "../lower" }', middle),
        ("", "runner", "main", 'middle = { path = "middle" }', root),
    ):
        src = path / folder / "src"
        src.mkdir(parents=True)
        (src.parent / "Xeno.toml").write_text(
            f'[package]\nname = "{package}"\nversion = "0.1.0"\n\n[dependencies]\n{dependency}\n'
        )
        (src / f"{kind}.xeno").write_text(source)
    run(compiler, "lock", path, "--offline")
    return path


def compare(before, after, expected, app=(), output=b"42\n", trap=None, link=None):
    status = int(trap is not None)
    for mode in (["--emit", "obj"], []):
        flags = []
        if link:
            flags = ["--allow-ffi"] if mode else ["--allow-ffi", "--link", link]
        args = ["build", after, "--offline", "--locked", *flags, *mode, "-o"]
        original = work / "full"
        result = work / "warm"
        original.unlink(missing_ok=True)
        result.unlink(missing_ok=True)
        run(reference, *args, original)
        trial = run(study, *args, result, data=os.fsencode(before))
        if original.read_bytes() != result.read_bytes():
            raise RuntimeError(f"output differs for {after.name} {mode}")
        if trial.stdout != expected:
            raise RuntimeError(f"{after.name}: expected {expected!r}, got {trial.stdout!r}")
        if not mode:
            full = run(original, *app, status=status)
            warm = run(result, *app, status=status)
            if (full.stdout, full.stderr) != (warm.stdout, warm.stderr):
                raise RuntimeError("different runtime behavior")
            if status != 0:
                if warm.stderr != trap:
                    raise RuntimeError(warm.stderr)
                print(warm.stderr.decode().strip())
            if status == 0 and warm.stdout != output:
                raise RuntimeError("unexpected program result")
            print(after.name, trial.stdout.decode().strip())


def reject(before, after, diagnosis):
    destination = work / "bad"
    args = ["build", after, "--offline", "--locked", "-o", destination]
    fresh = run(reference, *args, status=1)
    trial = run(study, *args, data=os.fsencode(before), status=1)
    if destination.exists() or diagnosis not in fresh.stdout or fresh.stdout != trial.stdout:
        raise RuntimeError((fresh.stdout, trial.stdout))
    print(after.name, trial.stdout.decode().strip())


def bootstrap():
    prior = work / "previous-tool"
    current = work / "edited-tool"
    subprocess.run([compiler, "bootstrap", "-o", prior], check=True)
    shutil.copytree(prior, current)
    source = current / "c/src/lib.xeno"
    source.write_bytes(b"fn study_helper() -> i64 { return 619 / 13; }\n" + source.read_bytes())

    def count(path):
        return sum(line.startswith(("fn ", "pub fn ")) for line in path.read_text().splitlines())

    built = count(source)
    reused = sum(count(p) for p in current.rglob("*.xeno") if p != source)
    stats = f"compiled {built} reused {reused} std 0\n".encode()
    compare(prior, current, stats, app=("run", work / "new", "--locked", "--offline"))
    stage = work / "rebuilt"
    run(work / "warm", "build", current, "--locked", "--offline", "-o", stage)
    if stage.read_bytes() != (work / "warm").read_bytes():
        raise RuntimeError("stage mismatch")
    print("self-rebuild", stage.stat().st_size, hashlib.sha256(stage.read_bytes()).hexdigest())


def suite():
    middle = "pub fn twice() -> i64 { return lower::base() * 2; }"
    root = "fn main() -> i64 { return middle::twice(); }"
    old = project("old", "pub fn base() -> i64 { return 17; }", middle, root)
    new = project("new", "fn extra() -> i64 { return 1; }\npub fn base() -> i64 { return 20 + extra(); }", middle, root)
    compare(old, new, b"compiled 2 reused 2 std 0\n")
    vector = """
pub fn twice() -> i64 {
    let mut small = vec::new(u8);
    vec::push(&mut small, u8(lower::base()));
    let mut wide = vec::new();
    vec::push(&mut wide, i64(vec::get(&small, 0)));
    assert env::count() == 1;
    let arg = env::arg(0);
    assert vec::len(&arg) == 1;
    io::print("value ");
    return math::abs(xeno_scale(vec::get(&wide, 0))) + descend(3) / 5;
}
fn descend(i: i64) -> i64 {
    if i == 0 { return 0; }
    return 1 + descend(i - 1);
}
pub extern "C" fn xeno_scale(value: i64) -> i64 { return value * 2; }
"""
    small = project("with-min", "pub fn base() -> i64 { return math::min(17, 20); }", vector, root)
    large = project("without-min", "fn add() -> i64 { return 1; }\npub fn base() -> i64 { return 20 + add(); }", vector, root)
    compare(small, large, b"compiled 2 reused 4 std 1\n", ("a",), b"value 42\n")
    fail = "pub fn twice() -> i64 { assert lower::base() == 17; return 42; }"
    before = project("before-trap", "pub fn base() -> i64 { return 17; }", fail, root)
    after = project("after-trap", "// 增长源位置\npub fn base() -> i64 { return 21; }", fail, root)
    compare(before, after, b"compiled 1 reused 2 std 0\n", trap=b"error at byte 100: assertion failed\n")
    external = work / "api.xeno"
    obj = work / "api.o"
    external.write_text('pub extern "C" fn adjust(x: i64) -> i64 { return x + 1; }')
    run(reference, "build", external, "--emit", "obj", "-o", obj)
    foreign = 'extern "C" fn adjust(x: i64) -> i64;\npub fn twice() -> i64 { return 2 * adjust(lower::base()); }'
    before = project("ffi-old", "pub fn base() -> i64 { return 17; }", foreign, root)
    after = project("ffi-new", "fn add() -> i64 { return 1; } pub fn base() -> i64 { return 19 + add(); }", foreign, root)
    compare(before, after, b"compiled 2 reused 2 std 0\n", link=obj)
    reject(old, project("signature", "pub fn base(x: i64) -> i64 { return x; }", middle, root), b"wrong argument count")
    valid = "pub fn base() -> i64 { return 21; }"
    bad = " fn unused() -> i64 { return false; }"
    reject(old, project("unchecked", valid + bad, middle, root), b"expected i64")
    claim = "pub fn base() -> i64 ensures result == 21; { return 21; }"
    caller = "fn hidden() -> i64 ensures result == 21; { return lower::base(); }"
    caller += "pub fn twice() -> i64 { return 42; }"
    proof = project("proved", claim, caller, root)
    broken = project("broken", claim.replace("21", "20"), caller, root)
    compare(proof, broken, b"compiled 1 reused 3 std 0\n")
    solver = shutil.which("z3")
    if not solver:
        raise RuntimeError("z3 required")
    flags = ["--locked", "--offline", "--solver", solver]
    if b"checked " not in run(compiler, "verify", proof, "--total", *flags).stdout:
        raise RuntimeError("positive verification missing")
    run(compiler, "build", broken, "--locked", "--offline")
    for action in (["verify", broken, "--total"], ["build", broken, "--verified"], ["build", broken, "--total"]):
        rejected = run(compiler, *action, *flags, status=1)
        if b"counterexample in hidden(" not in rejected.stdout:
            raise RuntimeError(rejected.stdout)
    print("verified before edit, rejected hidden contract in all 3 commands")
    api = 'pub extern "C" fn exposed() -> i64 { return 42; }'
    api_old = project("api", valid, middle + api, root)
    reject(api_old, project("duplicate", valid + api, middle + api, root), b"duplicate C symbol")
    reject(api_old, project("no-main", valid, middle + api, "fn other() { return; }"), b"missing main")
    record = "pub struct Pair { a: i64, b: i64 } pub fn pair() -> Pair { return Pair { a: 21, b: 13 }; }"
    reader = "pub fn twice() -> i64 { let p = lower::pair(); return 2 * p.a; }"
    normal = project("struct", record, reader, root)
    changed = project("swapped", record.replace("a: i64, b:", "b: i64, a:"), reader, root)
    compare(normal, changed, b"compiled 3 reused 0 std 0\n")
    moved = " fn unused() -> i64 { let v = vec::new(); let w = v; return vec::len(&v); }"
    reject(old, project("ownership", valid + moved, middle, root), b"use of moved vector")
    bounds = 'pub fn twice() -> i64 { return text::byte("x", lower::base()); }'
    pad = project("shrink-old", "// old upper bound\n" + valid, bounds, root)
    short = project("shrink-new", valid, bounds, root)
    compare(pad, short, b"compiled 1 reused 2 std 0\n", trap=b"error at byte 67: text index out of bounds\n")
    state = "pub fn base() -> i64 { return env::count() + math::clamp(21, 1, 42); }"
    hosted = project("hosted", state, middle, root)
    pure = project("pure", valid, middle, root)
    compare(hosted, pure, b"compiled 1 reused 2 std 0\n")
    compare(pure, hosted, b"compiled 1 reused 2 std 3\n")
    reject(old, project("private", valid.removeprefix("pub "), middle, root), b"private")
    bootstrap()


def instrument(source):
    def patch(before, after, count=1):
        nonlocal source
        if source.count(before) != count:
            raise ValueError(f"unexpected driver shape around {before!r}")
        source = source.replace(before, after)

    patch("let image = compile_functions(&source, &functions, allow_ffi);",
          "let image = study_build(&source, &functions, allow_ffi);")
    patch("    let address = vec::get(out, label);\n    let site = branch(out, op);", """
    let site = branch(out, op);
    if label > 1 && vec::get(out, 9) != 0 {
        vec::set(out, site, (1 << 32) + label - 3);
        return;
    }
    study_reference(out, site, label);
    return;
}

fn study_reference(out: &mut Vec<i64>, site: i64, label: i64) {
    let address = vec::get(out, label);""")
    patch("let target = vec::get(out, 3) + offset;", """if vec::get(out, 9) != 0 {
        let at = branch(out, op);
        vec::set(out, at, (2 << 32) + offset);
        return;
    }
    let target = vec::get(out, 3) + offset;""")
    patch("dword(out, pos);", "study_position(out, pos);", 4)
    patch('machine(out, "5fb9"); // pop rdi / mov ecx, pos\n            dword(out, name);',
          'machine(out, "5fb9");\n            study_position(out, name);')

    start = source.index("fn checked_bodies(")
    stop = source.index("    begin_program(out, s, functions, entry);", start)
    checks = source[start:stop].replace("fn checked_bodies(", "fn study_bodies(").replace(
        "allow_ffi: bool)", """allow_ffi: bool, capture: bool, fragments: &mut Vec<i64>,
    old: &Vec<i64>, prior: &Vec<i64>)""")
    return source + STUDY + checks + "    begin_program(out, s, functions, entry);" + BODIES


STUDY = """
// A complete old checked build stays in memory. Never accept fragments from a file.
fn study_build(s: &Vec<i64>, functions: &Vec<i64>, ffi: bool) -> Vec<i64> {
    let path = read_source();
    let mut prior = type_table();
    vec::set(&mut prior, 6, 1);
    let old = declared_source(project_bundle_for(&path, false), &mut prior);
    let mut fragments = vec::new();
    zero_until(&mut fragments, vec::len(&prior));
    let mut cold = vec::new();
    let first = study_bodies(&mut cold, &old, &prior, ffi, true, &mut fragments, &old, &prior);
    end_program(&mut cold, &prior, first);
    let mut out = vec::new();
    let entry = study_bodies(&mut out, s, functions, ffi, false, &mut fragments, &old, &prior);
    end_program(&mut out, functions, entry);
    return out;
}

// Use the high bits in the emitter's i64 slots for typed four-byte fixups.
fn study_position(out: &mut Vec<i64>, pos: i64) {
    let site = vec::len(out);
    dword(out, pos);
    if vec::get(out, 9) != 0 { vec::set(out, site, (3 << 32) + pos); }
    return;
}

fn study_fix(out: &mut Vec<i64>, start: i64, change: i64, map: &Vec<i64>) {
    let mut i = start;
    while i < vec::len(out) {
        let marker = vec::get(out, i);
        let kind = marker >> 32;
        if kind != 0 {
            assert kind >= 1 && kind <= 3 && i + 4 <= vec::len(out);
            let arg = marker & 0xffff_ffff;
            if kind == 1 {
                let mut f = arg;
                if vec::len(map) != 0 { f = vec::get(map, f); }
                assert f > 0;
                study_reference(out, i, 3 + f);
            }
            if kind == 2 {
                let runtime = vec::get(out, 3);
                patch(out, i, runtime + arg);
            }
            if kind == 3 { set_dword(out, i, arg + change); }
            i = i + 3;
        }
        i = i + 1;
    }
    return;
}

fn study_capture(out: &mut Vec<i64>, f: i64, pieces: &mut Vec<i64>, prior: i64) {
    let start = vec::get(out, 3 + f);
    let at = vec::len(pieces);
    vec::set(pieces, f, at);
    vec::push(pieces, vec::len(out) - start);
    vec::push(pieces, vec::get(out, 5));
    let mut i = start;
    while i < vec::len(out) {
        vec::push(pieces, vec::get(out, i));
        i = i + 1;
    }
    let host = prior | vec::get(out, 5);
    vec::set(out, 5, host);
    vec::set(out, 9, 0);
    let empty = vec::new();
    study_fix(out, start, 0, &empty);
    return;
}

fn study_replay(out: &mut Vec<i64>, f: i64, pieces: &Vec<i64>, prev: i64, change: i64, map: &Vec<i64>) {
    define(out, 3 + f);
    let start = vec::len(out);
    let at = vec::get(pieces, prev);
    assert at > 0;
    let host = vec::get(out, 5) | vec::get(pieces, at + 1);
    vec::set(out, 5, host);
    let mut i = at + 2;
    let stop = i + vec::get(pieces, at);
    while i < stop {
        vec::push(out, vec::get(pieces, i));
        i = i + 1;
    }
    study_fix(out, start, change, map);
    return;
}

// Conservative guard across packages. Recompute global declarations every time.
fn study_shapes(s: &Vec<i64>, a: &Vec<i64>, old: &Vec<i64>, b: &Vec<i64>) -> bool {
    let n = vec::get(a, 3);
    if n == 0 || n != vec::get(b, 3) || vec::get(a, 7) != vec::get(b, 7)
        || vec::get(a, 2) != vec::get(b, 2) || vec::get(a, 0) != vec::get(b, 0) { return false; }
    let mut i = 16;
    while i < 16 + n {
        let m = vec::get(a, i);
        if m != vec::get(b, i) { return false; }
        let mut j = m + 1;
        let mut stop = vec::get(a, 2);
        if i + 1 < 16 + n { stop = vec::get(a, i + 1); }
        while j < stop {
            if vec::get(a, j) != vec::get(b, j) { return false; }
            j = j + 1;
        }
        i = i + 1;
    }
    i = vec::get(a, 2);
    while i < vec::get(a, 0) {
        let mut j = i;
        while j < next_record(a, i) {
            let x = vec::get(a, j);
            let y = vec::get(b, j);
            if j == i + 4 || (j >= first_field(a, i) && (j - first_field(a, i)) % 4 == 0) {
                if !same_spelling(s, x, old, y) || source_module(a, x) != source_module(b, y) { return false; }
            } else { if x != y { return false; } }
            j = j + 1;
        }
        i = j;
    }
    return true;
}

fn study_signature(a: &Vec<i64>, f: i64, b: &Vec<i64>, g: i64) -> bool {
    if vec::get(a, f + 1) != vec::get(b, g + 1) || vec::get(a, f + 3) != vec::get(b, g + 3)
        || vec::get(a, f + 4) != vec::get(b, g + 4) { return false; }
    let mut j = first_parameter(f) + 1;
    while j < next_function(a, f) {
        if vec::get(a, j) != vec::get(b, g + j - f) { return false; }
        j = j + 2;
    }
    return true;
}

fn study_lookup(s: &Vec<i64>, names: &Vec<i64>, module: i64, old: &Vec<i64>, name: i64) -> i64 {
    let mut link = vec::get(names, function_bucket(old, names, module, name));
    while link >= 0 {
        if vec::get(names, link) == module && same_spelling(s, vec::get(names, link + 1), old, name) {
            return vec::get(names, link + 2);
        }
        link = vec::get(names, link + 3);
    }
    return -1;
}

fn study_same(s: &Vec<i64>, x: i64, old: &Vec<i64>, y: i64) -> bool {
    let mut i = 0;
    while byte(s, x + i) == byte(old, y + i) {
        if byte(s, x + i) < 0 { return true; }
        i = i + 1;
    }
    return false;
}

fn study_plan(s: &Vec<i64>, a: &Vec<i64>, old: &Vec<i64>, b: &Vec<i64>, names: &Vec<i64>,
    map: &mut Vec<i64>, prior: &mut Vec<i64>) -> bool {
    if !study_shapes(s, a, old, b) { return false; }
    zero_until(map, vec::len(b));
    zero_until(prior, vec::len(a));
    let mut i = 16;
    while i < 16 + vec::get(a, 3) {
        let m = vec::get(a, i);
        if study_same(s, vec::get(a, m), old, vec::get(b, m)) { vec::set(prior, m, 1); }
        i = i + 1;
    }
    let mut g = vec::get(b, 0);
    while g < vec::len(b) {
        let m = namespace(b, g);
        let f = study_lookup(s, names, m, old, vec::get(b, g));
        if f >= 0 && study_signature(a, f, b, g) {
            vec::set(map, g, f);
            if !standard_module(m) && vec::get(prior, m) == 1 { vec::set(prior, f, g); }
        } else {
            if !standard_module(m) && (vec::get(b, g + 4) > 0 || vec::get(prior, m) == 1) { return false; }
        }
        g = next_function(b, g);
    }
    return true;
}
"""

BODIES = """
    let mut map = vec::new();
    let mut previous = vec::new();
    let ok = !capture && study_plan(s, functions, old, prior, &state, &mut map, &mut previous);
    let mut built = 0;
    let mut reused = 0;
    let mut libraries = 0;
    f = vec::get(functions, 0);
    while f < vec::len(functions) {
        if abi(functions, f) != 1 {
            let module = namespace(functions, f);
            if standard_module(module) {
                function(out, s, functions, &mut state, f);
                libraries = libraries + 1;
            } else {
                if ok && vec::get(&previous, f) != 0 {
                    let change = vec::get(functions, module) - vec::get(prior, module);
                    study_replay(out, f, fragments, vec::get(&previous, f), change, &map);
                    reused = reused + 1;
                } else {
                    let host = vec::get(out, 5);
                    if capture {
                        vec::set(out, 5, 0);
                        vec::set(out, 9, 1);
                    }
                    function(out, s, functions, &mut state, f);
                    if capture { study_capture(out, f, fragments, host); }
                    built = built + 1;
                }
            }
        }
        f = next_function(functions, f);
    }
    if !capture {
        io::print("compiled ");
        io::print(built);
        io::print(" reused ");
        io::print(reused);
        io::print(" std ");
        io::println(libraries);
    }
    return entry;
}
"""


BATCH = """fn study_source(index: i64, lock: &mut Vec<i64>) -> Vec<i64> {
    let path = driver_arg(index);
    host_lock(&path, true);
    driver_ensure_lock(&path, true, false);
    let mut entry = vec::new();
    let mut project = vec::new();
    let input = project_named_snapshot(&path, false, &mut entry, &mut project, lock);
    host_unlock();
    return input;
}

fn study_object(out: &Vec<i64>) -> Vec<u8> {
    let mut bytes = vec::new(u8);
    let mut i = image_start(out);
    while i < vec::len(out) {
        vec::push(&mut bytes, u8(vec::get(out, i)));
        i = i + 1;
    }
    return bytes;
}

fn study_publish(object: Vec<u8>, index: i64) {
    let mut inputs = vec::new(u8);
    let mut name = vec::new(u8);
    link_text(&mut name, "program.o");
    link_add(&mut inputs, &name, &object);
    let path = env::arg(index);
    let links = vec::new();
    let image = driver_link_bytes(inputs, &links, &path, emit_exe(), true);
    pkg_check(fs::create(&path, &image, true), "cannot create output");
    return;
}

fn main() {
    let kind = driver_arg(0);
    if driver_is(&kind, "load") {
        let mut at = 1;
        while at < env::count() {
            let mut state = vec::new();
            let frame = study_source(at, &mut state);
            at = at + 2;
        }
        return;
    }
    let mut lock = vec::new();
    let input = study_source(1, &mut lock);
    let mut prior = type_table();
    vec::set(&mut prior, 6, 1);
    let old = declared_source(input, &mut prior);
    if driver_is(&kind, "scan") {
        let mut step = 3;
        while step < env::count() {
            let mut state = vec::new();
            let frame = study_source(step, &mut state);
            let mut functions = type_table();
            vec::set(&mut functions, 6, 1);
            let s = declared_source(frame, &mut functions);
            step = step + 2;
        }
        return;
    }
    let mut fragments = vec::new();
    zero_until(&mut fragments, vec::len(&prior));
    if env::count() >= 3 {
        let mut cold = vec::new();
        let first = study_bodies(&mut cold, &old, &prior, false, true, &mut fragments, &old, &prior);
        end_program(&mut cold, &prior, first);
        study_publish(study_object(&cold), 2);
    }
    let mut i = 3;
    while i < env::count() {
        let mut state = vec::new();
        let frame = study_source(i, &mut state);
        assert pkg_same(&lock, pkg_all(&lock), &state, pkg_all(&state));
        let mut functions = type_table();
        vec::set(&mut functions, 6, 1);
        let s = declared_source(frame, &mut functions);
        let mut out = vec::new();
        let entry = study_bodies(&mut out, &s, &functions, false, false, &mut fragments, &old, &prior);
        end_program(&mut out, &functions, entry);
        study_publish(study_object(&out), i + 1);
        i = i + 2;
    }
    return;
}
"""

def compile_batch(original):
    trial = instrument(original)
    entry = "fn main() {\n    driver_main();\n    return;\n}"
    if entry not in original:
        raise RuntimeError("unknown driver entry")
    replacement = BATCH.replace(
        "study_bodies(&mut cold, &old, &prior, false, true, &mut fragments, &old, &prior)",
        "checked_bodies(&mut cold, &old, &prior, false)").replace(
        "study_bodies(&mut out, &s, &functions, false, false, &mut fragments, &old, &prior)",
        "checked_bodies(&mut out, &s, &functions, false)")
    for name, contents in [("full", original.replace(entry, replacement)), ("warm", trial.replace(entry, BATCH))]:
        packed = work / (name + ".xeno")
        packed.write_text(contents)
        run(compiler, "build", packed, "-o", work / ("batch-" + name))


def bench_batch(label, inputs, samples):
    import statistics
    import time
    expected = {}
    output = [work / f"{i}.exe" for i, _ in enumerate(inputs)]
    rows = {kind: [] for kind in ("full", "warm", "scan", "load")}
    for trial in range(samples + 1):
        for kind in (list(rows) if trial % 2 else list(rows)[::-1]):
            tool = work / ("batch-warm" if kind == "warm" else "batch-full")
            args = [tool, kind]
            for path, result in zip(inputs, output):
                result.unlink(missing_ok=True)
                args += [path, result]
            now = time.perf_counter()
            p = run(*args)
            elapsed = (time.perf_counter() - now) * 1000
            if trial:
                rows[kind].append(elapsed)
            if kind in ("scan", "load"):
                continue
            if not trial and kind == "warm":
                print(label, p.stdout.decode().splitlines()[:1], flush=True)
            for path, result in zip(inputs, output):
                value = hashlib.sha256(result.read_bytes()).digest()
                if value != expected.setdefault(path, value):
                    raise RuntimeError(f"output mismatch: {label} {kind} {path}")
    print(label, "n", len(inputs), {k: round(statistics.median(v), 2) for k, v in rows.items()},
          "raw", {k: [round(x, 2) for x in v] for k, v in rows.items()}, flush=True)


def timed(original, size):
    compile_batch(original)
    steps = 5
    process = work / "compiler"
    subprocess.run([compiler, "bootstrap", "-o", process], check=True)
    bench_batch("cold", [process], size)
    for name in ["c/src/lib.xeno", "src/main.xeno"]:
        inputs = [process]
        for j in range(1, steps):
            root = work / (name.split("/")[0] + str(j))
            shutil.copytree(process, root)
            file = root / name
            src = f"fn study_helper() -> i64 {{ return {619 + j} / 13; }}\n".encode()
            file.write_bytes(src + file.read_bytes())
            inputs.append(root)
        bench_batch(name, inputs, size)
    for count in [4, 128, 1024, 4096]:
        middle = "".join(f"fn f{i}() -> i64 {{ return lower::base() * {i}; }}\n" for i in range(count))
        middle += "pub fn twice() -> i64 { return f2(); }"
        root = "fn main() -> i64 { return middle::twice(); }"
        inputs = [project(f"p{count}-{i}", "pub fn base() -> i64 { return " + str(i) + "; }", middle, root)
                  for i in range(steps)]
        bench_batch(f"workers-{count}", inputs, size)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("compiler", type=Path)
    parser.add_argument("--samples", type=int, default=0, help="time paired self-hosted builds")
    args = parser.parse_args()
    compiler = args.compiler.resolve(strict=True)
    if args.samples < 0:
        parser.error("sample count must be nonnegative")
    with tempfile.TemporaryDirectory(dir=os.environ.get("TMPDIR")) as directory:
        work = Path(directory).resolve()
        packed = work / "pack.xeno"
        reference = work / "ref"
        study = work / "trial"
        os.environ["XENO_CACHE_DIR"] = str(work / "cache")
        os.environ["XDG_CACHE_HOME"] = str(work / "xdg")
        subprocess.run([compiler, "pack", "--driver", "-o", packed], check=True)
        run(compiler, "build", packed, "-o", reference)
        original = packed.read_text()
        packed.write_text(instrument(original))
        run(compiler, "build", packed, "-o", study)
        suite()
        if args.samples > 0:
            timed(original, args.samples)
