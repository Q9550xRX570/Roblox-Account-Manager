#!/bin/bash
# Takes pictures of the windows without a screen, with invented accounts.
#
# tools/pictures.sh <output folder> [scale] [part]...
#
# Parts are the ones of examples/screens.rs, `modern` and `modern_dialogs` have the modern interface. They run at the
# same time, each has its own folder below the output folder. Compare two runs with tools/compare.py.
set -e
cd "$(dirname "$0")/.."
output=${1:?an output folder}
scale=${2:-1}
parts=("${@:3}")
[ ${#parts[@]} -gt 0 ] || parts=(accounts dialogs pages general roblox themes misc developer modern modern_dialogs)

cargo build --quiet --locked --example screens
running=()
for part in "${parts[@]}"; do
    rm -rf "$output/$part"
    mkdir -p "$output/$part"
    (
        data=$(mktemp -d)
        trap 'rm -rf "$data"' EXIT
        # The clicks in the example are made for this size of the classic window.
        python3 tools/demo.py "$data" 760 520
        exec > "$output/$part/output.txt" 2>&1
        timeout 110 target/debug/examples/screens "$output/$part" "$data" "$scale" "$part"
    ) &
    running+=($!)
done
failed=0
for index in "${!parts[@]}"; do
    part=${parts[$index]}
    if wait "${running[$index]}"; then
        echo "$part: $(find "$output/$part" -name '*.png' | wc -l) pictures"
    else
        echo "$part failed, see $output/$part/output.txt"
        failed=1
    fi
done
exit $failed
