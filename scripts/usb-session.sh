#! /bin/sh

log() {
	echo "usb-session: $(date "+%Y-%m-%d %H:%M:%S") $*"
}

# Runs a step, then logs its name and exit status.
step() {
	name=$1
	shift
	"$@"
	status=$?
	log "$name: status $status"
	return "$status"
}

# Run from RAM after Plato has closed its files and exited.
STATUS_FIFO=/tmp/nickel-hardware-status
if ! [ -p "$STATUS_FIFO" ]; then
	log "no hardware status FIFO at $STATUS_FIFO"
	exit 1
fi
exec 3<>"$STATUS_FIFO"

if ! grep -q ' /mnt/onboard ' /proc/mounts; then
	log "/mnt/onboard is not mounted"
	exit 3
fi
if ! step enable ./usb-enable.sh; then
	if ! grep -q ' /mnt/onboard ' /proc/mounts; then
		step recover ./usb-disable.sh --recover || exit 3
	fi
	exit 1
fi

while IFS= read -r event <&3; do
	case "$event" in
		"usb plug remove"|"usb ac remove")
			log "event: $event"
			step disable ./usb-disable.sh || exit 3
			exit 0
			;;
	esac
done

# Stop the export before remounting if the event stream fails.
log "hardware status stream ended"
step disable ./usb-disable.sh || exit 3
exit 1
