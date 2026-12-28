#!/bin/sh
# Start the emulator headless, as a Kobo Libra H2O (1264×1680), driven through tools/emu.
# Usage: tools/emu-start.sh [LIBRARY_DIR]   (writes Settings.toml if missing; log in target/emu.log)
# EMU_DIR: run it in that directory instead, which holds its Settings.toml, emu.pid, emu.log and
# socket, and the resources the emulator reads (fonts, icons, css…).
set -e
work=
[ -z "${EMU_DIR:-}" ] || work=$(realpath -- "$EMU_DIR")
cd "$(dirname "$0")/.."
root=$PWD
state=${work:-$root/target}
work=${work:-$root}
export PLATO_CONTROL_SOCKET="${PLATO_CONTROL_SOCKET:-$state/emu.sock}"
if [ ! -e "$work/Settings.toml" ]; then
	printf 'selected-library = 0\n[[libraries]]\nname = "Emulator"\npath = "%s"\nmode = "database"\n' \
		"$(realpath "${1:-.}")" > "$work/Settings.toml"
fi
cargo build -q -p emulator
rm -f "$PLATO_CONTROL_SOCKET" # a stale one would end the wait below at once
cd "$work"
PRODUCT="${PRODUCT:-storm}" MODEL_NUMBER="${MODEL_NUMBER:-384}" SDL_VIDEODRIVER="${SDL_VIDEODRIVER:-offscreen}" \
	nohup "$root/target/debug/plato-emulator" > "$state/emu.log" 2>&1 &
pid=$!
echo $pid > "$state/emu.pid"
while [ ! -S "$PLATO_CONTROL_SOCKET" ]; do
	kill -0 $pid 2>/dev/null || { echo "the emulator exited; see $state/emu.log" >&2; exit 1; }
	sleep 0.2
done
echo "emulator pid $pid, socket $PLATO_CONTROL_SOCKET"
