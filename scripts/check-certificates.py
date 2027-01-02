#!/usr/bin/env python3
"""Replay the certificate and compare the object with the linked C executable."""

import ast
import hashlib
import subprocess
import sys
import tempfile
from pathlib import Path


def instructions(path, name):
    result = subprocess.check_output(
        ["objdump", f"--disassemble={name}", "--insn-width=16", path], text=True
    )
    if f"<{name}>:" not in result:
        raise SystemExit(f"missing {name} symbol in {path}")
    return {
        int(line.split(":")[0], 16): bytes.fromhex(line.split("\t")[1])
        for line in result.splitlines()
        if line.count("\t") >= 2
    }


def code(path, name):
    return b"".join(instructions(path, name).values())


def verify_jump(boundaries, before, after, displacement):
    end = displacement + 4
    for text in (before, after):
        delta = int.from_bytes(text[displacement:end], "little", signed=True)
        if end + delta not in boundaries:
            raise SystemExit("branch must target an instruction in the same function")


def certify(xeno, examples, tmp, name):
    source = examples / f"{name}.xeno"
    proof = examples / f"{name}.lean"
    obj, replay = tmp / f"{name}.o", tmp / f"{name}.lean"

    subprocess.run(
        [xeno, "build", source, "--emit", "certified-obj", "-o", obj,
         "--proof", proof, "--emit-lean", replay], check=True
    )
    subprocess.run(
        [xeno, "verify", source, "--object", obj, "--proof", proof], check=True
    )
    subprocess.run(["lean", "-DwarningAsError=true", replay], check=True)
    prefix = "def text : List Nat := "
    [data] = [line[len(prefix):] for line in replay.read_text().splitlines()
              if line.startswith(prefix)]
    text = bytes(ast.literal_eval(data.removeprefix("instructionBytes")))
    return obj, text


def verify_linked(compiler, examples, tmp, cases, exe, index):
    digest = f"linked image sha256 {hashlib.sha256(exe.read_bytes()).hexdigest()}"
    for name, (obj, text) in cases.items():
        witness = tmp / f"Linked{index}_{name}.lean"
        result = subprocess.run(
            [compiler, "verify", examples / f"{name}.xeno", "--object", obj,
             "--linked", exe, "--proof", examples / f"{name}.lean", "--emit-lean", witness],
            text=True, capture_output=True
        )
        report = f"matched {len(text)} linked function bytes"
        if result.returncode or not {report, digest}.issubset(result.stdout.splitlines()):
            raise SystemExit(f"expected {report!r} for {name}: {result}")
        if witness.read_bytes() != (tmp / f"{name}.lean").read_bytes():
            raise SystemExit(f"{name}: linked witness differs from the original proof")

    obj, text = cases["successor"]
    broken = tmp / "changed-image"
    altered = bytearray(exe.read_bytes())
    if altered.count(text) != 1:
        raise SystemExit("expected one copy of the successor instructions")
    altered[altered.index(text) + len(text) // 2] ^= 1
    broken.write_bytes(altered)
    bad = tmp / "Rejected.lean"
    result = subprocess.run(
        [compiler, "verify", examples / "successor.xeno", "--object", obj,
         "--linked", broken, "--proof", examples / "successor.lean", "--emit-lean", bad],
        text=True, capture_output=True
    )
    if (result.returncode <= 0 or "function bytes differ" not in result.stdout + result.stderr
            or bad.exists() or "matched " in result.stdout or "linked image sha256 " in result.stdout):
        raise SystemExit(f"expected a rejected image without a witness: {result}")
    size = sum(len(text) for _, text in cases.values())
    print(f"{compiler}: {len(cases)} linked functions, {size} bytes, altered image rejected")


def main(xeno, tmp, other_compilers):
    examples = Path(__file__).resolve().parents[1] / "proof/examples"
    cases = {
        name: certify(xeno, examples, tmp, name)
        for name in ("successor", "maximum", "swap", "magnitude", "batch_remainder",
                     "advance_by", "quota_grant", "tail_room", "remaining", "framed_size",
                     "cap_size", "window_end", "be16", "checked_octet", "field_sum", "wide_echo")
    }
    exe = tmp / "caller"
    objects = [obj for obj, _ in cases.values()]
    subprocess.run(
        ["cc", "-std=c11", "-O2", examples / "linked.c", *objects, "-o", exe],
        check=True,
    )
    for name, (obj, text) in cases.items():
        if not text or text != code(obj, name) or text != code(exe, name):
            raise SystemExit(f"Lean, ELF object and linked {name} bytes disagree")
        print(f"{name}: all {len(text)} bytes match in Lean, object and executable")
    subprocess.run([exe], check=True)
    for index, compiler in enumerate([xeno, *other_compilers]):
        verify_linked(compiler, examples, tmp, cases, exe, index)

    source, proof = examples / "successor.xeno", examples / "successor.lean"
    obj, text = cases["successor"]

    def reject(expected, src=source, artifact=obj, term=proof):
        result = subprocess.run(
            [xeno, "verify", src, "--object", artifact, "--proof", term],
            text=True, capture_output=True
        )
        if result.returncode <= 0 or expected not in result.stderr:
            raise SystemExit(f"expected rejection containing {expected!r}: {result}")

    changed = tmp / "changed.o"
    data = bytearray(obj.read_bytes())
    data[data.index(text)] ^= 1
    changed.write_bytes(data)
    reject("certified object mismatch", artifact=changed)
    stale = tmp / "stale.xeno"
    stale.write_text(source.read_text().replace("return x + 1;", "return x;"))
    reject("certified object mismatch", src=stale)
    hole = tmp / "hole.lean"
    hole.write_text("by sorry")
    reject("Lean certificate rejected", term=hole)
    for name, sequence, offset, mask in [
        ("magnitude", "48 89 84 24 00 00 00 00", 4, 8),  # write above the local
        ("magnitude", "4d 85 db 0f 85", 4, 1),             # jnz -> jz
        ("batch_remainder", "48 89 84 24 00 00 00 00 e9", 9, 1),  # off by one on return to header
        ("advance_by", "48 89 84 24 08 00 00 00", 4, 8),  # store consumed into remaining
        ("advance_by", "48 89 84 24 00 00 00 00 e9", 4, 8),  # overwrite consumed
        # Reading after a PUSH needs +16 to see the just-updated consumed.
        ("advance_by", "48 89 84 24 08 00 00 00 48 89 f0 50 48 8b 84 24 10", 16, 0x18),
        # Both altered targets are valid instruction boundaries.
        ("quota_grant", "0f 84 4a 00 00 00", 2, 0x16),  # jump past the else arm
        ("quota_grant", "e9 12 00 00 00 48 b8", 1, 0x12),  # enter else after then
        ("tail_room", "5e 5f e8", 0, 1),  # pop rdi twice
        ("tail_room", "e8 5f 00 00 00", 1, 1),  # call the caller's RET
        ("tail_room", "41 59 41 58 59 5a", 1, 1),  # restore r8 twice
        ("tail_room", "4c 29 d8 71 02 0f 0b 49 89 c2", 1, 0x28),  # ADD in helper
        ("remaining", "e8 0a 01 00 00", 1, 3),  # point to caller RET
        ("remaining", "49 89 c2 50 48 89 f8", 6, 0x08),  # use request instead of available
        ("remaining", "48 8b 84 24 08 00 00 00", 4, 8),  # use operand instead of grant
        ("remaining", "4c 29 d8 71 02 0f 0b 41 5b", 1, 0x28),  # add after the call
        ("framed_size", "50 48 89 f0 50 48 8b 84 24", 0, 8),  # pop instead of adding padding
        ("framed_size", "48 89 84 24 00 00 00 00", 4, 8),  # write header to the padding slot
        ("framed_size", "49 0f 4e c3 48 85 c0 75 02 0f 0b 50 48 89 f8", 2, 2),  # < instead of <=
        ("framed_size", "48 8b 84 24 40 00 00 00", 4, 8),  # read padding for the second actual
        ("framed_size", "48 8b 84 24 10 00 00 00", 4, 0x18),  # read size instead of header
        ("wide_echo", "49 89 c2 0f b6 c0 50", 4, 1),  # read AX instead of AL on receipt
        ("field_sum", "48 0f be c0", 2, 1),  # sign-extend AX instead of AL
        ("field_sum", "48 63 c0", 1, 0xea),  # leave stale high bits in RAX
        ("checked_octet", "48 89 f8 0f b7 c0", 4, 1),  # check only the low byte
        ("checked_octet", "4c 39 d8 74 02", 3, 1),  # reject representable values
        ("be16", "48 89 f0 0f b6 c0", 4, 1),  # read 16 incoming bits instead of 8
        ("be16", "49 83 fb 10 72 02", 3, 0x18),  # bound the shift count by 8
        ("cap_size", "49 0f 47 c3", 2, 8),  # signed greater instead of unsigned above
        ("cap_size", "49 0f 46 c3", 2, 8),  # signed less-or-equal in the postcondition
        ("window_end", "48 b8 ff ff ff ff ff ff ff 7f", 9, 128),  # allow oversized products
        ("window_end", "49 f7 e3 5a 73 02", 3, 3),  # restore RCX instead of RDX
        ("window_end", "4c 01 d8 73 02 0f 0b 50", 3, 2),  # use OF instead of CF after ADD
        ("window_end", "4c 29 d8 73 02 0f 0b 49 89 c2", 3, 2),  # signed SUB check
    ]:
        obj, text = cases[name]
        replay = (tmp / f"{name}.lean").read_text()
        edited = bytearray(text)
        site = text.index(bytes.fromhex(sequence))
        edited[site + offset] ^= mask
        if name == "quota_grant" or sequence.startswith("e8 "):
            starts = instructions(obj, name)
            base = min(starts)
            boundaries = {address - base for address in starts}
            if site not in boundaries:
                raise SystemExit("expected a branch at this offset")
            verify_jump(boundaries, text, edited, site + offset)
        changed.write_bytes(obj.read_bytes().replace(text, edited, 1))
        reject("certified object mismatch", examples / f"{name}.xeno", changed,
               examples / f"{name}.lean")
        proof_file = tmp / "Altered.lean"
        proof_file.write_text(replay.replace(str(list(text)), str(list(edited)), 1))
        checked = subprocess.run(
            ["lean", "-DwarningAsError=true", proof_file], text=True, capture_output=True
        )
        if checked.returncode <= 0 or "rfl" not in checked.stdout:
            raise SystemExit(f"expected Lean to reject a changed instruction: {checked}")
    print("changed code, stale source, proof hole, wrong stack reads and writes, "
          "branches, CALL target, argument registers, helper and resumed caller code rejected")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        main(sys.argv[1] if len(sys.argv) > 1 else "xeno", Path(directory), sys.argv[2:])
