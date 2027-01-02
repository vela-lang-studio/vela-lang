"""Locate an imported stub, its callers and its linked definition for independent replay."""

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


def read_adapter(root, label, name, offset):
    caller = root / "xeno.o"
    start, code, local, rows = text_section(caller)
    base, text, linked, _ = text_section(root / "xeno")
    obj, policy, symbols, _ = text_section(root / f"{label}.o")
    position = linked["main"][0] - local["main"][0]
    require(start == obj == 0 and position >= base, "unexpected text placement")

    # Use disassembled call sites. An E8 in an immediate is not an instruction.
    sites = [int(row[0], 16) - 1 for row in rows if row[1:] ==
             ["R_X86_64_PLT32", f"{name}-0x0000000000000004"]]
    require(len(sites) == 1, f"expected one {label} import")
    adapter = sites[0] - offset
    assembly = subprocess.check_output(
        ["objdump", "-dw", "--no-show-raw-insn", "-j", ".text", caller],
        env={**os.environ, "LC_ALL": "C"}, text=True
    )

    def incoming(destination, count):
        matches = re.findall(rf"(?m)^\s*([0-9a-f]+):\s+callq?\s+{destination:x}\b", assembly)
        require(len(matches) == len(set(matches)) == count, f"unexpected {label} call count")
        for site in matches:
            at = int(site, 16)
            require(core["direct_target"](code, at, 0) == destination and
                    core["direct_target"](text, position - base + at, base) == position + destination,
                    f"unexpected {label} call target")
        return [int(m, 16) for m in matches]

    def unchanged(first, size, reason):
        window = fragment(text, position - base + first, size)
        require(window == fragment(code, first, size), reason)
        return position + first, window

    bridge = fragment(text, position - base + adapter, offset + 7)
    before = fragment(code, adapter, offset + 7)
    require(bridge[:offset + 1] == before[:offset + 1] and bridge[offset + 5:] == before[offset + 5:],
            "unexpected changes outside relocation")
    destination, length = linked[name]
    at, size = symbols[name]
    require(core["direct_target"](bridge, offset, position + adapter) == destination,
            f"unexpected linked {label} target")
    leaf = fragment(text, destination - base, length)
    require(length == size and leaf == fragment(policy, at, size), f"changed {label} body")
    return position, adapter, destination, bridge, leaf, incoming, unchanged
