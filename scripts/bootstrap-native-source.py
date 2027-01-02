#!/usr/bin/env python3
"""Pack the initial Xeno compiler sources, including the selected fixed runtime."""

import argparse
import hashlib
import re
import sys
from pathlib import Path
from subprocess import check_output
from tempfile import TemporaryDirectory


def xeno_string(data):
    escapes = {"\\": "\\\\", '"': '\\"', "\t": "\\t", "\r": "\\r", "\n": "\\n", "\0": "\\0"}
    return '"' + "".join(escapes.get(c, c) for c in data.decode("utf-8")) + '"'


def paths(file):
    data = file.read_bytes().decode("utf-8").replace("\r\n", "\n")
    names = data.removesuffix("\n").split("\n")
    if not names or not all(re.fullmatch(r"[A-Za-z0-9_]+(?:/[A-Za-z0-9_]+)*(?:\.xeno)?", name) for name in names):
        raise ValueError(f"invalid source list {file}")
    return names


def emit_sources(bootstrap, target):
    selected = set()
    for entry in paths(bootstrap / "targets" / target):
        item = bootstrap / entry
        sources = [item]
        if item.name == "sources":
            sources = [item.parent / name for name in paths(item)]
        for source in sources:
            if source.suffix != ".xeno":
                raise ValueError(f"expected a Xeno source file: {source}")
            if source in selected:
                raise ValueError(f"repeated compiler entry {source}")
            selected.add(source)
            # Preserve physical CRLFs and byte positions within each file.
            print(source.read_bytes().decode("utf-8"))


def emit_libraries(root):
    libraries = paths(root / "bootstrap/libraries")
    if any(not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", name) for name in libraries):
        raise ValueError("invalid standard library name")
    print(f"fn library_count() -> i64 {{ return {len(libraries)}; }}")
    for part in ("name", "source"):
        print(f"fn library_{part}(id: i64) -> str {{")
        for index, name in enumerate(libraries, 1):
            data = name.encode() if part == "name" else (root / f"std/{name}.xeno").read_bytes()
            print(f"    if id == {index} {{ return {xeno_string(data)}; }}")
        print('    return "";\n}')


def emit_runtime(root, driver):
    assembly = (root / "src/backends/x86_64/runtime.S").read_bytes()
    with TemporaryDirectory() as work:
        (Path(work) / "runtime.S").write_bytes(assembly)
        check_output(["as", "--64", "--defsym", "XENO_BOOTSTRAP_OBJECT=1", "runtime.S", "-o", "runtime.o"], cwd=work)
        check_output(["ld", "-nostdlib", "-Ttext=0", "--entry=0", "-o", "runtime", "runtime.o"], cwd=work)
        check_output(["objcopy", "-O", "binary", "-j", ".text", "runtime", "image"], cwd=work)
        image = (Path(work) / "image").read_bytes()
        symbols = check_output(["nm", "--defined-only", "-g", "runtime"], cwd=work, text=True)

    print(f'fn runtime_image() -> str {{ return "{image.hex()}"; }}')
    bindings = []
    for line in sorted(symbols.splitlines()):
        offset, kind, name = line.split()
        if kind == "T" and not name.startswith("_"):
            bindings.append(f"fn rt_{name}() -> i64 {{ return 0x{offset}; }}\n")
    text = "".join(bindings)
    print(text, end="")
    if driver:
        print(f'fn runtime_digest() -> str {{ return "{hashlib.sha256(assembly).hexdigest()}"; }}')
        print(f'fn runtime_bindings() -> str {{ return {xeno_string(text.encode())}; }}')


def emit_models(root, target):
    data = (root / "bootstrap/models").read_bytes().decode("utf-8").replace("\r\n", "\n")
    for line in data.removesuffix("\n").split("\n"):
        match = re.fullmatch(
            r"([a-z][a-z0-9_]*) ([A-Za-z_][A-Za-z0-9_]*) ([A-Za-z0-9_]+(?:/[A-Za-z0-9_]+)*\.(?:lean|smt2|cjs))", line
        )
        if not match:
            raise ValueError("invalid model entry")
        owner, name, path = match.groups()
        if owner == target:
            contents = (root / path).read_bytes()
            print(f"fn {name}() -> str {{ return {xeno_string(contents)}; }}")


def main():
    root = Path(__file__).resolve().parents[1]
    bootstrap = root / "bootstrap"
    cli = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    target = cli.add_mutually_exclusive_group()
    target_names = sorted(item.name for item in (bootstrap / "targets").iterdir()
                          if item.is_file() and re.fullmatch("[a-z][a-z0-9_]*", item.name))
    for name in target_names:
        target.add_argument(f"--{name}", dest="target", action="store_const", const=name,
                            help=f"pack the {name} target")
    cli.set_defaults(target="native")
    args = cli.parse_args()
    sys.stdout.reconfigure(encoding="utf-8", newline="\n")
    emit_sources(bootstrap, args.target)
    emit_libraries(root)
    if args.target in ("native", "driver"):
        emit_runtime(root, args.target == "driver")
    emit_models(root, args.target)


if __name__ == "__main__":
    main()
