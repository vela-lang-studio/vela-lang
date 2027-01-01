#!/usr/bin/env python3
"""Assemble the runtime once and print a single self-contained Vela source file."""

from pathlib import Path
from subprocess import check_output
from tempfile import TemporaryDirectory

root = Path(__file__).resolve().parents[1]
frontend, _ = (root / "bootstrap/velac.vela").read_text().split("\n// C11 backend\n")
backend = (root / "bootstrap/x86_64.vela").read_text()
with TemporaryDirectory() as work:
    check_output(["as", "--64", root / "src/fast/runtime.S", "-o", "runtime.o"], cwd=work)
    check_output(["ld", "-nostdlib", "-Ttext=0", "--entry=0", "-o", "runtime", "runtime.o"], cwd=work)
    check_output(["objcopy", "-O", "binary", "-j", ".text", "runtime", "image"], cwd=work)
    image = (Path(work) / "image").read_bytes()
    symbols = check_output(["nm", "--defined-only", "-g", "runtime"], cwd=work, text=True)

print(frontend)
print(backend)
print(f'fn runtime_image() -> str {{ return "{image.hex()}"; }}')
for line in sorted(symbols.splitlines()):
    offset, kind, name = line.split()
    if kind == "T" and not name.startswith("_"):
        print(f"fn rt_{name}() -> i64 {{ return 0x{offset}; }}")
