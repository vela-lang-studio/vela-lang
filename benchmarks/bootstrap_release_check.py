#!/usr/bin/env python3
"""Check literal and variable division in optimized programs against Python integers."""
from itertools import product
import os
from pathlib import Path
import shutil
import sys
import tempfile

import bench
from bootstrap_codegen_check import execute


def expected(a, b, op, minimum, position, cast):
    if b == 0:
        reason = "division by zero"
    elif a == minimum and b == -1:
        reason = "integer overflow"
    else:
        q = abs(a) // abs(b)
        if (a < 0) != (b < 0):
            q = -q
        result = q if op == "/" else a - q * b
        if result < 1 << 63:
            return 0, f"{result}\n".encode(), b""
        position = cast
        reason = "integer overflow"
    return 1, b"", f"xeno: byte {position}: {reason}\n".encode()


def source(ty, values):
    def literal(n):
        return str(n) if ty == "i64" else f"{ty}({n})"

    text = f"fn pick(n:i64)->{ty} {{\n"
    for i, n in enumerate(values):
        text += f"if n=={i} {{return {literal(n)};}}\n"
    text += f"return {literal(0)};\n}}\n"
    text += "fn main()->i64 {let x=pick(io::read());let y=pick(io::read());let op=io::read();\n"
    positions = {}
    for i, operand in enumerate(["y", *map(literal, values)]):
        for k, op in enumerate("/%"):
            selector = i * 2 + k
            text += f"if op=={selector} {{return "
            cast = len(text)
            text += "i64(x "
            positions[selector] = (len(text), cast)
            text += f"{op} {operand});}}\n"
    return text + "return 0;}\n", positions


def check(compilers, root, signed, width):
    ty = ("i" if signed else "u") + str(width)
    top = 1 << (width - 1)
    values = [0, 1, 2, 7, top // 2, (top if signed else 2 * top) - 1]
    values += [-1, -2, -top] if signed else [top, top + 1, 2 * top - 2]
    text, positions = source(ty, values)
    path = root / (ty + ".xeno")
    path.write_text(text)
    tools = []
    for compiler, cc in product(compilers, ("gcc", "clang")):
        exe = root / f"{ty}-{len(tools)}"
        _, out, err = bench.run([compiler, "build", path, "--release", "--cc", shutil.which(cc),
                                 "-o", exe])
        if out or err:
            raise ValueError((ty, compiler, cc, out, err))
        tools.append(exe)
    count = traps = 0
    for (i, a), (j, b), k, fixed in product(enumerate(values), enumerate(values), range(2), (0, 1)):
        selector = 2 * (j + 1) * fixed + k
        answer = expected(a, b, "/%"[k], -top if signed else 0, *positions[selector])
        for exe in tools:
            result = execute(exe, bytes([i, j, selector]))
            if result != answer:
                raise AssertionError((exe, a, b, selector, result, answer))
        traps += answer[0]
        count += 1
    print(ty, count, "inputs,", traps, "traps per executable")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        raise SystemExit("usage: bootstrap_release_check.py BEFORE_COMPILER AFTER_COMPILER")
    compilers = [Path(path).resolve(strict=True) for path in sys.argv[1:]]
    if compilers[0].read_bytes() == compilers[1].read_bytes():
        raise SystemExit("supply distinct compilers")
    os.environ.pop("XENO_CACHE_DIR", None)
    with tempfile.TemporaryDirectory() as folder:
        for signed, width in product((True, False), (8, 16, 32, 64)):
            check(compilers, Path(folder), signed, width)
