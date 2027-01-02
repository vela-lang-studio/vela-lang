#!/bin/sh
# Read one source, object and proof. Run only the generated file in a new
# directory. Check the exit status, both streams, and every theorem report.
set -eu
if [ "$#" -eq 4 ] && [ "$2" = --auto ]; then
    success="checked SMT total correctness and Lean translation"
elif [ "$#" -eq 3 ] && [ "$2" != --translate ] && [ "$2" != --check ] && [ "$2" != --auto ]; then
    success="checked Lean machine code certificate"
else
    echo "usage: $0 CERTIFICATE (OBJECT PROOF | --auto SMT OBJECT) < source.xeno" >&2
    exit 2
fi
work=$(mktemp -d "${TMPDIR:-/tmp}/xeno-certificate.XXXXXXXX")
trap 'rm -r -- "$work"' EXIT
trap 'exit 1' HUP INT TERM
cat > "$work/source"
certificate=$1
shift
if [ "$#" -eq 3 ]; then
    if ! "$(dirname "$0")/../check.sh" "$2" --total < "$work/source" > "$work/smt"; then
        cat "$work/smt" >&2
        exit 1
    fi
    set -- --translate "$3"
fi
if ! "$certificate" "$@" < "$work/source" > "$work/Xeno.lean"; then
    cat "$work/Xeno.lean" >&2
    exit 1
fi
if [ ! -s "$work/Xeno.lean" ]; then
    echo "missing Lean theorem" >&2
    exit 1
fi
if (cd "$work" && ulimit -f 128 && timeout -k 1s 30s lean -DwarningAsError=true Xeno.lean) \
    </dev/null > "$work/axioms" 2> "$work/errors"; then
    if [ ! -s "$work/errors" ]; then
        if ! "$certificate" --check "$work/axioms" < "$work/source" > "$work/report"; then
            cat "$work/report" >&2
            exit 1
        fi
        if [ ! -s "$work/report" ]; then
            echo "missing Lean verification summary" >&2
            exit 1
        fi
        echo "$success"
        exit 0
    fi
elif [ "$?" -eq 124 ]; then
    echo "Lean timeout" >&2
    exit 1
fi
echo "Lean certificate rejected" >&2
cat "$work/errors" "$work/axioms" >&2
exit 1
