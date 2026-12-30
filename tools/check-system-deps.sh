#! /bin/sh
# Names the system packages a host build lacks. Run by `mise run setup`.
missing=
for cmd in cc make pkg-config python3; do
	command -v "$cmd" >/dev/null || missing="$missing $cmd"
done
for lib in freetype harfbuzz SDL2; do
	echo 'int main(void) { return 0; }' | cc -x c - -o /dev/null "-l$lib" 2>/dev/null || missing="$missing lib$lib"
done
[ -z "$missing" ] && exit 0
echo "Missing:$missing" >&2
echo "Arch: base-devel pkgconf python sdl2-compat freetype2 harfbuzz" >&2
echo "Ubuntu: build-essential pkg-config python3 libsdl2-dev libfreetype-dev libharfbuzz-dev" >&2
exit 1
