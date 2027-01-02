#!/usr/bin/env python3
"""Rebuild Xeno with certified compiler functions and replay their linked instructions."""

import argparse
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
from typing import NamedTuple

ROOT = Path(__file__).resolve().parents[1]


class Function(NamedTuple):
    title: str
    name: str
    original: bytes
    signature: bytes
    sites: int
    source: Path
    proof: Path
    spec: bytes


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


def direct_target(code, at, address):
    require(0 <= at <= len(code) - 5 and code[at] == 0xe8, "missing direct call")
    delta = int.from_bytes(code[at + 1:at + 5], "little", signed=True)
    return address + at + 5 + delta


def check_call(caller, image, name="link_region_end", count=1):
    start, code, local, rows = text_section(caller)
    [site] = [int(row[0], 16) for row in rows
              if row[1:] == ["R_X86_64_PLT32", name + "-0x0000000000000004"]]
    require(start == 0 and 0 < site <= len(code) - 4 and code[site - 1] == 0xe8,
            "expected a direct call relocation in the compiler object")
    address, text, linked, _ = text_section(image)
    # main is in the compiler's only executable input section.
    base = linked["main"][0] - local["main"][0]
    call = base + site - 1
    target, size = linked[name]
    require(direct_target(text, call - address, address) == target,
            "linked call misses the certified function")
    calls = [f"{name} call {call:#x} -> {target:#x}, {size} bytes"]

    # Internal calls share an import adapter. Only its final call has a relocation.
    adapter = code.rfind(bytes.fromhex("55 48 89 e5 48 83 e4 f0"), 0, site)
    delta = base - address
    require(adapter >= 0 and code[site + 4:site + 6] == b"\xc9\xc3" and
            code[adapter:site] == text[delta + adapter:delta + site] and
            text[delta + site + 4:delta + site + 6] == b"\xc9\xc3",
            f"unexpected import adapter for {name}")
    disassembly = subprocess.check_output(
        ["objdump", "-dw", "--no-show-raw-insn", "-j", ".text", caller],
        env={**os.environ, "LC_ALL": "C"}, text=True
    )

    def incoming(destination, expected, label):
        sites = re.findall(rf"(?m)^\s*([0-9a-f]+):\s+callq?\s+{destination:x}\b", disassembly)
        require(len(sites) == len(set(sites)) == expected,
                f"expected {expected} calls to {name} {label}")
        offsets = [int(item, 16) for item in sites]
        for at in offsets:
            require(direct_target(code, at, 0) == destination and
                    direct_target(text, delta + at, address) == base + destination,
                    f"call misses {name} {label}")
        return offsets

    callers = incoming(adapter, count, "adapter")
    for at in callers:
        calls.append(f"{name} caller {base + at:#x} -> adapter {base + adapter:#x}")
    if name == "loan_action":
        # The private-ABI forwarding function passes three stack slots unchanged.
        [at] = callers
        prefix = bytes.fromhex("554889e56a00 488b452050 488b451850 488b451050")
        suffix = bytes.fromhex("4881c418000000 488945f8 e900000000 488b45f8 c9c3")
        start, end = at - len(prefix), at + 5 + len(suffix)
        require(start >= 0 and code[start:at] == prefix and code[at + 5:end] == suffix and
                text[delta + start:delta + end] == code[start:end],
                "unexpected loan forwarding function")
        for pos in incoming(start, 6, "forwarder"):
            calls.append(f"{name} frontend {base + pos:#x} -> forwarder {base + start:#x}")
    return size, "\n".join(calls)


def prepare(work, title, module, signature, sites, model):
    original = (ROOT / "bootstrap" / module).read_bytes()
    require(original.splitlines()[0] == signature, f"unexpected signature in {module}")
    name = signature.split(b"(")[0].split()[1].decode()
    source = work / f"{title.lower()}.xeno"
    source.write_bytes(b'pub extern "C" ' + original)
    proof = work / f"{model}.lean"
    proof.write_bytes((ROOT / "proof" / proof.name).read_bytes())
    spec = (ROOT / "proof" / f"{model}Spec.lean").read_bytes()
    if model == "LoanAction":
        borrow = (ROOT / "proof/Borrow.lean").read_bytes()
        require(borrow.startswith(b"import Std\n"), "unexpected borrow model imports")
        spec = borrow.removeprefix(b"import Std\n") + spec
    return Function(title, name, original, signature, sites, source, proof, spec)


def share_loan(project, loan):
    """All copies of the front end must share one C symbol in the replay project."""
    public = loan.signature.replace(b"loan_action(", b"decide(")
    shared = project / "loans"
    (shared / "src").mkdir(parents=True)
    (shared / "Xeno.toml").write_bytes(b'[package]\nname = "loans"\nversion = "0.1.0"\n\n[dependencies]\n')
    (shared / "src/lib.xeno").write_bytes(
        b'extern "C" ' + loan.signature + b';\npub ' + public +
        b' { return loan_action(active,exclusive,hold); }\n'
    )
    files = [project / "src/main.xeno", *sorted(project.glob("*/src/lib.xeno"))]
    installed = 0
    for path in files:
        code = path.read_bytes()
        if loan.original not in code:
            require(path.parent.parent == shared or b"loan_action(" not in code,
                    f"unexpected loan function in {path}")
            continue
        code = code.replace(loan.original, b"", 1)
        call = b"loan_action(loan, request, hold)"
        require(code.count(b"loan_action(") == 1 and call in code,
                f"unexpected loan calls in {path}")
        path.write_bytes(code.replace(call, b"loans::decide(loan, request, hold)"))
        package = path.parent.parent
        directory = "loans" if package == project else "../loans"
        with (package / "Xeno.toml").open("ab") as manifest:
            manifest.write(f'loans = {{ path = "{directory}" }}\n'.encode())
        installed += 1
    require(installed == 6, "expected six front ends using the loan policy")


def rebuild(driver, seed, work, address=False, loan=False):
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

    functions = [prepare(work, "Region", "linker/region.xeno",
                         b"fn link_region_end(limit: i64, offset: i64, size: i64) -> i64", 1, "LinkRegion")]
    if address:
        functions.append(prepare(work, "Address", "linker/elf64/address.xeno",
                                 b"fn link_address(address: i64, bss: i64) -> i64", 2, "LinkAddress"))
    if loan:
        functions.append(prepare(work, "Loan", "frontend/loan.xeno",
                                 b"fn loan_action(active: i64, exclusive: i64, hold: i64) -> i64",
                                 1, "LoanAction"))
    project = work / "default"
    plain = work / "plain"
    run(driver, "bootstrap", "-o", project)
    run(driver, "build", project, "--locked", "--offline", "-o", plain)

    def stage(compiler, out):
        project = out / "project"
        run(compiler, "bootstrap", "-o", project)
        entry = project / "src/main.xeno"
        objects = []
        for f in functions:
            if f.name == "loan_action":
                share_loan(project, f)
                run(compiler, "update", project, "--offline")
            else:
                assembled = entry.read_bytes()
                require(assembled.count(f.original) == 1, f"expected one definition of {f.name}")
                entry.write_bytes(assembled.replace(f.original, b'extern "C" ' + f.signature + b';\n'))
            obj = out / f"{f.title.lower()}.o"
            run(compiler, "build", f.source, "--emit", "certified-obj", "--proof", f.proof,
                "--lean", lean, "--emit-lean", out / f"{f.title}.lean", "-o", obj)
            objects.append(obj)
        run(compiler, "build", project, "--locked", "--offline", "--allow-ffi",
            "--emit", "obj", "-o", out / "xeno.o")
        run(compiler, "link", "--emit", "exe", "--keep-symbols",
            out / "xeno.o", *objects, "-o", out / "xeno")

    stage(plain, work)
    caller, image = work / "xeno.o", work / "xeno"
    digest = hashlib.sha256(image.read_bytes()).hexdigest()
    reports = []
    artifacts = ["xeno.o", "xeno", "project/Xeno.lock"]
    for f in functions:
        obj, witness = work / f"{f.title.lower()}.o", work / f"{f.title}.lean"
        artifacts.extend([obj.name, witness.name])
        size, calls = check_call(caller, image, f.name, f.sites)
        reports.append(calls + "\n")
        expected = {f"matched {size} linked function bytes", f"linked image sha256 {digest}"}
        verify = ["verify", f.source, "--object", obj, "--linked", image, "--proof", f.proof]
        for tool, label in [(plain, "Plain"), (seed, "Seed")]:
            if tool is None:
                continue
            replay = work / (("" if f.title == "Region" else f.title) + label + ".lean")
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
    for name in artifacts:
        require((work / name).read_bytes() == (rebuilt / name).read_bytes(),
                f"rebuilt {name} differs")
    print("".join(reports), end="")
    print("rebuilt compiler, objects and proof match")
    for f in functions:
        spec = work / f"{f.title}Spec.lean"
        spec.write_bytes((work / f"{f.title}.lean").read_bytes() + f.spec)
        print(f"{spec.name} prepared for separate replay")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("driver", type=Path, help="existing Xeno bootstrap driver")
    parser.add_argument("--seed", type=Path, help="independent Rust seed for a second replay")
    parser.add_argument("--address", action="store_true",
                        help="also certify BSS address resolution and check both calls")
    parser.add_argument("--loan", action="store_true",
                        help="also certify the loan decision across all front ends")
    parser.add_argument("-o", type=Path, required=True, help="new directory for retained evidence")
    args = parser.parse_args()
    rebuild(args.driver.absolute(), args.seed and args.seed.absolute(), args.o.absolute(), args.address, args.loan)
