#!/usr/bin/env python3
"""Rebuild Xeno with a certified range check and replay its linked instructions."""

import argparse
import hashlib
import os
from pathlib import Path
import shutil
import subprocess

ROOT = Path(__file__).resolve().parents[1]
NAME = "link_region_end"


def require(ok, message):
    if not ok:
        raise SystemExit(message)


def text_section(path):
    """Read the compiler's .text placement and global symbols independently."""
    report = subprocess.check_output(
        ["objdump", "-w", "-h", "-t", "-r", "-j", ".text", path],
        env={**os.environ, "LC_ALL": "C"}, text=True
    )
    rows = [line.split() for line in report.splitlines()]
    [section] = [row for row in rows if row[1:2] == [".text"]]
    size, address, offset = (int(section[i], 16) for i in (2, 3, 5))
    text = path.read_bytes()[offset:offset + size]
    require(len(text) == size, f"truncated .text in {path}")
    symbols = {}
    for row in rows:
        if row[1:4] == ["g", "F", ".text"]:
            require(row[5] not in symbols, f"repeated symbol in {path}")
            symbols[row[5]] = (int(row[0], 16), int(row[4], 16))
    return address, text, symbols, rows


def check_call(caller, image):
    start, code, local, rows = text_section(caller)
    [site] = [int(row[0], 16) for row in rows
              if row[1:] == ["R_X86_64_PLT32", NAME + "-0x0000000000000004"]]
    require(start == 0 and 0 < site <= len(code) - 4 and code[site - 1] == 0xe8,
            "expected a direct call relocation in the compiler object")
    address, text, linked, _ = text_section(image)
    # main is in the compiler's only executable input section.
    base = linked["main"][0] - local["main"][0]
    call = base + site - 1
    at = call - address
    target, size = linked[NAME]
    require(0 <= at <= len(text) - 5 and text[at] == 0xe8,
            "missing direct call in the linked compiler")
    delta = int.from_bytes(text[at + 1:at + 5], "little", signed=True)
    require(call + 5 + delta == target, "linked call misses the certified function")
    return size, f"{NAME} call {call:#x} -> {target:#x}, {size} bytes"


def rebuild(driver, seed, work):
    lean = shutil.which("lean")
    require(lean, "missing Lean")
    lean = Path(lean).absolute()
    work.mkdir(mode=0o700)
    env = {"PATH": "/nonexistent", "TMPDIR": work, "XDG_CACHE_HOME": work,
           "LEAN_NUM_THREADS": "1"}

    def run(tool, *args):
        result = subprocess.run([tool, *args], cwd=ROOT, env=env, text=True, stdout=subprocess.PIPE)
        require(result.returncode == 0, f"{tool} {args[0]} failed\n{result.stdout}")
        return result.stdout

    original = (ROOT / "bootstrap/linker/region.xeno").read_bytes()
    signature = original.splitlines()[0]
    require(signature == b"fn link_region_end(limit: i64, offset: i64, size: i64) -> i64",
            "unexpected range check signature")
    source = work / "region.xeno"
    source.write_bytes(b'pub extern "C" ' + original)
    proof = work / "LinkRegion.lean"
    proof.write_bytes((ROOT / "proof/LinkRegion.lean").read_bytes())
    spec = (ROOT / "proof/LinkRegionSpec.lean").read_bytes()
    project = work / "default"
    plain = work / "plain"
    run(driver, "bootstrap", "-o", project)
    run(driver, "build", project, "--locked", "--offline", "-o", plain)

    def stage(compiler, out):
        project = out / "project"
        run(compiler, "bootstrap", "-o", project)
        entry = project / "src/main.xeno"
        assembled = entry.read_bytes()
        require(assembled.count(original) == 1, "expected exactly one range check in the driver")
        entry.write_bytes(assembled.replace(original, b'extern "C" ' + signature + b';\n'))
        run(compiler, "build", source, "--emit", "certified-obj", "--proof", proof,
            "--lean", lean, "--emit-lean", out / "Region.lean", "-o", out / "region.o")
        run(compiler, "build", project, "--locked", "--offline", "--allow-ffi",
            "--emit", "obj", "-o", out / "xeno.o")
        run(compiler, "link", "--emit", "exe", "--keep-symbols",
            out / "xeno.o", out / "region.o", "-o", out / "xeno")

    stage(plain, work)
    caller, image = work / "xeno.o", work / "xeno"
    obj, witness = work / "region.o", work / "Region.lean"
    size, call = check_call(caller, image)
    digest = hashlib.sha256(image.read_bytes()).hexdigest()
    expected = {f"matched {size} linked function bytes", f"linked image sha256 {digest}"}
    verify = ["verify", source, "--object", obj, "--linked", image, "--proof", proof]
    reports = []
    for tool, label in [(plain, "Plain"), (seed, "Seed")]:
        if tool is None:
            continue
        replay = work / (label + ".lean")
        args = [*verify, "--emit-lean", replay]
        if label == "Plain":
            report = run(tool, *args, "--lean", lean)
        else:
            report = subprocess.check_output([tool, *args], cwd=ROOT,
                                             env={**env, "PATH": str(lean.parent)}, text=True)
        require(expected.issubset(report.splitlines()), f"missing linked evidence from {tool}")
        require(replay.read_bytes() == witness.read_bytes(), f"proof differs for {tool}")
        reports.append(f"{tool}\n{report}")

    rebuilt = work / "rebuilt"
    rebuilt.mkdir(mode=0o700)
    stage(image, rebuilt)
    for name in ("xeno.o", "region.o", "Region.lean", "xeno"):
        require((work / name).read_bytes() == (rebuilt / name).read_bytes(),
                f"rebuilt {name} differs")
    (work / "RegionSpec.lean").write_bytes(witness.read_bytes() + spec)
    print(call)
    print("".join(reports), end="")
    print("rebuilt compiler, objects and proof match")
    print("RegionSpec.lean prepared for separate replay")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("driver", type=Path, help="existing Xeno bootstrap driver")
    parser.add_argument("--seed", type=Path, help="independent Rust seed for a second replay")
    parser.add_argument("-o", type=Path, required=True, help="new directory for retained evidence")
    args = parser.parse_args()
    rebuild(args.driver.absolute(), args.seed and args.seed.absolute(), args.o.absolute())
