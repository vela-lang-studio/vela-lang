#!/bin/sh
# Keep the candidate private until the independent replay accepts its bytes.
set -eu
if [ "$#" -ne 2 ]; then
    echo "usage: $0 VERIFIER PROOF < source.xeno > object.o" >&2
    exit 2
fi
work=$(mktemp -d "${TMPDIR:-/tmp}/xeno-certified-object.XXXXXXXX")
trap 'rm -r -- "$work"' EXIT
trap 'exit 1' HUP INT TERM
cat > "$work/source"
if ! "$1" --object < "$work/source" > "$work/candidate.o"; then
    cat "$work/candidate.o" >&2
    exit 1
fi
if ! "$(dirname "$0")/check.sh" "$1" "$work/candidate.o" "$2" \
    < "$work/source" > "$work/report"; then
    cat "$work/report" >&2
    exit 1
fi
cat "$work/candidate.o"
