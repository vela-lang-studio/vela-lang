#!/bin/sh
# Exercise the self-hosted C backend through the complete package graph.
set -eu
if [ "$#" -ne 1 ]; then
    echo "usage: $0 SELF_HOSTED_XENO" >&2
    exit 2
fi
case $1 in
    /*) compiler=$1 ;;
    *) compiler=$(pwd)/$1 ;;
esac
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/xeno-cc.XXXXXXXX")
work=$(CDPATH= cd -- "$work" && pwd)
trap 'rm -r -- "$work"' EXIT
trap 'exit 1' HUP INT TERM

isolated() { env -i PATH=/nonexistent TMPDIR="$work" "$@"; }
cd "$root"
isolated "$compiler" bootstrap -o "$work/tools"
cd "$work"
build() { isolated "$1" build tools --locked --offline -o "$2"; }
emit() { isolated "$1" build tools --locked --offline --emit c -o "$2"; }
build "$compiler" first
emit "$compiler" first.c
cc=${CC:-cc}
"$cc" -std=c11 -O0 -pipe -c first.c -o result.o
"$cc" result.o -o via-c
build ./via-c second
emit ./via-c second.c
cmp first second
cmp first.c second.c
build ./second third
cmp first third
sha256sum first second third first.c second.c
echo "Self-hosted C and native rebuilds agree"
