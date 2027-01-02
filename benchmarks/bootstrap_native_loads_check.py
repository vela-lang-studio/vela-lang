#!/usr/bin/env python3
"""Check native register saves, vector accesses, evaluation order and exact diagnostics."""

from hashlib import sha256
from itertools import product
from pathlib import Path
import sys
import tempfile

import bench
from bootstrap_codegen_check import execute


def build(tools, folder, name, source, *flags):
    src = folder / f"{name}.xeno"
    src.write_text(source)
    binaries = [folder / f"{name}-{i}" for i in range(2)]
    for compiler, output in zip(tools, binaries, strict=True):
        _, out, err = bench.run([compiler, "build", src, *flags, "-o", output])
        if out or err:
            raise AssertionError((name, out, err))
    return binaries


def compare(programs, data, expected):
    for program in programs:
        result = execute(program, bytes(data))
        if result != expected:
            raise AssertionError((program, data, expected, result))


def error(source, token, message, output=b"", *, last=False):
    pos = source.rindex(token) if last else source.index(token)
    return 1, output, f"error at byte {pos}: {message}\n".encode()


def vectors(tools, folder, signed, bits):
    ty = ("i" if signed else "u") + str(bits)
    low = -(1 << (bits - 1)) if signed else 0
    high = (1 << (bits - signed)) - 1
    source = f"""fn read(v:&Vec<{ty}>,i:i64)->{ty} {{return vec::get(v,i);}}
fn write(v:&mut Vec<{ty}>,i:i64,x:{ty})->{ty} {{
    vec::set(v,i,x);
    return vec::pop(v);
}}
fn main()->i64 {{
    let mut x={ty}({low});
    let mut i=io::read()-1;
    let mut op=io::read();
    if io::read()>0 {{x={ty}({high});}}
    let mut v=vec::new({ty});
    if op==0 {{return i64(vec::pop(&mut v));}}
    if op==1 {{return i64(vec::get(&v,i));}}
    if op==2 {{vec::set(&mut v,i,x);return 0;}}
    vec::push(&mut v,x);
    if op==3 {{assert vec::get(&v,i)==x;}}
    if op==4 {{assert read(&v,i)==x;}}
    if op==5 {{vec::set(&mut v,i,x);assert vec::get(&v,0)==x;}}
    if op==6 {{assert write(&mut v,i,x)==x;}}
    if op==7 {{assert vec::pop(&mut v)==x;return i64(vec::pop(&mut v));}}
    if op==8 {{x=x+{ty}(1);}}
    if op==9 {{x=x-{ty}(1);}}
    return vec::len(&v);
}}
"""
    programs = build(tools, folder, ty, source)
    traps = 0
    indices = [0, 1, 2, 255]
    for index, op, maximum in product(indices, range(10), (0, 1)):
        expected = 0, b"0\n" if op == 6 else b"1\n", b""
        if op in (0, 7):
            expected = error(source, "vec::pop(&mut v)", "cannot pop an empty vector",
                             last=op == 7)
        elif op in (1, 2) or (index != 1 and 3 <= op <= 6):
            token = {1: "vec::get(&v,i)", 2: "vec::set(&mut v,i,x)",
                     3: "vec::get(&v,i)==x", 4: "vec::get(v,i)",
                     5: "vec::set(&mut v,i,x);assert", 6: "vec::set(v,i,x)"}[op]
            expected = error(source, token, "vector index out of bounds")
        elif (op == 8 and maximum) or (op == 9 and not maximum):
            expected = error(source, ("+" if maximum else "-") + ty, "integer overflow")
        compare(programs, (index, op, maximum), expected)
        traps += expected[0]
    print(ty, len(indices) * 20, "cases,", traps, "traps")


def effects(tools, folder):
    source = """fn mark(tag:i64,n:i64)->i64 {io::write(tag);return n;}
fn alter(x:i64)->i64 ensures result==old(x)+1; {
    if x<0 {return x+1;}
    let mut a=x;
    if a==0 {return 1;}
    let mut b=2;
    let mut c=4;
    while b>0 {a=a+c; b=b-1;}
    return a-7;
}
fn main()->i64 {
    let mut a=io::read()-1;
    let mut b=io::read()-1;
    let mut c=io::read();
    let mut v=vec::new();
    vec::push(&mut v,0xFFFF_FFFF);
    vec::push(&mut v,0x1_0000_0000);
    vec::push(&mut v,0x7FFF_FFFF_FFFF_FFFF);
    let old_value=vec::get(&v,c);
    vec::set(&mut v,mark(65,a),mark(66,alter(b))+alter(c));
    return vec::get(&v,mark(67,a))+old_value;
}
"""
    programs = build(tools, folder, "effects", source)
    traps = 0
    for first, second, c in product(range(5), (0, 1, 9), range(3)):
        a, b = first - 1, second - 1
        if not 0 <= a < 3:
            expected = error(source, "vec::set", "vector index out of bounds", b"AB")
        elif c == 2:
            expected = error(source, "+old_value", "integer overflow", b"ABC")
        else:
            answer = [0xffff_ffff, 0x1_0000_0000][c] + b + c + 2
            expected = 0, f"ABC{answer}\n".encode(), b""
        compare(programs, (first, second, c), expected)
        traps += expected[0]
    print("effects", 45, "cases,", traps, "traps")


def wrapper(tools, folder):
    source = """extern "C" fn checker(a:i64,b:i64,c:i64)->i64;
fn wrapper(x:i64,y:i64,z:i64)->i64{return checker(x,y,z);}
pub extern "C" fn invoke(x:i64,y:i64,z:i64)->i64{return wrapper(x,y,z);}
"""
    old, new = build(tools, folder, "wrapper", source, "--emit", "obj", "--allow-ffi")
    if old.read_bytes() != new.read_bytes():
        raise AssertionError("the three-word C wrapper changed")
    print("wrapper", sha256(new.read_bytes()).hexdigest())


if __name__ == "__main__":
    if len(sys.argv) != 3:
        raise SystemExit("usage: bootstrap_native_loads_check.py BEFORE_COMPILER AFTER_COMPILER")
    compilers = [Path(arg).resolve(strict=True) for arg in sys.argv[1:]]
    if compilers[0].read_bytes() == compilers[1].read_bytes():
        raise SystemExit("supply distinct self-hosted compilers")
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        for sign, width in product((True, False), (8, 16, 32, 64)):
            vectors(compilers, root, sign, width)
        effects(compilers, root)
        wrapper(compilers, root)
