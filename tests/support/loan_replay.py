"""Build and check the six front ends calling an independently certified loan.o."""

from pathlib import Path
import runpy
import shutil
import subprocess
import sys


work = Path(sys.argv[1]).absolute()
core = runpy.run_path("scripts/bootstrap-verified-core.py")
signature = b"fn loan_action(active: i64, exclusive: i64, hold: i64) -> i64"
policy = core["prepare"](work, "Loan", "frontend/loan.xeno", signature, 1, "LoanAction")
project = work / "project"


def run(*args):
    subprocess.run([work / "driver", *args], check=True, env={
        "PATH": "/nonexistent", "TMPDIR": work, "XDG_CACHE_HOME": work,
    })


run("bootstrap", "-o", project)
core["share_loan"](project, policy)
run("update", project, "--offline")
run("build", project, "--locked", "--offline", "--allow-ffi", "--emit", "obj", "-o", work / "xeno.o")
run("link", "--emit", "exe", "--keep-symbols", work / "xeno.o", work / "loan.o", "-o", work / "xeno")

# Check the linked file independently of the shape checks in Lean. Never
# execute a changed image. The private fixture owns both object files.
broken = work / "broken"
broken.mkdir()
for name in ["loan.o", "xeno.o"]:
    shutil.copyfile(work / name, broken / name)
image = work / "xeno"
data = image.read_bytes()
base, _, local, rows = core["text_section"](image)
[file_offset] = [int(row[5], 16) for row in rows if row[1:2] == [".text"]]
_, _, obj, relocations = core["text_section"](work / "xeno.o")
[rel] = [int(row[0], 16) for row in relocations if row[1:] ==
         ["R_X86_64_PLT32", "loan_action-0x0000000000000004"]]
disp = local["main"][0] - obj["main"][0] + rel
for pc, reason in [(disp, b"unexpected linked loan target"),
                   (disp + 4, b"unexpected changes outside relocation"),
                   (local["loan_action"][0], b"changed loan body")]:
    damaged = bytearray(data)
    damaged[file_offset + pc - base] ^= 1
    (broken / "xeno").write_bytes(damaged)
    result = subprocess.run(["scripts/bootstrap-loan-adapter.py", broken], capture_output=True)
    if result.returncode != 1 or result.stderr != reason + b"\n" or result.stdout:
        raise SystemExit(f"unexpected replay for {reason!r}: {result}")
