#!/bin/sh
# Read one source, object and proof. Run only the generated file in a new
# directory. Check the exit status, both streams, and every theorem report.
set -eu
if [ "$#" -ne 3 ] || [ "$2" = --check ]; then
    echo "usage: $0 VERIFIER OBJECT PROOF < source.xeno" >&2
    exit 2
fi
work=$(mktemp -d "${TMPDIR:-/tmp}/xeno-certificate.XXXXXXXX")
trap 'rm -r -- "$work"' EXIT
trap 'exit 1' HUP INT TERM
cat > "$work/source"
if ! "$1" "$2" "$3" < "$work/source" > "$work/Xeno.lean"; then
    cat "$work/Xeno.lean" >&2
    exit 1
fi
if (cd "$work" && ulimit -f 128 && timeout -k 1s 30s lean -DwarningAsError=true Xeno.lean) \
    </dev/null > "$work/axioms" 2> "$work/errors"; then
    if [ ! -s "$work/errors" ]; then
        if ! "$1" --check "$work/axioms" < "$work/source" > "$work/report"; then
            cat "$work/report" >&2
            exit 1
        fi
        echo "checked Lean machine code certificate"
        exit 0
    fi
elif [ "$?" -eq 124 ]; then
    echo "Lean timeout" >&2
    exit 1
fi
echo "Lean certificate rejected" >&2
cat "$work/errors" "$work/axioms" >&2
exit 1
