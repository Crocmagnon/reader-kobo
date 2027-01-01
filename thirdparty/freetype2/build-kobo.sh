#! /bin/sh

export TRIPLE=arm-linux-gnueabihf
export CFLAGS="-O2 -mcpu=cortex-a9 -mfpu=neon"
export CXXFLAGS="$CFLAGS"

# dist.sh ships FreeType without zlib, bzip2 and libpng, which Plato's does not call; without the
# system zlib, FreeType builds its own copy of it, so WOFF fonts still load.
./configure --host=${TRIPLE} --with-zlib=no --with-png=no \
            --with-bzip2=no --with-harfbuzz=no --with-brotli=no \
            --disable-static && make
