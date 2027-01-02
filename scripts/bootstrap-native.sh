#!/bin/sh
set -eu

cross=false
if [ "$#" -eq 1 ] && [ "$1" = --cross ]; then
    cross=true
    host_cc=${CC:-cc}
elif [ "$#" -ne 0 ]; then
    echo "usage: $0 [--cross]" >&2
    exit 2
fi

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/vela-bootstrap-native.XXXXXXXX")
work=$(CDPATH= cd -- "$work" && pwd)
trap 'rm -r -- "$work"' EXIT
trap 'exit 1' HUP INT TERM
export LC_ALL=C
if [ -n "${VELA:-}" ]; then
    cp -- "$(command -v "$VELA")" "$work/vela"
else
    (cd "$root" && cargo build --locked --bin vela --target-dir "$work/seed")
    mv "$work/seed/debug/vela" "$work/vela"
    rm -r -- "$work/seed"
fi
cd "$work"
"$root/scripts/bootstrap-native-source.py" > compiler.vela
if [ "$cross" = true ]; then
    "$root/scripts/bootstrap-native-source.py" --c > velac.vela
fi
./vela build compiler.vela -o stage1
rm -- ./vela
unset VELA CARGO_TARGET_DIR CC

# Only the compiler reads source and writes ELF. Host tools check the artifacts.
PATH=/nonexistent ./stage1 < compiler.vela > stage2
chmod +x stage2
PATH=/nonexistent ./stage2 < compiler.vela > stage3
chmod +x stage3
cmp stage2 stage3
sha256sum stage2 stage3
readelf -lW stage2 > headers
if grep -Eq '^[[:space:]]*(INTERP|DYNAMIC)[[:space:]]' headers; then
    cat headers >&2
    echo "Native compiler depends on a dynamic loader" >&2
    exit 1
fi

reject() {
    status=0
    printf '%s\n' "$2" | PATH=/nonexistent "./$1" > rejected.txt 2> rejected.err || status=$?
    if [ "$status" -ne 1 ] || ! grep '^#error byte [0-9][0-9]* ' rejected.txt | grep -Fq -- "$3"; then
        cat rejected.txt rejected.err >&2
        echo "$1 failed to reject input with $3" >&2
        exit 1
    fi
}

cat > sample.vela <<'VELA'
fn main() -> i64 {
    let mut input = vec::new();
    vec::push(&mut input, io::read());
    vec::push(&mut input, io::read());
    return decimal(input);
}
fn decimal(digits: Vec<i64>) -> i64
    ensures result >= 0;
{
    let mut i = 0;
    let mut total = 0;
    while i < vec::len(&digits)
        invariant i >= 0;
    {
        let digit = vec::get(&digits, i) - 48;
        assert digit >= 0 && digit <= 9;
        total = total * 10 + digit;
        i = i + 1;
    }
    return total;
}
VELA

printf '42\n' > expected
for compiler in stage2 stage3; do
    PATH=/nonexistent "./$compiler" < sample.vela > sample
    chmod +x sample
    printf 42 | PATH=/nonexistent ./sample > actual
    cmp expected actual
    status=0
    printf 4X | PATH=/nonexistent ./sample > actual 2> trap.err || status=$?
    test "$status" -eq 1
    test ! -s actual
    grep -q '^error at byte [0-9][0-9]*: assertion failed$' trap.err
    for example in alignment packed_frame owned_bytes; do
        PATH=/nonexistent "./$compiler" < "$root/examples/verified/$example.vela" > library
        chmod +x library
        PATH=/nonexistent ./library > actual
        cmp expected actual
    done
    reject "$compiler" 'fn main(){return}' 'expected ;'
    reject "$compiler" 'fn main()->i64{42;}' 'expected explicit return'
    reject "$compiler" 'fn main()->i64{return false;}' 'return type mismatch'
    reject "$compiler" 'fn main()->i64{if true{let x=1;}return x;}' 'unknown local'
    reject "$compiler" 'fn main(){let x=vec::new();let y=x;let z=x;return;}' 'moved vector'
    reject "$compiler" 'fn main(){let mut x=vec::new();vec::push(&mut x,vec::len(&x));return;}' 'conflicting borrow'
done

# A recompiled diagnostic must change. Rebuilding the original must restore it.
sed 's/"missing main"/"missing bootstrap entry"/' compiler.vela > changed.vela
PATH=/nonexistent ./stage3 < changed.vela > changed
chmod +x changed
reject stage3 'fn helper(){return;}' 'missing main'
reject changed 'fn helper(){return;}' 'missing bootstrap entry'
PATH=/nonexistent ./changed < compiler.vela > restored
cmp stage3 restored
echo "Native ELF fixed point, independent programs, rejections and source mutation passed"

if [ "$cross" = true ]; then
    # Rebuild the C emitter using only the native compiler, then reverse roles.
    PATH=/nonexistent ./stage2 < velac.vela > emit-c
    chmod +x emit-c
    PATH=/nonexistent ./emit-c < compiler.vela > native.c
    "$host_cc" -std=c11 -O3 -I"$root/src/native" -x c - -o via-c < native.c
    PATH=/nonexistent ./via-c < compiler.vela > cross-compiled
    cmp stage2 cross-compiled
    echo "C and direct ELF paths agree"
fi
