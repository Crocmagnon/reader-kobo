#! /bin/sh

[ -d dist ] && rm -Rf dist

[ -d bin ] || ./download.sh 'bin/*'
[ -d resources ] || ./download.sh 'resources/*'
[ -d hyphenation-patterns ] || ./download.sh 'hyphenation-patterns/*'
[ -e target/arm-unknown-linux-gnueabihf/release/plato ] || ./build.sh

mkdir -p dist/libs
mkdir dist/dictionaries

cp libs/libz.so dist/libs/libz.so.1
cp libs/libfreetype.so dist/libs/libfreetype.so.6
cp libs/libharfbuzz.so dist/libs/libharfbuzz.so.0


cp -R hyphenation-patterns dist
cp -R keyboard-layouts dist
cp -R bin dist
# The calculator's interpreter and the article fetcher, which Plato's release still ships.
rm -rf dist/bin/ivy dist/bin/article_fetcher
cp -R scripts dist
cp -R icons dist
cp -R resources dist
cp -R fonts dist
cp -R css dist
mkdir dist/fallback-fonts
cp crates/core/fallback-fonts/COPYING dist/fallback-fonts/
find dist/css -name '*-user.css' ! -name epub-user.css -delete
find dist/keyboard-layouts -name '*-user.json' -delete
find dist/hyphenation-patterns -name '*.bounds' -delete
find dist/scripts -name 'wifi-*-*.sh' -delete
cp target/arm-unknown-linux-gnueabihf/release/plato dist/
if [ -f INVALIDATE_LAYOUT_CACHE ]; then cp INVALIDATE_LAYOUT_CACHE dist/ || exit 1; fi
cp contrib/*.sh dist
cp contrib/Settings-sample.toml dist
cp LICENSE-AGPLv3 dist

patchelf --remove-rpath dist/libs/*

# The FreeType of Plato's release declares zlib, bzip2 and libpng but calls none of them: drop
# the three, so that bzip2 and libpng need not be shipped. One that does call them (another
# release) could not load without them: stop there.
freetype=dist/libs/libfreetype.so.6
undefined=$(arm-linux-gnueabihf-nm -D --undefined-only "$freetype") || exit 1
if printf '%s\n' "$undefined" | grep -E ' (inflate|BZ2_|png_)' >&2; then
	printf '%s calls zlib, bzip2 or libpng: they cannot be removed from it\n' "$freetype" >&2
	exit 1
fi
patchelf --remove-needed libz.so.1 --remove-needed libbz2.so.1.0 --remove-needed libpng16.so.16 "$freetype"

arm-linux-gnueabihf-strip dist/plato dist/libs/*

# The toolchain stamps the binary with a kernel ABI note (4.1.0); drop it so
# older Kobo kernels do not matter.
for f in dist/plato dist/libs/*; do
	arm-linux-gnueabihf-objcopy --remove-section .note.ABI-tag "$f"
done

# The OTA update checks each file against MANIFEST and keeps, as the user's, any file it does not list.
(cd dist && find . -type f ! -name MANIFEST -print0 | sed -z 's|^\./||' | LC_ALL=C sort -z | xargs -0 sha256sum > MANIFEST)
