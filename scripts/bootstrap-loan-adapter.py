#!/usr/bin/env python3
"""Emit the linked loan call bytes as data for a separate Lean replay."""

import argparse
import os
from pathlib import Path
import re
import runpy
import subprocess


core = runpy.run_path(str(Path(__file__).with_name("bootstrap-verified-core.py")))
require = core["require"]
text_section = core["text_section"]


def fragment(text, at, size):
    require(0 <= at <= len(text) - size, "missing code fragment")
    return text[at:at + size]


def extract(root):
    caller = root / "xeno.o"
    start, code, local, rows = text_section(caller)
    base, text, linked, _ = text_section(root / "xeno")
    obj, policy, symbols, _ = text_section(root / "loan.o")
    position = linked["main"][0] - local["main"][0]
    require(start == obj == 0 and position >= base, "unexpected text placement")

    # Use disassembled call sites. An E8 in an immediate is not an instruction.
    sites = [int(row[0], 16) - 1 for row in rows if row[1:] ==
             ["R_X86_64_PLT32", "loan_action-0x0000000000000004"]]
    require(len(sites) == 1, "expected one loan import")
    adapter = sites[0] - 69
    assembly = subprocess.check_output(
        ["objdump", "-dw", "--no-show-raw-insn", "-j", ".text", caller],
        env={**os.environ, "LC_ALL": "C"}, text=True
    )

    def incoming(destination, count):
        matches = re.findall(rf"(?m)^\s*([0-9a-f]+):\s+callq?\s+{destination:x}\b", assembly)
        require(len(matches) == len(set(matches)) == count, "unexpected loan call count")
        for site in matches:
            at = int(site, 16)
            require(core["direct_target"](code, at, 0) == destination and
                    core["direct_target"](text, position - base + at, base) == position + destination,
                    "unexpected loan call target")
        return [int(m, 16) for m in matches]

    [call] = incoming(adapter, 1)
    forward = call - 21
    sites = []
    for at in incoming(forward, 6):
        first = at - 44
        window = fragment(text, position - base + first, 57)
        require(window == fragment(code, first, 57), "changed loan caller")
        sites.append((position + first, window))
    first = fragment(text, position - base + forward, 48)
    second = fragment(text, position - base + adapter, 76)
    before = fragment(code, adapter, 76)
    require(first == fragment(code, forward, 48) and
            second[:70] == before[:70] and second[74:] == before[74:],
            "unexpected changes outside relocation")
    destination, length = linked["loan_action"]
    at, size = symbols["loan_action"]
    require(core["direct_target"](second, 69, position + adapter) == destination,
            "unexpected linked loan target")
    third = fragment(text, destination - base, length)
    require(length == size and third == fragment(policy, at, size), "changed loan body")
    return position + forward, position + adapter, destination, first, second, third, sites


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("replay", type=Path, help="directory containing xeno.o, loan.o and xeno")
    address, adapter, policy, first, second, third, sites = extract(parser.parse_args().replay)
    print("namespace Borrow.Adapter")
    print(f"def linked : Image := ⟨{address}, {adapter}, {policy},")
    print(f"  {list(first)},\n  {list(second)},\n  {list(third)}⟩")
    print("def sites : List Site := [")
    print(",\n".join(f"  ⟨{at}, {list(code)}⟩" for at, code in sites) + "]")
    print("end Borrow.Adapter")
