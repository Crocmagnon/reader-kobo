#! /bin/sh

set -e

method=${1:-"fast"}

[ -e libs ] && [ $# -eq 0 ] && method=skip

case "$method" in
	fast)
		./download.sh 'libs/*'
		;;

	slow)
		shift
		cd thirdparty
		./download.sh "$@"
		./build.sh "$@"
		cd ..

		[ -e libs ] || mkdir libs

		cp thirdparty/zlib/libz.so libs
		cp thirdparty/bzip2/libbz2.so libs

		cp thirdparty/libpng/.libs/libpng16.so libs

		cp thirdparty/freetype2/objs/.libs/libfreetype.so libs
		cp thirdparty/harfbuzz/build/src/libharfbuzz.so libs

		;;

	skip)
		;;
	*)
		printf "Unknown build method: %s.\n" "$method" 1>&2
		exit 1
		;;
esac

# Linker names may be absent when reusing previously downloaded libraries.
for name in z bz2 png16 freetype harfbuzz; do
	link="libs/lib${name}.so"
	[ -e "$link" ] && continue
	set -- "$link".*
	if [ "$#" -ne 1 ] || [ ! -f "$1" ]; then
		printf 'Expected one versioned library for %s; rebuild with ./build.sh slow.\n' "$link" >&2
		exit 1
	fi
	ln -sf "${1##*/}" "$link"
done

cargo build --profile kobo --target=armv7-unknown-linux-gnueabihf -p plato --bin plato
