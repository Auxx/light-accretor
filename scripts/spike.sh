#!/bin/sh
# Builds and runs the libvips feasibility spike (spikes/libvips-check) on
# Linux against the libvips built by scripts/build-libvips-linux.sh
# (override with LIBVIPS_DIR).
#
# Usage: sh scripts/spike.sh probe
#        sh scripts/spike.sh load samples/fh.png
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
vips=${LIBVIPS_DIR:-$root/third_party/libvips/linux-x86_64}
if [ ! -f "$vips/lib/pkgconfig/vips.pc" ]; then
    echo "libvips not found in $vips; run scripts/build-libvips-linux.sh first" >&2
    exit 1
fi
export PKG_CONFIG_PATH="$vips/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
export LD_LIBRARY_PATH="$vips/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"

# Paths in the arguments are relative to the caller's folder, so resolve
# them before moving into the spike folder (where rust-toolchain.toml
# applies). The first argument is the subcommand, never a path.
first=1
for a in "$@"; do
    if [ "$first" = 1 ]; then
        set -- "$a"
        first=0
        continue
    fi
    case "$a" in
        -*) ;;
        *) if [ -e "$a" ]; then a=$(cd "$(dirname "$a")" && pwd)/$(basename "$a"); fi ;;
    esac
    set -- "$@" "$a"
done

cd "$root/spikes/libvips-check"
exec cargo run --quiet --release -- "$@"
