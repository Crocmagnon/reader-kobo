#! /bin/sh
# Cross-builds reader-kobo for the Kobo and assembles dist/.
# Run it with `mise run build`, which brings the cross toolchain, the Rust target and patchelf
# (mise.toml).
set -e
cd "$(dirname "$0")/.."

for tool in arm-linux-gnueabihf-gcc patchelf; do
	command -v "$tool" >/dev/null || { echo "$tool not found: mise run build" >&2; exit 1; }
done

./build.sh
./dist.sh
echo "dist ready: $(pwd)/dist"
