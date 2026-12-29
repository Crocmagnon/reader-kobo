#! /bin/sh
# Restarts reader-kobo on the e-reader over ssh, as the main menu's "Restart" does (doc/SSH.md).
[ $# -eq 1 ] || { echo "usage: $0 <ip>" >&2; exit 2; }
# The remote command: it runs under busybox, nothing to install on the e-reader.
# shellcheck disable=SC2016
REMOTE='
fail() { echo "FAILED: $*" >&2; exit 1; }
OLD=$(pidof plato) || fail "reader-kobo is not running: nothing was done"
case $OLD in *" "*) fail "several plato processes ($OLD): try again" ;; esac
CAUGHT=$(sed -n "s/^SigCgt:[[:space:]]*//p" "/proc/$OLD/status")
[ -n "$CAUGHT" ] || fail "cannot read the signals that plato catches: nothing was done"
# The mask is 64 bits, ash may only do 32: the low digits are enough. 0x200 is SIGUSR1 (10).
LOW=${CAUGHT#"${CAUGHT%????}"}
[ $((0x$LOW & 0x200)) -ne 0 ] ||
	fail "this reader-kobo would be killed without saving: tap \"Quit\" > \"Restart\" in the main menu instead"
kill -USR1 "$OLD" || fail "cannot signal plato"
i=0
while [ $i -lt "${WAIT:-60}" ]; do
	sleep 1
	i=$((i + 1))
	[ ! -d "/proc/$OLD" ] || continue
	NEW=$(pidof plato) && { echo "restarted: reader-kobo is running again"; exit 0; }
done
[ ! -d "/proc/$OLD" ] || fail "reader-kobo has not quit after ${WAIT:-60} s: read info.log"
fail "reader-kobo quit and has not started again after ${WAIT:-60} s: read info.log"
'
# A Wi-Fi that drops would otherwise leave ssh waiting.
ssh -o ConnectTimeout=10 -o ServerAliveInterval=5 -o ServerAliveCountMax=3 "root@$1" "$REMOTE"
STATUS=$?
# 255: ssh itself failed.
[ $STATUS -ne 255 ] || echo "FAILED: no SSH connection to $1, or lost: check the Wi-Fi. reader-kobo may have restarted: read info.log" >&2
exit $STATUS
