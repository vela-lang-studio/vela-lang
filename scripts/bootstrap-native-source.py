#!/usr/bin/env python3
"""Pack Xeno library sources and, for native output, the fixed runtime."""

import argparse
import sys
from pathlib import Path
from subprocess import check_output
from tempfile import TemporaryDirectory


# Preserve all UTF-8 bytes, including CRLF, for the compiler's source positions.
def xeno_string(data):
    escapes = {"\\": "\\\\", '"': '\\"', "\t": "\\t", "\r": "\\r", "\n": "\\n", "\0": "\\0"}
    return '"' + "".join(escapes.get(c, c) for c in data.decode("utf-8")) + '"'


cli = argparse.ArgumentParser(description=__doc__)
target = cli.add_mutually_exclusive_group()
target.add_argument("--driver", action="store_true", help="pack the self-hosted offline project driver")
target.add_argument("--c", action="store_true", help="pack the C emitter without assembling runtime code")
args = cli.parse_args()
sys.stdout.reconfigure(encoding="utf-8", newline="\n")
root = Path(__file__).resolve().parents[1]
source = (root / "bootstrap/xenoc.xeno").read_text(encoding="utf-8")
if not args.c:
    source, _ = source.split("\n// C11 backend\n")
    source += "\n" + (root / "bootstrap/x86_64.xeno").read_text(encoding="utf-8")

# The order defines the logical source ranges after the user's input file.
libraries = ("math", "mem", "bytes")
print(source)
parts = ("project", "checksum", "driver") if args.driver else ("stream",)
for part in parts:
    print((root / f"bootstrap/{part}.xeno").read_text(encoding="utf-8"))
print(f"fn library_count() -> i64 {{ return {len(libraries)}; }}")
for part in ("name", "source"):
    print(f"fn library_{part}(id: i64) -> str {{")
    for index, name in enumerate(libraries, 1):
        text = name.encode() if part == "name" else (root / f"std/{name}.xeno").read_bytes()
        print(f"    if id == {index} {{ return {xeno_string(text)}; }}")
    print('    return "";\n}')
if args.c:
    sys.exit(0)

with TemporaryDirectory() as work:
    check_output(["as", "--64", root / "src/backends/x86_64/runtime.S", "-o", "runtime.o"], cwd=work)
    check_output(["ld", "-nostdlib", "-Ttext=0", "--entry=0", "-o", "runtime", "runtime.o"], cwd=work)
    check_output(["objcopy", "-O", "binary", "-j", ".text", "runtime", "image"], cwd=work)
    image = (Path(work) / "image").read_bytes()
    symbols = check_output(["nm", "--defined-only", "-g", "runtime"], cwd=work, text=True)

print(f'fn runtime_image() -> str {{ return "{image.hex()}"; }}')
for line in sorted(symbols.splitlines()):
    offset, kind, name = line.split()
    if kind == "T" and not name.startswith("_"):
        print(f"fn rt_{name}() -> i64 {{ return 0x{offset}; }}")
