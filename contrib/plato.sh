#! /bin/sh

WORKDIR=$(cd "$(dirname "$0")" && pwd) || exit 1
cd "$WORKDIR" || exit 1

PLATO_SET_FRAMEBUFFER_DEPTH=1
PLATO_CONVERT_DICTIONARIES=1

# shellcheck disable=SC1091
[ -e config.sh ] && . config.sh

# shellcheck disable=SC2046
export $(grep -sE '^(INTERFACE|WIFI_MODULE|DBUS_SESSION_BUS_ADDRESS|NICKEL_HOME|LANG)=' /proc/"$(pidof -s nickel)"/environ)
sync
killall -TERM nickel hindenburg sickel fickel adobehost foxitpdf iink dhcpcd-dbus dhcpcd fmon > /dev/null 2>&1


if [ -e /sys/class/leds/LED ] ; then
	LEDS_INTERFACE=/sys/class/leds/LED/brightness
	STANDARD_LEDS=1
elif [ -e /sys/class/leds/GLED ] ; then
	LEDS_INTERFACE=/sys/class/leds/GLED/brightness
	STANDARD_LEDS=1
elif [ -e /sys/class/leds/bd71828-green-led ] ; then
	LEDS_INTERFACE=/sys/class/leds/bd71828-green-led/brightness
	STANDARD_LEDS=1
elif [ -e /sys/devices/platform/ntx_led/lit ] ; then
	LEDS_INTERFACE=/sys/devices/platform/ntx_led/lit
	STANDARD_LEDS=0
elif [ -e /sys/devices/platform/pmic_light.1/lit ] ; then
	LEDS_INTERFACE=/sys/devices/platform/pmic_light.1/lit
	STANDARD_LEDS=0
fi

# Turn off the LEDs
if [ "$STANDARD_LEDS" -eq 1 ] ; then
	echo 0 > "$LEDS_INTERFACE"
else
	# https://www.tablix.org/~avian/blog/archives/2013/03/blinken_kindle/
	for ch in 3 4 5; do
		echo "ch ${ch}" > "$LEDS_INTERFACE"
		echo "cur 1" > "$LEDS_INTERFACE"
		echo "dc 0" > "$LEDS_INTERFACE"
	done
fi

# Remount the SD card read-write if it's mounted read-only
grep -q ' /mnt/sd .*[ ,]ro[ ,]' /proc/mounts && mount -o remount,rw /mnt/sd

# Define environment variables used by `scripts/usb-*.sh`
KOBO_TAG=/mnt/onboard/.kobo/version
if [ -e "$KOBO_TAG" ] ; then
	SERIAL_NUMBER=$(cut -f 1 -d ',' "$KOBO_TAG")
	FIRMWARE_VERSION=$(cut -f 3 -d ',' "$KOBO_TAG")
	MODEL_NUMBER=$(cut -f 6 -d ',' "$KOBO_TAG" | sed -e 's/^[0-]*//')

	# This is a combination of the information given in `FBInk/fbink_device_id.c`
	# and `calibre/src/calibre/devices/kobo/driver.py`.
	case "$MODEL_NUMBER" in
		3[12]0)  PRODUCT_ID=0x4163 ;; # Touch A/B, Touch C
		330)     PRODUCT_ID=0x4173 ;; # Glo
		340)     PRODUCT_ID=0x4183 ;; # Mini
		350)     PRODUCT_ID=0x4193 ;; # Aura HD
		360)     PRODUCT_ID=0x4203 ;; # Aura
		370)     PRODUCT_ID=0x4213 ;; # Aura H₂O
		371)     PRODUCT_ID=0x4223 ;; # Glo HD
		372)     PRODUCT_ID=0x4224 ;; # Touch 2.0
		373|381) PRODUCT_ID=0x4225 ;; # Aura ONE, Aura ONE Limited Edition
		374)     PRODUCT_ID=0x4227 ;; # Aura H₂O Edition 2
		375)     PRODUCT_ID=0x4226 ;; # Aura Edition 2
		376)     PRODUCT_ID=0x4228 ;; # Clara HD
		377|380) PRODUCT_ID=0x4229 ;; # Forma, Forma 32GB
		384)     PRODUCT_ID=0x4232 ;; # Libra H₂O
		382)     PRODUCT_ID=0x4230 ;; # Nia
		387)     PRODUCT_ID=0x4233 ;; # Elipsa
		383)     PRODUCT_ID=0x4231 ;; # Sage
		388)     PRODUCT_ID=0x4234 ;; # Libra 2
		386)     PRODUCT_ID=0x4235 ;; # Clara 2E
		389)     PRODUCT_ID=0x4236 ;; # Elipsa 2E
		390)     PRODUCT_ID=0x4237 ;; # Libra Colour
		393)     PRODUCT_ID=0x4238 ;; # Clara Colour
		391|395) PRODUCT_ID=0x4239 ;; # Clara BW
		*)       PRODUCT_ID=0x6666 ;;
	esac

	export SERIAL_NUMBER FIRMWARE_VERSION MODEL_NUMBER PRODUCT_ID
fi

export LD_LIBRARY_PATH="libs:${LD_LIBRARY_PATH}"

[ -e info.log ] && [ "$(stat -c '%s' info.log)" -gt $((1<<18)) ] && mv info.log archive.log

./scripts/boot-report.sh >> info.log 2>&1

[ "$PLATO_CONVERT_DICTIONARIES" ] && find -L dictionaries -name '*.ifo' -exec ./convert-dictionary.sh {} \;

if [ "$PLATO_SET_FRAMEBUFFER_DEPTH" ] ; then
	case "${PRODUCT}:${MODEL_NUMBER}" in
		kraken:*|pixie:*|dragon:*|phoenix:*|dahlia:*|alyssum:*|pika:*|daylight:*|star:375|snow:374|io:388)
			ORIG_BPP=$(./bin/utils/fbdepth -g)
			;;
		*)
			unset ORIG_BPP
			;;
	esac
fi

[ "$ORIG_BPP" ] && ./bin/utils/fbdepth -q -d 8

# Keep the supervisor off the shared volume. Replacing this shell also
# releases the open launcher script before Plato can export the volume.
cd / || exit 1
exec /bin/sh -c '
WORKDIR=$1
ORIG_BPP=$2
USB_RESULT=
export PLATO_USB_SUPERVISOR=1
# Updates (docs/superpowers/specs/2026-12-03-kobo-ota-design.md). Every installed version
# switches to the next one and rolls it back: these names and the format of .update are a
# contract that can not change.
PARENT=${WORKDIR%/*}
NEW=$PARENT/reader-kobo.new
PREV=$PARENT/reader-kobo.prev
BAD=$PARENT/reader-kobo.bad
# Set by the launcher when it rolled an update back; shown by the next Plato only.
REFUSED=${PLATO_UPDATE_REFUSED:-}
unset PLATO_UPDATE_REFUSED

log() {
	echo "plato-supervisor: $(date "+%Y-%m-%d %H:%M:%S") $*" >> "$WORKDIR/info.log"
}

# "mv a b" moves a into b when b exists. On vfat a rename is not atomic: sync after each.
move() {
	[ ! -e "$2" ] && mv "$1" "$2" && sync
}

update_version() {
	sed -n "s/^version=//p" "$1" 2>/dev/null | head -n 1
}

# Plato left the next version ready in reader-kobo.new: switch to it, keeping the current one
# as reader-kobo.prev. No directory is removed: a power cut loses nothing.
switch_update() {
	[ -e "$NEW/.update" ] || return 0
	VERSION=$(update_version "$NEW/.update")
	# Cut while written: switching would leave a version no rollback covers.
	if ! grep -qx "state=pending" "$NEW/.update"; then
		log "update: not switching to $NEW: its .update is not pending"
		return 0
	fi
	if [ ! -d "$WORKDIR" ] || [ -e "$PREV" ]; then
		log "update: not switching to $VERSION: needs $WORKDIR and no $PREV"
		return 0
	fi
	# Plato writes them until it quits: copied now rather than by the installation.
	for f in Settings.toml info.log archive.log; do
		if [ -e "$WORKDIR/$f" ] && ! cp "$WORKDIR/$f" "$NEW/$f"; then
			log "update: not switching to $VERSION: cannot copy $f"
			return 0
		fi
	done
	sync
	if ! move "$WORKDIR" "$PREV"; then
		log "update: not switching to $VERSION: cannot move $WORKDIR to $PREV"
		return 0
	fi
	if ! move "$NEW" "$WORKDIR"; then
		move "$PREV" "$WORKDIR"
		log "update: not switching to $VERSION: cannot move $NEW to $WORKDIR"
		return 0
	fi
	log "update: switched to $VERSION, previous version kept in $PREV"
}

# The version on trial quit before validating itself (.update still pending): put the previous
# one back, keep the failed one as reader-kobo.bad, and refuse its version. True if done.
rollback_update() {
	grep -qx "state=pending" "$WORKDIR/.update" 2>/dev/null || return 1
	VERSION=$(update_version "$WORKDIR/.update")
	if [ ! -d "$PREV" ] || [ -e "$BAD" ]; then
		log "update: $VERSION did not start, and $PREV is missing or $BAD exists: keeping it"
		return 1
	fi
	log "update: $VERSION did not start, going back to the previous version"
	move "$WORKDIR" "$BAD" || return 1
	if ! move "$PREV" "$WORKDIR"; then
		# Without reader-kobo, neither Plato nor Nickel would start below.
		move "$BAD" "$WORKDIR"
		log "update: cannot move $PREV back, keeping $VERSION"
		return 1
	fi
	echo "$VERSION" > "$WORKDIR/.update-refused"
	sync
	REFUSED=$VERSION
	log "update: back to the previous version, $VERSION refused"
}

usb_session() {
	USB_DIR=$(mktemp -d /tmp/plato-usb.XXXXXX) || return 1
	if ! cp "$WORKDIR/scripts/usb-enable.sh" "$WORKDIR/scripts/usb-disable.sh" \
	        "$WORKDIR/scripts/usb-session.sh" "$USB_DIR/"; then
		rm -rf "$USB_DIR"
		return 1
	fi

	(cd "$USB_DIR" && ./usb-session.sh) >"$USB_DIR/session.log" 2>&1
	USB_STATUS=$?
	if [ "$USB_STATUS" -eq 3 ]; then
		logger -t plato-supervisor "USB storage could not be restored. See $USB_DIR/session.log."
		return 3
	fi
	cat "$USB_DIR/session.log" >> "$WORKDIR/info.log"
	rm -rf "$USB_DIR"
	return "$USB_STATUS"
}

while :; do
	# Clear stale requests before starting. A crash must not cause a loop.
	rm -f /tmp/plato_restart /tmp/plato_usb_share || break
	switch_update
	# A start with no exit line before it means Plato went down with the device; an uptime
	# shorter than the time since the previous line also means the device restarted.
	echo "plato-supervisor: $(date "+%Y-%m-%d %H:%M:%S") starting Plato, uptime $(cut -d " " -f 1 /proc/uptime) s" >> "$WORKDIR/info.log"
	(
		cd "$WORKDIR" || exit 1
		PLATO_USB_RESULT="$USB_RESULT" PLATO_UPDATE_REFUSED="$REFUSED" LIBC_FATAL_STDERR_=1 \
			exec ./plato >> info.log 2>&1
	)
	PLATO_STATUS=$?
	REFUSED=
	# Above 128: killed by signal (status - 128).
	echo "plato-supervisor: $(date "+%Y-%m-%d %H:%M:%S") Plato exited with status $PLATO_STATUS" >> "$WORKDIR/info.log"
	USB_RESULT=
	[ -e /tmp/reboot ] && break
	[ -e /tmp/power_off ] && break
	if [ -e /tmp/plato_usb_share ]; then
		usb_session
		case $? in
			0)
				[ ! -e /mnt/onboard/.kobo/KoboRoot.tgz ] || exec reboot
				USB_RESULT=done
				;;
			3) exit 1 ;;
			*) USB_RESULT=failed ;;
		esac
		continue
	fi
	# Whatever the exit status: a crash, a signal, or a quit before validating.
	rollback_update && continue
	[ -e /tmp/plato_restart ] || break
done

# Two failed renames can leave no reader-kobo: Nickel must start all the same. The launcher
# repairs at the next start.
for DIR in "$WORKDIR" "$PREV" "$BAD"; do
	[ -d "$DIR" ] && break
done
WORKDIR=$DIR

[ "$ORIG_BPP" ] && "$WORKDIR/bin/utils/fbdepth" -q -d "$ORIG_BPP"

if [ -e /tmp/reboot ] ; then
	reboot
elif [ -e /tmp/power_off ] ; then
	poweroff -f
else
	(cd "$WORKDIR" && exec ./nickel.sh) &
fi
' plato-supervisor "$WORKDIR" "${ORIG_BPP:-}"
