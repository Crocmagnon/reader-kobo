#! /bin/sh
# Sends dist/ to the e-reader over ssh and stages it there as the next version (doc/SSH.md).
[ $# -eq 1 ] || { echo "usage: $0 <ip>" >&2; exit 2; }
ROOT=$(cd "$(dirname "$0")/../.." && pwd) || exit 1
[ -f "$ROOT/dist/MANIFEST" ] || { echo "no $ROOT/dist/MANIFEST: run tools/kobo-build.sh" >&2; exit 1; }
STAGE=$(cat "$ROOT/contrib/ssh/stage-build.sh") || exit 1
# The script itself is the remote command: nothing to install on the e-reader.
# shellcheck disable=SC2029
tar cz --owner=0 --group=0 -C "$ROOT/dist" . | ssh "root@$1" "$STAGE"
