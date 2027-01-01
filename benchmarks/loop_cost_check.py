#!/usr/bin/env python3
"""Check counter, multiply, bias and accumulation traps against Python integers."""

from collections import Counter
from itertools import product
from pathlib import Path
import subprocess
import sys
import tempfile

MIN, MAX = -(1 << 63), (1 << 63) - 1


def check(vela, root, case, direction, factor, anchor, byte):
    step = 1 + case % 3
    total = [MAX - 2, MIN + 2, 0][(case // 3) % 3]
    sign, test = ("+", "<") if direction > 0 else ("-", ">")
    i = anchor if direction > 0 else anchor + 5
    end = i + 5 * direction
    source = f"""fn main()->i64 {{
        let x=io::read(); let mut s={total}; let mut i={i};
        while i{test}{end} {{s=s{sign}(i*{factor}+x);i=i{sign}{step};}}
        return s;
    }}"""
    while (i - end) * direction < 0:
        term = i * factor
        if not MIN <= term <= MAX:
            token = "*"
            break
        term += byte
        if not MIN <= term <= MAX:
            token = "+x"
            break
        total += term * direction
        if not MIN <= total <= MAX:
            token = sign + "("
            break
        i += step * direction
        if not MIN <= i <= MAX:
            token = sign + str(step) + ";"
            break
    else:
        token = None

    src, exe = root / "loop.vela", root / "app"
    src.write_text(source)
    data = b"" if byte < 0 else bytes([byte])
    build = subprocess.run([vela, "build", src, "-o", exe], capture_output=True)
    if build.returncode:
        raise AssertionError((source, build))
    interpreted = subprocess.run([vela, "run", src], capture_output=True, input=data)
    native = subprocess.run([exe], capture_output=True, input=data)
    expected = b"" if token else f"{total}\n".encode()
    error = f"error at byte {source.rindex(token)}: integer overflow\n".encode() if token else b""
    if not (native.returncode == interpreted.returncode == int(bool(token))
            and native.stdout == interpreted.stdout == expected and native.stderr == error):
        raise AssertionError((source, data, expected, error, interpreted, native))
    return token or "ok"


def main():
    if len(sys.argv) != 2:
        raise SystemExit("usage: loop_cost_check.py /path/to/vela")
    cases = product([1, -1], [*range(11), 127, 128, 2147483647, MAX],
                    [MIN, -18, 0, 17, MAX - 5], [-1, 0, 255])
    with tempfile.TemporaryDirectory() as tmp:
        results = Counter(check(sys.argv[1], Path(tmp), index, *case)
                          for index, case in enumerate(cases))
    print(sum(results.values()), "cases", dict(results))


if __name__ == "__main__":
    main()
