#!/usr/bin/env python3
"""Compare native integer results and exact trap diagnostics before and after a change."""
from itertools import product
from pathlib import Path
import re
import subprocess
import sys
import tempfile

import bench


def cases(ty, values):
    choices = "\n".join(f"    if n=={i} {{return {ty}({v});}}" for i, v in enumerate(values))
    tests = "\n".join(f"        if a{op}b {{code=code+{1 << i};}}"
                      for i, op in enumerate(("==", "!=", "<", ">", "<=", ">=")))
    return f"""fn pick(n:i64)->{ty} {{
{choices}
    return {ty}(0);
}}
fn main()->i64 {{
    let a=pick(io::read());
    let b=pick(io::read());
    let op=io::read();
    if op==0 {{
        let mut code=0;
{tests}
        if a>=b && a!=b || a<b && b!=a {{code=code+64;}}
        return code;
    }}
    if op==1 {{return i64(a+b);}}
    if op==2 {{return i64(a-b);}}
    if op==3 {{return i64(a*b);}}
    if op==4 {{return i64((a^b)&(a|b));}}
    if op==5 {{return i64(a/b);}}
    if op==6 {{return i64(a%b);}}
    if op==7 {{return i64(a+(b-a));}}
    if op==8 {{return i64(a*(b^a));}}
    return i64((a|b)-(a&b));
}}
"""


def execute(exe, data):
    result = subprocess.run([exe], input=data, capture_output=True, timeout=5)
    return result.returncode, result.stdout, result.stderr


def check(compilers, root, signed, width):
    ty = ("i" if signed else "u") + str(width)
    values = [0, 1, 2, 7, 1 << (width - 2), (1 << (width - signed)) - 1]
    if signed:
        values.extend([-1, -2, -(1 << (width - 1))])
    else:
        values.extend([1 << (width - 1), (1 << (width - 1)) + 1, (1 << width) - 2])
    src = root / f"{ty}.xeno"
    src.write_text(cases(ty, values))
    programs = [root / f"{ty}-{i}" for i in range(2)]
    for compiler, exe in zip(compilers, programs, strict=True):
        _, out, err = bench.run([compiler, "build", src, "-o", exe])
        if out or err:
            raise AssertionError((ty, out, err))
    traps = 0
    for (i, a), (j, b), op in product(enumerate(values), enumerate(values), range(10)):
        data = bytes([i, j, op])
        before, after = (execute(exe, data) for exe in programs)
        if before != after:
            raise AssertionError((ty, data, before, after))
        code, output, error = after
        if op == 0:
            bits = (a == b, a != b, a < b, a > b, a <= b, a >= b, a != b)
            expected = sum(1 << k for k, bit in enumerate(bits) if bit)
            if after != (0, f"{expected}\n".encode(), b""):
                raise AssertionError((ty, data, after, expected))
        if code == 1:
            if output or not re.fullmatch(rb"error at byte \d+: (integer overflow|division by zero)\n", error):
                raise AssertionError((ty, data, after))
            traps += 1
        elif code != 0 or error or not re.fullmatch(rb"-?\d+\n", output):
            raise AssertionError((ty, data, after))
    print(ty, len(values) ** 2 * 10, "cases,", traps, "traps")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        raise SystemExit("usage: bootstrap_codegen_check.py BEFORE_COMPILER AFTER_COMPILER")
    tools = [Path(arg).resolve(strict=True) for arg in sys.argv[1:]]
    if tools[0].read_bytes() == tools[1].read_bytes():
        raise SystemExit("supply distinct self-hosted compilers")
    with tempfile.TemporaryDirectory() as folder:
        for sign, bits in product((True, False), (8, 16, 32, 64)):
            check(tools, Path(folder), sign, bits)
