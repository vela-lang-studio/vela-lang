#!/bin/sh
# Rebuild the complete toolchain in both modes using a self-hosted compiler.
set -eu
if [ "$#" -ne 1 ] && { [ "$#" -ne 3 ] || [ "$2" != -o ] || [ -z "$3" ]; }; then
    echo "usage: $0 SELF_HOSTED_XENO [-o NEW_EXECUTABLE]" >&2
    exit 2
fi
absolute_path() {
    case $1 in
        /*) printf '%s\n' "$1" ;;
        *) printf '%s/%s\n' "$(pwd)" "$1" ;;
    esac
}
compiler=$(absolute_path "$1")
cc=$(command -v "${CC:-cc}")
cc=$(absolute_path "$cc")
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/xeno-release.XXXXXXXX")
work=$(CDPATH= cd -- "$work" && pwd)
trap 'rm -r -- "$work"' EXIT
trap 'exit 1' HUP INT TERM
output=$work/second
if [ "$#" -eq 3 ]; then output=$(absolute_path "$3"); fi
isolated() { env -i PATH=/nonexistent TMPDIR="$work" "$@"; }
rebuild() {
    isolated "$1" bootstrap -o "$work/src-$2"
    isolated "$1" build "$work/src-$2" --locked --offline -o "$work/$2"
    isolated "$1" build "$work/src-$2" --locked --offline --emit c -o "$work/$2.c"
}
optimize() {
    isolated "$1" build "$2" --locked --offline --release --cc "$cc" -o "$3"
}

cd "$root"
rebuild "$compiler" native
optimize "$work/native" "$work/src-native" "$work/first"
rebuild "$work/first" rebuilt
diff -r "$work/src-native" "$work/src-rebuilt"
cmp "$work/native" "$work/rebuilt"
cmp "$work/native.c" "$work/rebuilt.c"
test "$(isolated "$work/first" run examples/offline --locked --offline)" = 42
optimize "$work/first" "$work/src-rebuilt" "$output"
cmp "$work/first" "$output"
sha256sum "$work/native" "$work/native.c" "$work/first" "$output"
echo "Optimized toolchain reproduced the project, native image, C source and optimized executable"
