#!/bin/bash
# Tries the Windows program with Wine on an invisible screen, with invented accounts.
#
# tools/wine.sh <program.exe> <output folder> [settings as JSON] < steps
#
# Steps are lines of Bash with these commands, positions belong to the window of 1000 x 620:
#   click <x> <y> [mouse button] [seconds to wait]
#   key <name for xdotool>
#   shot <name>              saves a picture in the output folder
#
# Example: printf 'click 100 281\nshot settings\n' | tools/wine.sh <program.exe> target/wine '{"interface":"Modern"}'
#
# Needs wine64, xvfb, xdotool and imagemagick. The Wine folder is target/wineprefix, another one with WINEPREFIX.
if [ -z "$CLEAN" ]; then
    # Some variables of cloud sessions make the server of Wine crash.
    exec env -i CLEAN=1 HOME="$HOME" PATH="$PATH" WINEPREFIX="$WINEPREFIX" "$0" "$@"
fi
root=$(cd "$(dirname "$0")/.." && pwd)
program=$(realpath "${1:?the program}")
output=${2:?an output folder}
settings=${3:-'{}'}
mkdir -p "$output" "$root/target"
cd "$output" || exit 1

export WINEPREFIX=${WINEPREFIX:-$root/target/wineprefix} WINEDEBUG=-all WINEDLLOVERRIDES="mscoree,mshtml="
export RUST_BACKTRACE=1
data=$(mktemp -d)
python3 "$root/tools/demo.py" "$data" 1000 620 "$settings" || exit 1

exec 3< <(Xvfb -displayfd 1 -screen 0 1280x800x24 2> /dev/null & echo "pid $!"; wait)
while read -r word rest <&3; do
    if [ "$word" = pid ]; then screen=$rest; else export DISPLAY=:$word; fi
    [ -n "$screen" ] && [ -n "$DISPLAY" ] && break
done

finish() {
    timeout 10 wineserver -k
    kill "$screen"
    rm -rf "$data"
}
trap finish EXIT

wine explorer /desktop=ram,1280x800 "$program" --data-dir "$data" > wine.txt 2>&1 &
for _ in $(seq 150); do
    grep -qs "UI ready" "$data"/logs/*.log && ready=1 && break
    sleep 0.2
done
[ -n "$ready" ] || { echo "The program did not start, see $output/wine.txt"; exit 1; }
sleep 2

click() {
    xdotool mousemove $((140 + $1)) $((90 + $2)) click "${3:-1}"
    sleep "${4:-0.8}"
}
key() {
    xdotool key "$1"
    sleep 0.6
}
shot() {
    import -window root "$1.png"
}
source /dev/stdin

echo "== log"
grep -v "^$" "$data"/logs/*.log | tail -20
echo "== settings"
cat "$data/ui_settings.json"
echo
