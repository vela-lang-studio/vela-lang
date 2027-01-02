#!/usr/bin/env python3
"""Check C arithmetic, including failing operations and their source positions."""
from itertools import product
import os
from pathlib import Path
import shutil
import sys
import tempfile

import bench
from bootstrap_codegen_check import execute


LIMIT = 1 << 62
MIN, MAX = -(1 << 63), (1 << 63) - 1
VALUES = [MIN, MIN + 1, -LIMIT - 1, -LIMIT, -LIMIT + 1, -17, -1, 0, 1, 17,
          LIMIT - 1, LIMIT, LIMIT + 1, MAX - 1, MAX]
OPERANDS = [MIN, -1, 0, 1, 2, 3, LIMIT - 1, LIMIT, LIMIT + 1, MAX]
OFFSETS = [-LIMIT - 1, -LIMIT, -1, 1, LIMIT - 1, LIMIT]


def expected(x, op, d, arithmetic, offset, reverse, first, second):
    if op != "&" and d == 0:
        return 1, b"", f"xeno: byte {first}: division by zero\n".encode()
    if op != "&" and x == MIN and d == -1:
        return 1, b"", f"xeno: byte {first}: integer overflow\n".encode()
    if op == "&":
        value = x & d
    else:
        q = abs(x) // abs(d)
        if (x < 0) != (d < 0):
            q = -q
        value = q if op == "/" else x - q * d
    a, b = (offset, value) if reverse else (value, offset)
    result = a + b if arithmetic == "+" else a - b
    if not MIN <= result <= MAX:
        return 1, b"", f"xeno: byte {second}: integer overflow\n".encode()
    return 0, f"{result}\n".encode(), b""


def source(offset):
    text = "fn pick(i:i64)->i64 {\n"
    for i, value in enumerate(VALUES):
        text += f"if i=={i} {{return {value};}}\n"
    text += "return 0;}\nfn main()->i64 {let x=pick(io::read());let n=io::read();\n"
    rows = []
    for op, d, arithmetic, reverse in product("/%&", OPERANDS, "+-", (False, True)):
        left, right = f"(x {op} {d})", str(offset)
        if reverse:
            left, right = right, left
        text += f"if n=={len(rows)} {{return "
        expression = f"{left} {arithmetic} {right}"
        first = len(text) + expression.index(f" {op} ") + 1
        second = len(text) + len(left) + 1
        rows.append((op, d, arithmetic, offset, reverse, first, second))
        text += expression + ";}\n"
    return text + "return 0;}\n", rows


def check(compilers, folder, offset):
    text, rows = source(offset)
    path = folder / "main.xeno"
    path.write_text(text)
    tools = []
    for compiler, cc in product(compilers, ("gcc", "clang")):
        exe = folder / f"program-{len(tools)}"
        _, out, err = bench.run([compiler, "build", path, "--release", "--cc", shutil.which(cc),
                                 "-o", exe])
        if out or err:
            raise ValueError((compiler, cc, out, err))
        tools.append(exe)
    traps = 0
    for (i, x), (j, row) in product(enumerate(VALUES), enumerate(rows)):
        answer = expected(x, *row)
        traps += answer[0]
        for exe in tools:
            result = execute(exe, bytes([i, j]))
            if result != answer:
                raise AssertionError((exe, x, row, result, answer))
    print(offset, len(VALUES) * len(rows), "inputs,", traps, "traps per executable", flush=True)


if __name__ == "__main__":
    if len(sys.argv) != 3:
        raise SystemExit("usage: bootstrap_bounded_check.py BEFORE_COMPILER AFTER_COMPILER")
    compilers = [Path(name).resolve(strict=True) for name in sys.argv[1:]]
    if compilers[0].read_bytes() == compilers[1].read_bytes():
        raise SystemExit("supply distinct compilers")
    os.environ.pop("XENO_CACHE_DIR", None)
    for number in OFFSETS:
        with tempfile.TemporaryDirectory() as temp:
            check(compilers, Path(temp), number)
