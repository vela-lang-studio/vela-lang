#!/bin/sh
# Only the first source image and reference inputs use the host packer.
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/xeno-driver.XXXXXXXX")
work=$(CDPATH= cd -- "$work" && pwd)
trap 'rm -r -- "$work"' EXIT
trap 'exit 1' HUP INT TERM
if [ -n "${XENO:-}" ]; then
    cp -- "$(command -v "$XENO")" "$work/seed"
else
    (cd "$root" && cargo build --locked --bin xeno --target-dir "$work/tools")
    mv -- "$work/tools/debug/xeno" "$work/seed"
    rm -r -- "$work/tools"
fi
cd "$root"
isolated() { env -i PATH=/nonexistent "$@"; }
scripts/bootstrap-native-source.py --driver > "$work/driver.xeno"
"$work/seed" build "$work/driver.xeno" -o "$work/stage1"
rm -- "$work/seed"
for n in 1 2 3; do
    isolated "$work/stage$n" pack --driver -o "$work/source$n.xeno"
    cmp "$work/driver.xeno" "$work/source$n.xeno"
    isolated "$work/stage$n" build "$work/source$n.xeno" -o "$work/stage$((n+1))"
done
cmp "$work/stage2" "$work/stage3"
cmp "$work/stage3" "$work/stage4"
sha256sum "$work"/stage[234]
driver() { isolated "$work/stage2" "$@"; }
mkdir "$work/products"
for manifest in bootstrap/targets/*; do
    target=${manifest##*/}
    if [ "$target" = driver ]; then continue; fi
    output="$work/products/$target"
    driver pack "--$target" -o "$output.xeno"
    scripts/bootstrap-native-source.py "--$target" > "$work/reference"
    cmp "$work/reference" "$output.xeno"
    driver build "$output.xeno" -o "$output"
done
isolated "$work/products/native" < examples/count.xeno > "$work/count"
chmod +x "$work/count"
test "$(isolated "$work/count")" = 42
cp -R examples/offline "$work/demo"
mv "$work/demo/Xeno.lock" "$work/reference.lock"
driver lock "$work/demo" --offline
cmp "$work/reference.lock" "$work/demo/Xeno.lock"
driver check "$work/demo" --locked
driver build "$work/demo" --locked -o "$work/app"
test "$(isolated "$work/app")" = 42
bootstrap/verification/check.sh "$work/products/verify" --total < examples/verified/termination.xeno
echo 'Repacked driver fixed point, compiler targets, offline build and termination checks passed'
