"""Rebuild the compiler and require tampered ELF copies to fail extraction."""

from pathlib import Path
import runpy
import shutil
import subprocess
import sys


mode = sys.argv[1]
work = Path(sys.argv[2]).absolute()
core = runpy.run_path("scripts/bootstrap-verified-core.py")
project = work / "project"


def run(*args):
    subprocess.run([work / "driver", *args], check=True, env={
        "PATH": "/nonexistent", "TMPDIR": work, "XDG_CACHE_HOME": work,
    })


run("bootstrap", "-o", project)
if mode == "loan":
    signature = b"fn loan_action(active: i64, exclusive: i64, hold: i64) -> i64"
    policy = core["prepare"](work, "Loan", "frontend/loan.xeno", signature, 1, "LoanAction")
    core["share_loan"](project, policy)
    run("update", project, "--offline")
    subjects = [("loan", "loan_action")]
elif mode == "linker":
    entry = project / "src/main.xeno"
    subjects = [("region", "link_region_end"), ("address", "link_address")]
    source = entry.read_bytes()
    for module, (_, name) in zip(["region", "elf64/address"], subjects, strict=True):
        original = Path(f"bootstrap/linker/{module}.xeno").read_bytes()
        core["require"](source.count(original) == 1, f"expected one definition of {name}")
        source = source.replace(original, b'extern "C" ' + original.splitlines()[0] + b';\n')
    entry.write_bytes(source)
else:
    raise SystemExit("unknown adapter test")
objects = [work / f"{label}.o" for label, _ in subjects]
run("build", project, "--locked", "--offline", "--allow-ffi", "--emit", "obj", "-o", work / "xeno.o")
run("link", "--emit", "exe", "--keep-symbols", work / "xeno.o", *objects, "-o", work / "xeno")

# Check the linked file independently of the shape checks in Lean. Never
# execute a changed image. The private fixture owns all object files.
broken = work / "broken"
broken.mkdir()
for path in [work / "xeno.o", *objects]:
    shutil.copyfile(path, broken / path.name)
image = work / "xeno"
data = image.read_bytes()
base, _, local, rows = core["text_section"](image)
[file_offset] = [int(row[5], 16) for row in rows if row[1:2] == [".text"]]
_, _, obj, relocations = core["text_section"](work / "xeno.o")
for label, name in subjects:
    [rel] = [int(row[0], 16) for row in relocations if row[1:] ==
             ["R_X86_64_PLT32", f"{name}-0x0000000000000004"]]
    disp = local["main"][0] - obj["main"][0] + rel
    script = ["scripts/bootstrap-loan-adapter.py"] if mode == "loan" else [
        "scripts/bootstrap-link-adapter.py", label
    ]
    cases = [(disp, f"unexpected linked {label} target"),
             (disp + 4, "unexpected changes outside relocation"),
             (local[name][0], f"changed {label} body")]
    if mode == "linker":
        count = 1 if label == "region" else 2
        _, calls = core["check_call"](work / "xeno.o", image, name, count)
        for line in calls.splitlines()[1:]:
            site = int(line.split()[2], 16)
            cases.extend([(site + 1, f"unexpected {label} call target"),
                          (site + 8, f"changed {label} caller")])
    for pc, reason in cases:
        damaged = bytearray(data)
        damaged[file_offset + pc - base] ^= 1
        (broken / "xeno").write_bytes(damaged)
        result = subprocess.run([*script, broken], capture_output=True)
        if result.returncode != 1 or result.stderr != (reason + "\n").encode() or result.stdout:
            raise SystemExit(f"unexpected replay for {reason!r}: {result}")
