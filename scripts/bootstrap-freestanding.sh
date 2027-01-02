#!/bin/sh
# Check the hosted and freestanding sides of the same Xeno ABI.
set -eu
if [ "$#" -ne 1 ]; then
    echo "usage: $0 SELF_HOSTED_XENO" >&2
    exit 2
fi
case $1 in
    /*) compiler=$1 ;;
    *) compiler=$(pwd)/$1 ;;
esac
root=$(CDPATH= cd -- "$(dirname -- "$0")/../examples/ffi" && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/xeno-bare.XXXXXXXX")
work=$(CDPATH= cd -- "$work" && pwd)
trap 'rm -r -- "$work"' EXIT
trap 'exit 1' HUP INT TERM
cd "$work"
ulimit -c 0
solver=$(command -v z3)
build() { env -i PATH=/nonexistent TMPDIR="$work" "$compiler" build "$@"; }
closed() {
    nm -u "$1" > missing
    if [ -s missing ]; then cat missing >&2; exit 1; fi
}
for name in wire header; do
    build "$root/$name.xeno" --emit header -o "$name.h"
    for cc in gcc clang; do
        build "$root/$name.xeno" --total --solver "$solver" --emit freestanding \
            --cc "$(command -v "$cc")" -o "$name-$cc.o"
        closed "$name-$cc.o"
    done
done
cat > start.s <<'EOF'
.text
.globl _start
_start:
    call test_wire
    test %eax,%eax
    jne done
    call test_header
done:
    mov %eax,%edi
    mov $60,%eax
    syscall
.section .note.GNU-stack,"",@progbits
EOF
cat > trap.c <<'EOF'
#include "wire.h"
int main(void) { return v_exchange_be(NULL, 2, 0, 0); }
EOF
for caller in gcc clang; do
    for name in wire header; do
        "$caller" -std=c11 -O2 -pipe -ffreestanding -fno-stack-protector -fno-builtin \
            -I. "-Dmain=test_$name" -c "$root/$name.c" -o "$name-client.o"
    done
    for cc in gcc clang; do
        "$caller" -nostdlib -static start.s wire-client.o header-client.o \
            "wire-$cc.o" "header-$cc.o" -o client
        closed client
        readelf -l -d client > image
        if grep -Eq 'INTERP|NEEDED' image; then exit 1; fi
        ./client
        "$caller" -std=c11 -O2 -pipe trap.c "wire-$cc.o" -o trap
        python3 - <<'PY'
import signal, subprocess
result = subprocess.run(["./trap"], capture_output=True)
if result.returncode != -signal.SIGILL or result.stdout or result.stderr:
    raise SystemExit(f"expected a silent trap on a null buffer, got {result}")
PY
        echo "$cc objects, $caller client passed 26 x 65536 cases and trapped on a null buffer"
    done
done
