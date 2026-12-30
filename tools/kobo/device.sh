#! /bin/sh
# The e-reader's side of drive.py, which sends it over ssh: sh -s open|clean|nickel|unwatch (doc/SSH.md).

APP=/mnt/onboard/.adds/reader-kobo
LIB=/mnt/onboard/.reader-hub
BOOK=pilot-test-book.epub
# The settings as they were before the session. They hold the reader-hub token.
SAVED=/mnt/onboard/.adds/pilot-Settings.toml
FINGERPRINT=/mnt/onboard/.adds/pilot-fingerprint

fail() { echo "FAILED: $*" >&2; exit 1; }

SUP=
LOCKED=
# The supervisor that `quit` holds runs again, and the lock goes, however the script ends.
leave() {
	[ -z "$SUP" ] || kill -CONT "$SUP"
	[ -z "$LOCKED" ] || rm -f /tmp/pilot.lock
}
trap leave EXIT
trap 'exit 1' HUP INT TERM
# With the connection lost, a message must not end the script before `leave`.
trap '' PIPE

# One open, clean or nickel at a time: losing the connection does not stop a script here. The
# link names the process that holds it; the lock of a dead one is taken over.
lock() {
	if ! ln -s $$ /tmp/pilot.lock 2>/dev/null; then
		HOLDER=$(readlink /tmp/pilot.lock)
		[ -z "$HOLDER" ] || [ ! -d "/proc/$HOLDER" ] ||
			fail "another one is still running (process $HOLDER): try again later"
		rm -f /tmp/pilot.lock
		ln -s $$ /tmp/pilot.lock || fail "cannot lock"
	fi
	LOCKED=1
}

# Quits reader-kobo, which saves its settings, and holds its supervisor until `start`.
quit() {
	OLD=$(pidof plato) || fail "reader-kobo is not running"
	case $OLD in *" "*) fail "several plato processes ($OLD): try again" ;; esac
	PARENT=$(sed -n 's/^PPid:[[:space:]]*//p' "/proc/$OLD/status")
	grep -q plato-supervisor "/proc/$PARENT/cmdline" || fail "no plato-supervisor"
	# An old reader-kobo would be killed without saving (as contrib/ssh/restart.sh checks).
	CAUGHT=$(sed -n 's/^SigCgt:[[:space:]]*//p' "/proc/$OLD/status")
	[ -n "$CAUGHT" ] || fail "cannot read the signals that plato catches"
	LOW=${CAUGHT#"${CAUGHT%????}"}
	[ $((0x$LOW & 0x200)) -ne 0 ] || fail "this reader-kobo is too old to be restarted this way"
	SUP=$PARENT
	kill -STOP "$SUP"
	kill -USR1 "$OLD"
	i=0
	while [ $i -lt 30 ]; do
		sleep 1
		i=$((i + 1))
		case $(sed -n 's/^State:[[:space:]]*\(.\).*/\1/p' "/proc/$OLD/status" 2>/dev/null) in
		Z | "") return ;;
		esac
	done
	fail "reader-kobo has not quit after 30 s"
}

start() {
	sync
	kill -CONT "$SUP"
	SUP=
	sleep 8
	pidof plato >/dev/null || fail "reader-kobo has not started again: read info.log"
}

# A top-level setting goes before the first table.
set_setting() {
	sed -i "/^$1 = /d" Settings.toml
	sed -i "1i $1 = $2" Settings.toml
}

open() {
	[ ! -e "$SAVED" ] || fail "a session was not cleaned up: run clean first"
	# The restart would switch to it: the settings written here would stay with the previous one.
	[ ! -e ../reader-kobo.new/.update ] ||
		fail "a new build is waiting: restart reader-kobo first (contrib/ssh/restart.sh)"
	quit
	# The copy exists only whole: clean puts it back over the settings.
	if ! { cp Settings.toml "$SAVED.tmp" && sync && mv "$SAVED.tmp" "$SAVED" && sync; }; then
		rm -f "${SAVED:?}.tmp"
		fail "cannot save the settings"
	fi
	cp /tmp/pilot-test-book.epub "$LIB/$BOOK" || fail "cannot copy the test book"
	set_setting auto-suspend 0.0
	# On demand, the Wi-Fi goes after 3 minutes, SSH with it: a session does not count as use.
	set_setting wifi '"always"'
	# The gyroscope must not turn the screen under the taps.
	set_setting rotation-lock '"current"'
	set_setting selected-library 0
	start
	# reader-kobo has added the book to its library.
	FP=$(grep -B14 "\"path\": \"$BOOK\"" "$LIB/.metadata.json" |
		grep -oE '^  "[0-9A-F]{16}"' | tail -n 1 | tr -d ' "')
	[ -n "$FP" ] || fail "the test book is not in the library: run clean"
	echo "$FP" > "$FINGERPRINT"
	quit
	mkdir -p "$LIB/.reading-states"
	printf '{"opened":"%s","currentPage":0,"pagesCount":100000,"finished":false,"dithered":false}' \
		"$(date '+%Y-%m-%d %H:%M:%S')" > "$LIB/.reading-states/$FP.json"
	set_setting resume-reading true
	set_setting resume-in-book true
	sed -i '/^\[last-book\]$/,/^$/d' Settings.toml
	printf '\n[last-book]\nlibrary = "%s"\npath = "%s"\n' "$LIB" "$BOOK" >> Settings.toml
	start
	echo "open: the test book is on the screen (check with a shot)"
}

clean() {
	[ -f "$SAVED" ] || fail "no saved settings: nothing to clean"
	quit
	rm -f "${LIB:?}/${BOOK:?}" "/mnt/onboard/${BOOK:?}"
	if [ -s "$FINGERPRINT" ]; then
		FP=$(cat "$FINGERPRINT")
		rm -f "${LIB:?}/.reading-states/${FP:?}.json"
	fi
	rm -f "${FINGERPRINT:?}" /tmp/pilot-turned /tmp/pilot-test-book.epub /tmp/pilot-nickel.*
	# The copy of the settings goes only once they are back.
	cp "$SAVED" Settings.toml || fail "cannot restore the settings, kept in $SAVED"
	sync
	rm -f "${SAVED:?}" "${SAVED:?}.tmp"
	start
	echo "clean: settings restored, test book removed"
}

# Waits for Nickel, reads its screen, then starts reader-kobo as NickelMenu would.
nickel() {
	rm -f /tmp/pilot-nickel.log /tmp/pilot-nickel.gz
	cat > /tmp/pilot-watch.sh <<'WATCH'
trap 'rm -f /tmp/pilot.lock' EXIT
i=0
# The steps that quit to Nickel may be long.
while [ $i -lt 600 ] && ! pidof nickel >/dev/null; do sleep 1; i=$((i + 1)); done
pidof nickel >/dev/null || { echo "no Nickel after 10 minutes: nothing done"; exit 1; }
sleep 35
F=/sys/class/graphics/fb0
echo "fb stride=$(cat $F/stride) bpp=$(cat $F/bits_per_pixel) rotate=$(cat $F/rotate)"
gzip -1 < /dev/fb0 > /tmp/pilot-nickel.gz
tr '\0' '\n' < "/proc/$(pidof -s nickel)/environ" > /tmp/pilot-nickel.env
while IFS= read -r l; do case $l in *=*) export "${l?}" ;; esac; done < /tmp/pilot-nickel.env
rm /tmp/pilot-nickel.env
cd /
# The launcher keeps this process: the lock would stay as long as reader-kobo runs.
rm -f /tmp/pilot.lock
trap - EXIT
echo "launch $(date)"
exec /bin/sh /mnt/onboard/.adds/reader-kobo-launch.sh
WATCH
	setsid sh /tmp/pilot-watch.sh > /tmp/pilot-nickel.log 2>&1 < /dev/null &
	# The watcher holds the lock until it hands over to the launcher.
	ln -sfn $! /tmp/pilot.lock
	LOCKED=
}

# The steps did not reach Nickel: stops the watcher.
unwatch() {
	HOLDER=$(readlink /tmp/pilot.lock) || return 0
	grep -q pilot-watch "/proc/$HOLDER/cmdline" 2>/dev/null || return 0
	kill "$HOLDER"
	rm -f /tmp/pilot.lock
}

cd "$APP" || fail "no reader-kobo"
case $1 in
open | clean | nickel)
	lock
	"$1"
	;;
unwatch) unwatch ;;
*) fail "usage: sh -s open|clean|nickel|unwatch" ;;
esac
