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
target.add_argument("--verify", action="store_true", help="pack the SMT verifier without a code emitter")
args = cli.parse_args()
sys.stdout.reconfigure(encoding="utf-8", newline="\n")
root = Path(__file__).resolve().parents[1]
bootstrap = root / "bootstrap"


def package(directory):
    names = (directory / "sources").read_text(encoding="utf-8").splitlines()
    return "\n".join((directory / name).read_text(encoding="utf-8") for name in names)


backend = "c" if args.c else "x86_64"
print(package(bootstrap))
print(package(bootstrap / "verification" if args.verify else bootstrap / "backends" / backend))
if args.driver:
    print(package(bootstrap / "backends/header"))
    print(package(bootstrap / "project"))
    print((bootstrap / "project/checksum.xeno").read_text(encoding="utf-8"))
    print((bootstrap / "project/lock.xeno").read_text(encoding="utf-8"))
    print(package(bootstrap / "cli"))
else:
    print((bootstrap / "cli/stream.xeno").read_text(encoding="utf-8"))

# The order defines the logical source ranges after the user's input file.
libraries = ("math", "mem", "bytes")
print(f"fn library_count() -> i64 {{ return {len(libraries)}; }}")
for part in ("name", "source"):
    print(f"fn library_{part}(id: i64) -> str {{")
    for index, name in enumerate(libraries, 1):
        text = name.encode() if part == "name" else (root / f"std/{name}.xeno").read_bytes()
        print(f"    if id == {index} {{ return {xeno_string(text)}; }}")
    print('    return "";\n}')
if args.c or args.verify:
    sys.exit(0)

with TemporaryDirectory() as work:
    check_output(["as", "--64", "--defsym", "XENO_BOOTSTRAP_OBJECT=1", root / "src/backends/x86_64/runtime.S", "-o", "runtime.o"], cwd=work)
    check_output(["ld", "-nostdlib", "-Ttext=0", "--entry=0", "-o", "runtime", "runtime.o"], cwd=work)
    check_output(["objcopy", "-O", "binary", "-j", ".text", "runtime", "image"], cwd=work)
    image = (Path(work) / "image").read_bytes()
    symbols = check_output(["nm", "--defined-only", "-g", "runtime"], cwd=work, text=True)

print(f'fn runtime_image() -> str {{ return "{image.hex()}"; }}')
for line in sorted(symbols.splitlines()):
    offset, kind, name = line.split()
    if kind == "T" and not name.startswith("_"):
        print(f"fn rt_{name}() -> i64 {{ return 0x{offset}; }}")
