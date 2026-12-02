#! /bin/sh

# De-activate the touch screen.
echo 1 > /sys/power/state-extended

# Prevent the following error on the last line:
# *write error: Operation not permitted*.
sleep 2

# Synchronize the file system.
sync

# Suspend to RAM.
if ! echo mem > /sys/power/state; then
	# The driver that refused shows in the kernel log (on MediaTek, often hwtcon).
	echo "suspend.sh: the kernel refused to suspend; dmesg:"
	dmesg | tail -n 20
fi
