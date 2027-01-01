#! /bin/sh
# Stages the build read on stdin (a tar.gz of dist/) as the next version, in the format of
# reader-hub's update: contrib/plato.sh switches to it when Plato restarts, and rolls it back
# if it does not start. Runs on the e-reader, under busybox (doc/SSH.md).
ADDS=${ADDS:-/mnt/onboard/.adds}
DIR=$ADDS/reader-kobo
NEW=$ADDS/reader-kobo.new
fail() { echo "FAILED: $*" >&2; exit 1; }

[ -f "$DIR/plato.sh" ] || fail "reader-kobo is not installed in $DIR"
! grep -qx "state=pending" "$DIR/.update" 2>/dev/null ||
	fail "the installed version is still on trial: try again in a minute"

# .update goes first: without it, the supervisor ignores what is left of the directory.
{ rm -f "$NEW/.update" && rm -rf "$NEW" && mkdir "$NEW"; } || fail "cannot make an empty $NEW"
tar xzf - -C "$NEW" || fail "the archive is incomplete or could not be unpacked"
[ -f "$NEW/MANIFEST" ] || fail "no MANIFEST in the archive"
TMP=$(mktemp -d) || fail "cannot make a temporary directory"
trap 'rm -rf "$TMP"' EXIT
if ! (cd "$NEW" && sha256sum -c MANIFEST) > "$TMP/check" 2>&1; then
	grep -v ': OK$' "$TMP/check" >&2
	fail "the unpacked files differ from MANIFEST"
fi

# The user's files, by the rule of user_files (crates/core/src/reader_hub/domain/update.rs).
{
	printf '%s\n' MANIFEST .update Settings.toml info.log archive.log
	for m in "$NEW/MANIFEST" "$DIR/MANIFEST"; do
		[ ! -f "$m" ] || sed 's/^[^ ]*  //' "$m" || fail "cannot read $m"
	done
} > "$TMP/skip"
(cd "$DIR" && find . -type f) > "$TMP/installed" || fail "cannot list $DIR"
sed 's|^\./||' "$TMP/installed" | grep -vxF -f "$TMP/skip" > "$TMP/user"
# 1: no line selected.
[ $? -le 1 ] || fail "cannot list the user's files"
while IFS= read -r f; do
	case $f in
		*/*) [ -d "$NEW/${f%/*}" ] || mkdir -p "$NEW/${f%/*}" || fail "cannot make the folder of $f" ;;
	esac
	cp "$DIR/$f" "$NEW/$f" || fail "cannot copy $f"
done < "$TMP/user"

# The supervisor does not switch while reader-kobo.prev exists.
rm -rf "$ADDS/reader-kobo.prev" "$ADDS/reader-kobo.bad" || fail "cannot remove the previous version"
sync
if ! printf 'version=dev\nfrom=dev\nstate=pending\n' > "$NEW/.update"; then
	rm -f "$NEW/.update"
	fail "cannot write $NEW/.update"
fi
sync
echo 'ready: tap "Quitter" > "Relancer" in the main menu'
