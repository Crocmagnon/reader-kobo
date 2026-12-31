#! /usr/bin/env bash

set -e

declare -a packages=(zlib bzip2 libpng freetype2 harfbuzz)

for name in "${@:-${packages[@]}}" ; do
	cd "$name"
	echo "Building ${name}."
	[ -e kobo.patch ] && patch -p 1 < kobo.patch
	./build-kobo.sh
	cd ..
done
