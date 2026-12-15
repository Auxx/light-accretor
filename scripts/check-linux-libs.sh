#!/bin/sh
# Checks that Linux binaries load libvips and its pinned libraries from the
# prefix in LIBVIPS_DIR (default third_party/libvips/linux-x86_64) through
# their rpath, with LD_LIBRARY_PATH unset, and never from the system
# (AC-REL-003.4).
#
# Usage: sh scripts/check-linux-libs.sh <binary>...
# Arguments that aren't executable files (such as Cargo's .d files) are
# skipped; at least one must be checked.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
prefix=$(cd "${LIBVIPS_DIR:-$root/third_party/libvips/linux-x86_64}" && pwd)

# Every library the prefix provides, and those that must be loaded.
pinned='lib(vips|jpeg|png16|webp|webpmux|webpdemux|sharpyuv|lcms2|exif|hwy|brotli(common|dec|enc)|jxl|jxl_cms|jxl_threads|aom|heif|uhdr|imagequant)\.so'
required="vips jpeg png16 webp lcms2 exif jxl heif aom uhdr"

checked=0
for bin in "$@"; do
    case "$bin" in *.d) continue ;; esac
    [ -f "$bin" ] && [ -x "$bin" ] || continue
    echo "== $bin"
    deps=$(env -u LD_LIBRARY_PATH ldd "$bin")
    echo "$deps" | grep -E "$pinned" || true
    if echo "$deps" | grep -q 'not found'; then
        echo "$deps" | grep 'not found' >&2
        echo "error: $bin has libraries that aren't found" >&2
        exit 1
    fi
    outside=$(echo "$deps" | grep -E "^[[:space:]]*$pinned" | grep -v " => $prefix/lib/" || true)
    if [ -n "$outside" ]; then
        echo "$outside" >&2
        echo "error: these libraries don't come from $prefix" >&2
        exit 1
    fi
    for lib in $required; do
        if ! echo "$deps" | grep -Eq "^[[:space:]]*lib$lib\.so[^ ]* => $prefix/lib/"; then
            echo "error: $bin doesn't load lib$lib from $prefix" >&2
            exit 1
        fi
    done
    checked=$((checked + 1))
done

if [ "$checked" = 0 ]; then
    echo "error: no binary to check among: $*" >&2
    exit 1
fi
echo "$checked binary(ies) load libvips and its libraries from $prefix"
