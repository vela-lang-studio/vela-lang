#!/usr/bin/env python3
"""Replay the certificate and compare the object with the linked C executable."""

import ast
import subprocess
import sys
import tempfile
from pathlib import Path


def code(path):
    result = subprocess.check_output(
        ["objdump", "--disassemble=successor", "--insn-width=16", path], text=True
    )
    if "<successor>:" not in result:
        raise SystemExit(f"missing successor symbol in {path}")
    return b"".join(
        bytes.fromhex(line.split("\t")[1])
        for line in result.splitlines()
        if line.count("\t") >= 2
    )


def main(vela, tmp):
    examples = Path(__file__).resolve().parents[1] / "proof/examples"
    source = examples / "successor.vela"
    proof = examples / "successor.lean"
    obj, replay, exe = tmp / "successor.o", tmp / "Replay.lean", tmp / "caller"

    subprocess.run(
        [vela, "build", source, "--emit", "certified-obj", "-o", obj,
         "--proof", proof, "--emit-lean", replay], check=True
    )
    subprocess.run(
        [vela, "verify", source, "--object", obj, "--proof", proof], check=True
    )
    subprocess.run(["lean", "-DwarningAsError=true", replay], check=True)
    subprocess.run(
        ["cc", "-std=c11", "-O2", examples / "caller.c", obj, "-o", exe], check=True
    )
    prefix = "def text : List Nat := "
    [data] = [line[len(prefix):] for line in replay.read_text().splitlines()
              if line.startswith(prefix)]
    text = bytes(ast.literal_eval(data))
    if not text or text != code(obj) or text != code(exe):
        raise SystemExit("Lean, ELF object and linked successor bytes disagree")
    subprocess.run([exe], check=True)
    print(f"successor: all {len(text)} bytes match in Lean, object and executable")

    def reject(expected, src=source, artifact=obj, term=proof):
        result = subprocess.run(
            [vela, "verify", src, "--object", artifact, "--proof", term],
            text=True, capture_output=True
        )
        if result.returncode <= 0 or expected not in result.stderr:
            raise SystemExit(f"expected rejection containing {expected!r}: {result}")

    changed = tmp / "changed.o"
    data = bytearray(obj.read_bytes())
    data[data.index(text)] ^= 1
    changed.write_bytes(data)
    reject("certified object mismatch", artifact=changed)
    stale = tmp / "stale.vela"
    stale.write_text(source.read_text().replace("return x + 1;", "return x;"))
    reject("certified object mismatch", src=stale)
    hole = tmp / "hole.lean"
    hole.write_text("by sorry")
    reject("Lean certificate rejected", term=hole)
    print("changed machine code, stale source and incomplete proof rejected")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        main(sys.argv[1] if len(sys.argv) > 1 else "vela", Path(directory))
