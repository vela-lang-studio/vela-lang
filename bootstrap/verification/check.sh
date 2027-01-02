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
if ! count=$(grep -Fxc '(check-sat)' "$work/query"); then
    echo "missing SMT obligations" >&2
    exit 1
fi
solve_query() {
    if ! z3 -in -smt2 -t:5000 -T:30 < "$1" > "$2" 2> "$work/errors" ||
        [ -s "$work/errors" ]; then
        echo "z3 failed" >&2
        cat "$work/errors" "$2" >&2
        exit 1
    fi
}
solve_query "$work/query" "$work/answers"
if ! "$verifier" "$@" --check "$work/answers" < "$work/source" > "$work/result" 2> "$work/diagnostic"; then
    # Replay the prefix only to explain an existing failure. Older tools
    # without the optional inspection operation retain their diagnostic.
    if "$verifier" "$@" --inspect "$work/answers" < "$work/source" > "$work/retry" 2>/dev/null &&
        grep -q '^(' "$work/retry"; then
        solve_query "$work/retry" "$work/model"
        "$verifier" "$@" --diagnose "$work/answers" "$work/model" < "$work/source" || exit 1
    else
        cat "$work/result"
        cat "$work/diagnostic" >&2
    fi
    exit 1
fi
if [ -s "$work/diagnostic" ]; then
    cat "$work/diagnostic" >&2
    exit 1
fi
IFS= read -r logic < "$work/query"
case "$logic" in
    '(set-logic QF_BV)') kind=scalar ;;
    '(set-logic QF_AUFBV)') kind=sequence ;;
    *) echo "unexpected SMT logic" >&2; exit 1 ;;
esac
suffix=
if [ "$#" -eq 1 ]; then suffix=' (total correctness)'; fi
if ! printf 'checked %s %s obligations%s\n' "$count" "$kind" "$suffix" | cmp -s - "$work/result"; then
    echo "unexpected SMT verification summary" >&2
    exit 1
fi
cat "$work/result"
