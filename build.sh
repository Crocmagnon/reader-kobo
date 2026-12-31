#! /bin/sh

set -e

method=${1:-"fast"}

[ -e libs ] && [ $# -eq 0 ] && method=skip

# FreeType is always built from its sources, never taken from Plato's release, which links it to
# zlib, bzip2 and libpng. autogen.sh stands at the root of those sources.
freetype_src=$(command -v autogen.sh) || {
	printf 'FreeType sources not found: mise run build\n' >&2
	exit 1
}
git ls-files -o --directory -z thirdparty/freetype2 | xargs -0 rm -rf
cp -R "${freetype_src%/*}/." thirdparty/freetype2/
(cd thirdparty && ./build.sh freetype2)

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
		cp thirdparty/harfbuzz/build/src/libharfbuzz.so libs

		;;

	skip)
		;;
	*)
		printf "Unknown build method: %s.\n" "$method" 1>&2
		exit 1
		;;
esac

[ -e libs ] || mkdir libs
cp thirdparty/freetype2/objs/.libs/libfreetype.so libs/libfreetype.so.6
ln -sf libfreetype.so.6 libs/libfreetype.so

# Linker names may be absent when reusing previously downloaded libraries.
for name in z freetype harfbuzz; do
	link="libs/lib${name}.so"
	[ -e "$link" ] && continue
	set -- "$link".*
	if [ "$#" -ne 1 ] || [ ! -f "$1" ]; then
		printf 'Expected one versioned library for %s; rebuild with ./build.sh slow.\n' "$link" >&2
		exit 1
	fi
	ln -sf "${1##*/}" "$link"
done

cargo build --release --target=arm-unknown-linux-gnueabihf -p plato --bin plato
