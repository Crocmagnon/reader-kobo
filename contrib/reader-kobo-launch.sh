#! /bin/sh
# NickelMenu starts reader-kobo through this launcher, installed by hand in .adds/ and never
# replaced by an update. It repairs what an update cut short, then starts reader-kobo/plato.sh.
# See "Lanceur de réparation" in docs/superpowers/specs/2026-12-03-kobo-ota-design.md: the
# names and the format of .update are shared with every version's plato.sh.

ADDS=$(cd "$(dirname "$0")" && pwd) || exit 1
DIR=$ADDS/reader-kobo
PREV=$ADDS/reader-kobo.prev
BAD=$ADDS/reader-kobo.bad
NOTES=
REFUSED=

# Written to info.log once reader-kobo is back.
note() {
	NOTES="${NOTES}reader-kobo-launch: $(date "+%Y-%m-%d %H:%M:%S") $*
"
}

# "mv a b" moves a into b when b exists. On vfat a rename is not atomic: sync after each.
move() {
	[ ! -e "$2" ] && mv "$1" "$2" && sync
}

update_version() {
	sed -n "s/^version=//p" "$1" 2>/dev/null | head -n 1
}

# Puts reader-kobo.prev back, keeping the current version, if any, as reader-kobo.bad. The
# version that reader-kobo.bad was on trial with is refused.
restore_prev() {
	MOVED=
	if [ -e "$DIR" ]; then
		if ! move "$DIR" "$BAD"; then
			note "$1; cannot move $DIR to $BAD, starting it anyway"
			return 1
		fi
		MOVED=1
	fi
	if ! move "$PREV" "$DIR"; then
		[ "$MOVED" ] && move "$BAD" "$DIR"
		note "$1; cannot move $PREV to $DIR"
		return 1
	fi
	REFUSED=$(update_version "$BAD/.update")
	if [ "$REFUSED" ]; then
		echo "$REFUSED" > "$DIR/.update-refused"
		sync
	fi
	note "$1; back to the previous version${REFUSED:+, $REFUSED refused}"
}

if [ ! -e "$DIR" ]; then
	# Cut between the two renames of a switch (reader-kobo.new then switches again) or of a
	# rollback (reader-kobo.bad then holds the refused version).
	if [ -d "$PREV" ]; then
		restore_prev "$DIR missing"
	fi
elif grep -qx "state=pending" "$DIR/.update" 2>/dev/null; then
	WHY="$(update_version "$DIR/.update") was still on trial when the device restarted"
	if [ -d "$PREV" ]; then
		restore_prev "$WHY"
	else
		note "$WHY; no $PREV to go back to, starting it anyway"
	fi
elif ! sh -n "$DIR/plato.sh" 2>/dev/null || ! sh -n "$DIR/nickel.sh" 2>/dev/null; then
	# plato.sh starts Plato; the supervisor starts nickel.sh as Plato quits.
	if [ -d "$PREV" ]; then
		restore_prev "$DIR/plato.sh or nickel.sh does not parse"
	else
		note "$DIR/plato.sh or nickel.sh does not parse; no $PREV to go back to"
	fi
fi

[ -d "$DIR" ] && [ "$NOTES" ] && printf "%s" "$NOTES" >> "$DIR/info.log"
# The restored version tells the reader, once.
[ "$REFUSED" ] && export PLATO_UPDATE_REFUSED="$REFUSED"
exec /bin/sh "$DIR/plato.sh"
