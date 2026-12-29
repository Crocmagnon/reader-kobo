#! /bin/sh
# Turns Kobo's ssh server on or off for reader-kobo's menu, and repairs its configuration when
# reader-kobo starts (doc/SSH.md). The last line printed is the message shown, if any; the rest only
# goes to info.log.
HERE=$(cd "$(dirname "$0")" && pwd) || exit 1
KEYS=/mnt/onboard/.adds/ssh/id.pub
KOBO=/mnt/onboard/.kobo
CONF=/etc/ssh/sshd_config
# The server keeps this directory busy for as long as it runs: not one of the books' partition,
# which USB sharing unmounts. Its libraries must not come from there either.
cd / || exit 1
unset LD_LIBRARY_PATH

# sshd-session: what newer servers name their open sessions.
running() { pidof sshd sshd-session > /dev/null; }

listener() {
	for pid in $(pidof sshd); do
		grep -q '\[listener\]' "/proc/$pid/cmdline" 2> /dev/null && echo "$pid"
	done
}

# Waits up to 5 s for "$@" to succeed.
wait_for() {
	tries=0
	until "$@"; do
		[ "$tries" -lt 5 ] || return 1
		tries=$((tries + 1))
		sleep 1
	done
}

stopped() { ! running; }
listening() { [ -n "$(listener)" ]; }

stop() {
	running || return 0
	killall sshd sshd-session 2> /dev/null
	wait_for stopped && return 0
	killall -KILL sshd sshd-session 2> /dev/null
	wait_for stopped
}

# The boot setting goes first: cut short, the server does not come back with the e-reader.
disable() {
	KEPT=
	if [ -e "$KOBO/ssh-enabled" ]; then
		mv "$KOBO/ssh-enabled" "$KOBO/ssh-disabled" || KEPT=1
	fi
	sync
	stop || { echo "ÉCHEC : sshd tourne encore. Redémarre la liseuse."; return 1; }
	[ -z "$KEPT" ] || { echo "ÉCHEC : SSH arrêté, mais il reviendra au redémarrage."; return 1; }
}

# A server that could not be set up is turned off: its configuration may be the original one,
# which lets anyone in. Nothing is printed before: if reader-kobo is gone, printing ends the script.
abort() {
	MESSAGE=$(disable) && MESSAGE="ÉCHEC : $1. SSH est désactivé."
	printf '%s\n' "$OUTPUT" "$MESSAGE"
	exit 1
}

start() {
	if ! OUTPUT=$(sh "$HERE/setup-ssh.sh" "$KEYS" 2>&1); then
		REASON=$(printf '%s\n' "$OUTPUT" | sed -n 's/^ÉCHEC : \(.*\)\. SSH n.est pas réglé\.$/\1/p')
		abort "${REASON:-réglage impossible}"
	fi
	PID=$(listener)
	if [ -n "$PID" ]; then
		# Only the server, so that open sessions survive: it reads its configuration again.
		# shellcheck disable=SC2086
		kill -HUP $PID || abort "sshd ne relit pas sa configuration"
	else
		/etc/init.d/ssh start < /dev/null > /tmp/ssh-init.log 2>&1
		cat /tmp/ssh-init.log
	fi
	wait_for listening || abort "sshd ne démarre pas"
}

# A firmware update may bring back the original configuration, which lets anyone in, while the
# server stays on. Whoever came in meanwhile is thrown out.
repair() {
	[ -e "$KOBO/ssh-enabled" ] || return 0
	# The first line setup-ssh.sh writes.
	[ "$(head -n 1 "$CONF")" != "PasswordAuthentication no" ] || return 0
	stop || abort "sshd tourne encore"
	start
	echo "SSH réparé : de nouveau par clé seulement."
}

case $1 in
	on) start && echo "SSH activé, par clé seulement." ;;
	off) disable && echo "SSH désactivé." ;;
	repair) repair ;;
	*) echo "usage: $0 on|off|repair" >&2; exit 2 ;;
esac
