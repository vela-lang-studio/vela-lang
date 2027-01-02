#!/usr/bin/env python3
"""Emit the linked loan call bytes as data for a separate Lean replay."""

import argparse
from pathlib import Path
import runpy


read_adapter = runpy.run_path(str(Path(__file__).with_name("adapter-bytes.py")))["read_adapter"]


def extract(root):
    position, adapter, dest, second, third, incoming, unchanged = read_adapter(
        root, "loan", "loan_action", 69
    )
    [call] = incoming(adapter, 1)
    forward = call - 21
    sites = [unchanged(at - 44, 57, "changed loan caller") for at in incoming(forward, 6)]
    entry, first = unchanged(forward, 48, "unexpected changes outside relocation")
    return entry, position + adapter, dest, first, second, third, sites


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
