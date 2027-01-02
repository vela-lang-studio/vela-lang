#!/usr/bin/env python3
"""Emit the linked linker call bytes for a separate Lean replay."""

import argparse
from pathlib import Path
import runpy


read_adapter = runpy.run_path(str(Path(__file__).with_name("adapter-bytes.py")))["read_adapter"]
inputs = {"region": ("link_region_end", 69, 1), "address": ("link_address", 54, 2)}


def emit(root, label):
    name, offset, count = inputs[label]
    position, adapter, dest, bridge, leaf, incoming, unchanged = read_adapter(root, label, name, offset)
    sites = [unchanged(at, 13, f"changed {label} caller") for at in incoming(adapter, count)]
    print("namespace Xeno.LinkCall")
    print(f"def linked : Image := ⟨{position + adapter}, {dest},")
    print(f"  {list(bridge)},\n  {list(leaf)}⟩")
    print("def sites : List Site := [")
    print(",\n".join(f"  ⟨{at}, {list(code)}⟩" for at, code in sites) + "]")
    print("end Xeno.LinkCall")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("function", choices=inputs)
    parser.add_argument("replay", type=Path, help="directory containing xeno.o, leaf object and xeno")
    args = parser.parse_args()
    emit(args.replay, args.function)
