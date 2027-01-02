#!/bin/sh
# Keep the candidate private until the independent replay accepts its bytes.
set -eu
if [ "$#" -ne 2 ] && { [ "$#" -ne 3 ] || [ "$2" != --auto ]; }; then
    echo "usage: $0 CERTIFICATE (PROOF | --auto SMT) < source.xeno > new.o" >&2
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
if [ "$#" -eq 3 ]; then
    set -- "$1" --auto "$3" "$work/candidate.o"
else
    set -- "$1" "$work/candidate.o" "$2"
fi
if ! "$(dirname "$0")/check.sh" "$@" < "$work/source" > "$work/report"; then
    cat "$work/report" >&2
    exit 1
fi
cat "$work/candidate.o"
