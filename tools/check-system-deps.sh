#! /bin/sh
# Names the system packages a host build lacks. Run by `mise run setup`, and before MuPDF is
# built: mise installs its tools ahead of any task, so `setup` alone would come too late.
missing=
for cmd in cc make pkg-config python3; do
	command -v "$cmd" >/dev/null || missing="$missing $cmd"
done
for lib in z bz2 jpeg png16 gumbo openjp2 jbig2dec freetype harfbuzz djvulibre SDL2; do
	echo 'int main(void) { return 0; }' | cc -x c - -o /dev/null "-l$lib" 2>/dev/null || missing="$missing lib$lib"
done
[ -z "$missing" ] && exit 0
echo "Missing:$missing" >&2
echo "Arch: base-devel pkgconf python sdl2-compat djvulibre freetype2 harfbuzz gumbo-parser jbig2dec openjpeg2 libjpeg-turbo libpng zlib bzip2" >&2
echo "Ubuntu: build-essential pkg-config python3 libsdl2-dev libdjvulibre-dev libfreetype-dev libharfbuzz-dev libgumbo-dev libjbig2dec0-dev libopenjp2-7-dev libjpeg-dev libpng-dev zlib1g-dev libbz2-dev" >&2
exit 1
