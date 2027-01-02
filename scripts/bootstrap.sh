#!/bin/sh
set -eu

# Build only the first compiler with the Rust seed.
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/vela-bootstrap.XXXXXXXX")
work=$(CDPATH= cd -- "$work" && pwd)
trap 'rm -r -- "$work"' EXIT
trap 'exit 1' HUP INT TERM
CC=$(realpath -- "$(command -v "${CC:-cc}")")
export CC
if [ -n "${VELA:-}" ]; then
    cp -- "$(command -v "$VELA")" "$work/vela"
else
    (cd "$root" && cargo build --locked --bin vela --target-dir "$work/seed")
    mv "$work/seed/debug/vela" "$work/vela"
    rm -r -- "$work/seed"
fi

cd "$work"
"$root/scripts/bootstrap-native-source.py" --c > velac.vela
cp "$root/src/native/runtime.h" .
./vela build velac.vela --release -o stage1
rm -- ./vela
unset VELA CARGO_TARGET_DIR
export PATH=/usr/bin:/bin LC_ALL=C

# Identical stdin names avoid embedding stage-specific filenames into ELF.
compile_c() {
    "$CC" -std=c11 -O3 -I. -x c - -o "$1" < "$1.c"
}

./stage1 < velac.vela > stage2.c
compile_c stage2
./stage2 < velac.vela > stage3.c
cmp stage2.c stage3.c
compile_c stage3
cmp stage2 stage3
sha256sum stage2.c stage3.c stage2 stage3

reject() {
    status=0
    printf '%s\n' "$2" | "./$1" > rejected.c 2> rejected.err || status=$?
    if [ "$status" -ne 1 ] || ! grep '^#error byte [0-9][0-9]* ' rejected.c | grep -Fq -- "$3"; then
        cat rejected.c rejected.err >&2
        echo "$1 failed to reject input with $3" >&2
        exit 1
    fi
}

cat > sample.vela <<'SAMPLE'
fn main() {
    let mut bytes = vec::new();
    append(&mut bytes, io::read(), io::read());
    let moved = bytes;
    assert vec::len(&moved) == 2 || 1/0 == 0;
    io::print("sum=");
    io::println(vec::get(&moved, 0) * 10 + vec::get(&moved, 1));
    return;
}
fn append(xs: &mut Vec<i64>, a: i64, b: i64) {
    vec::push(xs, a);
    vec::push(xs, b);
    return;
}
SAMPLE
printf 'sum=42\n' > expected
printf '42\n' > number
for compiler in stage2 stage3; do
    "./$compiler" < sample.vela > sample.c
    compile_c sample
    printf '\004\002' | ./sample > actual
    cmp expected actual
    for example in alignment packed_frame owned_bytes; do
        PATH=/nonexistent "./$compiler" < "$root/examples/verified/$example.vela" > library.c
        compile_c library
        PATH=/nonexistent ./library > actual
        cmp number actual
    done
    reject "$compiler" 'fn main(){return}' 'expected ;'
    reject "$compiler" 'fn main()->i64{return false;}' 'return type mismatch'
    reject "$compiler" 'fn main(){let x=vec::new();let y=x;let z=x;return;}' 'moved vector'
    reject "$compiler" 'fn main(){let mut x=vec::new();vec::push(&mut x,vec::len(&x));return;}' 'conflicting borrow'
done

# Change a diagnostic and observe the changed behavior in the recompiled tool.
sed 's/"missing main"/"missing bootstrap entry"/' velac.vela > changed.vela
./stage3 < changed.vela > changed.c
compile_c changed
reject stage3 'fn helper(){return;}' 'missing main'
reject changed 'fn helper(){return;}' 'missing bootstrap entry'
echo "C and executable fixed points, independent programs and source mutation passed"
