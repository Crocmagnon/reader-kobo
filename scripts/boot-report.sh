#! /bin/sh

# Once per boot, what the kernel kept from before it: tells a kernel crash (and which one)
# from a clean restart. Saved kernel logs are copied to crash/<date>/ in the current directory,
# their last lines printed.

MARKER=/tmp/plato-boot-reported
[ -e "$MARKER" ] && exit 0
touch "$MARKER"

echo "boot: $(date "+%Y-%m-%d %H:%M:%S") uptime $(cut -d " " -f 1 /proc/uptime) s"
echo "boot: cmdline: $(cat /proc/cmdline)"
dmesg | grep -i -E "boot.?reason|reboot|wdt|watchdog|pstore|ramoops" | head -n 10 | sed "s/^/boot: dmesg: /"

PSTORE=/sys/fs/pstore
if [ -d "$PSTORE" ] && [ -z "$(ls -A "$PSTORE")" ] && grep -q pstore /proc/filesystems; then
	mount -t pstore pstore "$PSTORE" 2>/dev/null
fi

DEST=crash/$(date +%Y%m%d-%H%M%S)
found=
for log in "$PSTORE"/* /proc/last_kmsg; do
	[ -f "$log" ] || continue
	mkdir -p "$DEST"
	copy="$DEST/$(basename "$log")"
	# Files in /proc report a size of 0: copy, then check.
	if cat "$log" > "$copy" 2>/dev/null && [ -s "$copy" ]; then
		found=1
		echo "boot: saved kernel log $log -> $copy, last lines:"
		tail -n 30 "$copy" | sed "s/^/boot:   /"
	else
		rm -f "$copy"
	fi
done
rmdir "$DEST" 2>/dev/null
[ "$found" ] || echo "boot: no saved kernel log (pstore, last_kmsg)"
