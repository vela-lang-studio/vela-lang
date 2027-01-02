#!/bin/sh
# Rebuild a complete project from versioned inputs on every generation.
set -eu
output=
if [ "$#" -ne 0 ]; then
    if [ "$#" -ne 2 ] || [ "$1" != -o ] || [ -z "$2" ]; then
        echo "usage: $0 [-o NEW_EXECUTABLE]" >&2
        exit 2
    fi
    case $2 in
        /*) output=$2 ;;
        *) output=$(pwd)/$2 ;;
    esac
fi
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/xeno-tools.XXXXXXXX")
work=$(CDPATH= cd -- "$work" && pwd)
trap 'rm -r -- "$work"' EXIT
trap 'exit 1' HUP INT TERM
node=$(command -v node)
solver=$(command -v z3)
lean=$(command -v lean)
if [ -n "${XENO:-}" ]; then
    cp -- "$(command -v "$XENO")" "$work/seed"
else
    (cd "$root" && cargo build --locked --bin xeno --target-dir "$work/cargo")
    mv -- "$work/cargo/debug/xeno" "$work/seed"
    rm -r -- "$work/cargo"
fi

cd "$root"
isolated() { env -i PATH=/nonexistent TMPDIR="$work" LEAN_NUM_THREADS=1 "$@"; }
scripts/bootstrap-native-source.py --driver > "$work/first.xeno"
"$work/seed" build "$work/first.xeno" -o "$work/driver1"
rm -- "$work/seed"
isolated "$work/driver1" pack --driver -o "$work/second.xeno"
cmp "$work/first.xeno" "$work/second.xeno"
isolated "$work/driver1" build "$work/second.xeno" -o "$work/driver2"
rm -- "$work/driver1" "$work/first.xeno" "$work/second.xeno"

compiler="$work/driver2"
for n in 1 2 3; do
    dir="$work/sources$n"
    isolated "$compiler" bootstrap -o "$dir"
    if [ "$n" != 1 ]; then diff -r "$work/sources1" "$dir"; fi
    isolated "$compiler" build "$dir" --locked --offline -o "$work/stage$n"
    compiler="$work/stage$n"
done
cmp "$work/stage1" "$work/stage2"
cmp "$work/stage2" "$work/stage3"
sha256sum "$work"/stage[123]
xeno() { isolated "$compiler" "$@"; }
xeno tree "$dir" --locked
xeno build "$dir" --locked --emit obj -o "$work/compiler.o"
xeno link --emit exe "$work/compiler.o" -o "$work/relinked"
cmp "$work/relinked" "$compiler"

cp -R examples/offline "$work/demo"
xeno check "$work/demo" --offline --locked
mkdir "$work/demo/tests"
printf '%s\n' 'fn main()->i64 ensures result==14; {return units::base();}' > "$work/demo/tests/a.xeno"
printf '%s\n' 'fn main()->i64 ensures result==28; {return scale::twice();}' > "$work/demo/tests/b.xeno"
printf '14\n28\n' > "$work/expected"
run_tests() {
    xeno test "$work/demo" --locked --offline --total --solver "$solver" "$@" > "$work/actual" 2> "$work/report" \
        || { cat "$work/report" "$work/actual" >&2; exit 1; }
    cmp "$work/expected" "$work/actual"
    grep -q '^2 passed$' "$work/report"
}
run_tests
run_tests --native
run_tests --jit --node "$node"
test "$(xeno run "$work/demo" --locked)" = 42
test "$(xeno run "$work/demo" --locked --jit --node "$node")" = 42
xeno build "$work/demo" --locked --total --solver "$solver" -o "$work/application"
test "$(isolated "$work/application")" = 42
xeno build "$work/demo" --locked --emit wasm -o "$work/demo.wasm"
test "$(isolated "$node" --liftoff-only scripts/wasm.cjs "$work/demo.wasm")" = 42
xeno verify examples/verified/write_range.xeno --total --solver "$solver" --emit-smt "$work/proof.smt2"
test -s "$work/proof.smt2"
xeno build proof/examples/successor.xeno --emit certified-obj --proof proof/examples/successor.lean \
    --lean "$lean" --emit-lean "$work/hand.lean" -o "$work/checked.o"
xeno verify proof/examples/successor.xeno --object "$work/checked.o" --solver "$solver" \
    --lean "$lean" --emit-lean "$work/auto.lean"
grep -q 'Certified subject text' "$work/hand.lean"
grep -q 'Preserves subject text' "$work/auto.lean"
printf '%s\n' 'fn main()->i64 ensures result == 0; {return 42;}' > "$work/wrong.xeno"
if xeno build "$work/wrong.xeno" --verified --solver "$solver" -o "$work/bad" > "$work/rejected" 2>&1; then
    echo "false contract was accepted" >&2
    exit 1
fi
test ! -e "$work/bad"
grep -q counterexample "$work/rejected"

if [ -n "$output" ]; then
    xeno build "$dir" --locked -o "$output"
    cmp "$compiler" "$output"
    echo "Built $output"
fi
echo "Multi-package rebuild, relink, execution and proof checks passed"
