#! /bin/sh

MODULE_PATH=/drivers/$PLATFORM/wifi
WPA_SUPPLICANT_DRIVER=wext
POWER_TOGGLE=module

case "$WIFI_MODULE" in
	moal)
		WPA_SUPPLICANT_DRIVER=nl80211
		POWER_TOGGLE=ntx_io
		;;
	wlan_drv_gen4m)
		MODULE_PATH=/drivers/$PLATFORM/mt66xx
		WPA_SUPPLICANT_DRIVER=nl80211
		POWER_TOGGLE=wmt
		;;
esac

if [ "$POWER_TOGGLE" != wmt ]; then
	grep -q "^${WIFI_MODULE}\b" /proc/modules && exit 1
fi

SCRIPTS_DIR=$(dirname "$0")
PRE_UP_SCRIPT=$SCRIPTS_DIR/wifi-pre-up.sh
[ -e "$PRE_UP_SCRIPT" ] && $PRE_UP_SCRIPT

case "$POWER_TOGGLE" in
	wmt)
		# Started with Wi-Fi off, Nickel has not set the chip up. Done as Nickel does it:
		# wmt_loader detects the chip, then wmt_launcher loads its firmware. Powering the chip
		# before that crashes the kernel. wifi-disable.sh keeps all of it loaded and running.
		grep -q "^wmt_drv\b" /proc/modules || insmod "${MODULE_PATH}/wmt_drv.ko"
		if ! pidof wmt_launcher > /dev/null; then
			env -u LD_LIBRARY_PATH timeout 10 /usr/bin/wmt_loader > /dev/null 2>&1
			echo "wifi: $(date "+%Y-%m-%d %H:%M:%S") setting the MediaTek chip up, wmt_loader exit $?" >&2
			for MODULE in wmt_chrdev_wifi wmt_cdev_bt "$WIFI_MODULE"; do
				grep -q "^${MODULE}\b" /proc/modules || insmod "${MODULE_PATH}/${MODULE}.ko"
			done
			# It outlives Plato: started from Plato's directory, it would keep /mnt/onboard busy
			# and block USB sharing.
			(cd / && exec env -u LD_LIBRARY_PATH /usr/bin/wmt_launcher -p /lib/firmware < /dev/null > /dev/null 2>&1) &
		fi
		REM_TRIES=50
		while [ ! -e /proc/driver/wmt_dbg ] && [ "$REM_TRIES" -gt 0 ]; do
			REM_TRIES=$((REM_TRIES-1))
			sleep 0.2
		done
		if [ ! -e /proc/driver/wmt_dbg ]; then
			echo "wifi: $(date "+%Y-%m-%d %H:%M:%S") MediaTek chip not ready, left off" >&2
			exit 1
		fi
		echo 0xDB9DB9 > /proc/driver/wmt_dbg
		echo 7 9 0 > /proc/driver/wmt_dbg
		sleep 1
		echo 0xDB9DB9 > /proc/driver/wmt_dbg
		echo 7 9 1 > /proc/driver/wmt_dbg
		echo 1 > /dev/wmtWifi
		;;
	ntx_io)
		# CM_WIFI_CTRL
		ioctl -q -v 1 /dev/ntx_io 208
		;;
	module)
		insmod "$MODULE_PATH"/sdio_wifi_pwr.ko
		;;
esac

COUNTRY_CODE=$(grep "^WifiRegulatoryDomain=" "/mnt/onboard/.kobo/Kobo/Kobo eReader.conf")
if [ "$COUNTRY_CODE" ]; then
	case "$WIFI_MODULE" in
		8821cs)
			MODULE_PARAMETERS="${MODULE_PARAMETERS} rtw_country_code=${COUNTRY_CODE#*=}"
			;;
		moal)
			MODULE_PARAMETERS="${MODULE_PARAMETERS} reg_alpha2=${COUNTRY_CODE#*=}"
			;;
	esac
fi

if [ "$WIFI_MODULE" = moal ]; then
	WIFI_DEP_MODULE=mlan
	MODULE_PARAMETERS="${MODULE_PARAMETERS} mod_para=nxp/wifi_mod_para_sd8987.conf"
	if [ -e /drivers/"${PLATFORM}/${WIFI_DEP_MODULE}.ko" ]; then
		insmod /drivers/"${PLATFORM}/${WIFI_DEP_MODULE}.ko"
	else
		insmod "${MODULE_PATH}/${WIFI_DEP_MODULE}.ko"
	fi
fi

if grep -q "^${WIFI_MODULE}\b" /proc/modules; then
	:
elif [ -e /drivers/"${PLATFORM}/${WIFI_MODULE}.ko" ]; then
	# shellcheck disable=SC2086
	insmod /drivers/"${PLATFORM}/${WIFI_MODULE}".ko$MODULE_PARAMETERS
else
	# shellcheck disable=SC2086
	insmod "${MODULE_PATH}/${WIFI_MODULE}".ko$MODULE_PARAMETERS
fi

REM_TRIES=20
while [ "$REM_TRIES" -gt 0 ] ; do
	[ -e /sys/class/net/"$INTERFACE" ] && break
	REM_TRIES=$((REM_TRIES-1))
	sleep 0.2
done

ifconfig "$INTERFACE" up
[ "$WIFI_MODULE" = dhd ] && wlarm_le -i "$INTERFACE" up

pidof wpa_supplicant > /dev/null || env -u LD_LIBRARY_PATH \
	wpa_supplicant -D "$WPA_SUPPLICANT_DRIVER" -s -i "$INTERFACE" -c /etc/wpa_supplicant/wpa_supplicant.conf -C /var/run/wpa_supplicant -B

# A discover sent before the association is lost, and udhcpc waits -T10 before the next one.
# Gives up when wpa_supplicant ends (wifi-disable.sh); after about 30 s, tries anyway.
(
	STATE="not associated, starting DHCP anyway"
	REM_TRIES=150
	while [ "$REM_TRIES" -gt 0 ]; do
		pidof wpa_supplicant > /dev/null || exit
		wpa_cli -i "$INTERFACE" status 2> /dev/null | grep -q "^wpa_state=COMPLETED" && STATE="associated, starting DHCP" && break
		REM_TRIES=$((REM_TRIES-1))
		sleep 0.2
	done
	echo "wifi: $(date "+%Y-%m-%d %H:%M:%S") $STATE" >&2
	env -u LD_LIBRARY_PATH \
		udhcpc -S -i "$INTERFACE" -s /etc/udhcpc.d/default.script -t15 -T10 -A3 -b -q > /dev/null
) &

POST_UP_SCRIPT=$SCRIPTS_DIR/wifi-post-up.sh
[ -e "$POST_UP_SCRIPT" ] && $POST_UP_SCRIPT
