#!/bin/sh
# Snapshot stdin once so generation and comparison use identical source bytes.
set -eu
if [ "$#" -ne 1 ] && { [ "$#" -ne 2 ] || [ "$2" != --total ]; }; then
    echo "usage: $0 VERIFIER [--total] < source.xeno" >&2
    exit 2
fi
verifier=$1
shift
work=$(mktemp -d "${TMPDIR:-/tmp}/xeno-verify.XXXXXXXX")
trap 'rm -r -- "$work"' EXIT
trap 'exit 1' HUP INT TERM
cat > "$work/source"
if ! "$verifier" "$@" < "$work/source" > "$work/query"; then
    cat "$work/query"
    exit 1
fi
if ! z3 -in -smt2 -t:5000 -T:30 < "$work/query" > "$work/answers" 2> "$work/errors" ||
    [ -s "$work/errors" ]; then
    echo "z3 failed" >&2
    cat "$work/errors" "$work/answers" >&2
    exit 1
fi
"$verifier" "$@" --check "$work/answers" < "$work/source"
