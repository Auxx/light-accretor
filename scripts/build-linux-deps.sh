#!/bin/sh
# Builds libvips and its libraries from the pinned sources in
# third_party/libvips.toml into a prefix (REQ-REL-002, REQ-REL-003, D-1.2).
#
#   scripts/build-linux-deps.sh [<prefix>]      download, verify and build
#   scripts/build-linux-deps.sh --list-packages print the Ubuntu packages
#
# The default prefix is third_party/libvips/linux-x86_64, where the build
# (build.rs) and scripts/spike.sh look unless LIBVIPS_DIR names another one.
# Each library is built in the order of the pin file, with an rpath to the
# prefix, so the libraries find each other without LD_LIBRARY_PATH; the
# prefix can't be moved afterwards.
#
# Each download is checked against its SHA-256; a mismatch or a failed
# download stops the script before anything is built. Downloads are kept in
# third_party/libvips/src. The script installs nothing on the system:
#
# - Ubuntu 24.04 (CI): sudo apt-get install $(scripts/build-linux-deps.sh --list-packages)
# - Fedora: sudo dnf install gcc gcc-c++ make cmake meson ninja-build nasm \
#     pkgconf-pkg-config perl curl xz glib2-devel expat-devel \
#     zlib-ng-compat-devel
#
# glib, expat and zlib come from the system; everything that touches pixels,
# colour or metadata is built here (REQ-REL-002).
set -eu

UBUNTU_PACKAGES="build-essential cmake meson ninja-build nasm pkg-config perl \
curl ca-certificates xz-utils libglib2.0-dev libexpat1-dev zlib1g-dev"

if [ "${1:-}" = "--list-packages" ]; then
    echo "$UBUNTU_PACKAGES"
    exit 0
fi
if [ $# -gt 1 ]; then
    echo "usage: $0 [<prefix>] | --list-packages" >&2
    exit 2
fi

root=$(cd "$(dirname "$0")/.." && pwd)
pins="$root/third_party/libvips.toml"
mkdir -p "${1:-$root/third_party/libvips/linux-x86_64}"
prefix=$(cd "${1:-$root/third_party/libvips/linux-x86_64}" && pwd)
downloads="$root/third_party/libvips/src"
work=$(mktemp -d "${TMPDIR:-/tmp}/light-accretor-deps.XXXXXX")
trap 'rm -rf "$work"' EXIT
jobs=$(nproc)

export PKG_CONFIG_PATH="$prefix/lib/pkgconfig:$prefix/share/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
export LDFLAGS="-Wl,-rpath,$prefix/lib${LDFLAGS:+ $LDFLAGS}"
export CPPFLAGS="-I$prefix/include${CPPFLAGS:+ $CPPFLAGS}"
export PATH="$prefix/bin:$PATH"

# The Linux libraries, in the order of the pin file.
libraries=$(awk '/^\[linux\.[a-z0-9_-]+\]$/ { sub(/^\[linux\./, ""); sub(/\]$/, ""); print }' "$pins")

# pin <library> <key>: a value from the pin file's [linux.<library>] section.
pin() {
    value=$(awk -v section="[linux.$1]" -v key="$2" '
        /^\[/ { inside = ($0 == section); next }
        inside && $1 == key && $2 == "=" { gsub(/"/, "", $3); print $3; exit }
    ' "$pins")
    if [ -z "$value" ]; then
        echo "$pins: [linux.$1] has no $2" >&2
        exit 1
    fi
    echo "$value"
}

# fetch <library>: download (or reuse) the source and check its SHA-256.
fetch() {
    url=$(pin "$1" url)
    sha256=$(pin "$1" sha256)
    file="$downloads/$1-$(basename "$url")"
    mkdir -p "$downloads"
    if [ ! -f "$file" ] || ! echo "$sha256  $file" | sha256sum -c --status -; then
        echo "Downloading $url"
        curl -fsSL --retry 3 -o "$file.part" "$url"
        mv "$file.part" "$file"
    fi
    if ! echo "$sha256  $file" | sha256sum -c --status -; then
        echo "SHA-256 mismatch for $url: expected $sha256, got $(sha256sum "$file" | cut -d' ' -f1)" >&2
        rm -f "$file"
        exit 1
    fi
}

# unpack <library>: the source tree in $work/<library>.
unpack() {
    url=$(pin "$1" url)
    mkdir -p "$work/$1"
    tar -xf "$downloads/$1-$(basename "$url")" -C "$work/$1" --strip-components=1
}

cmake_build() {
    name=$1
    shift
    # CMAKE_POLICY_VERSION_MINIMUM lets CMake 4 (Fedora) configure projects
    # that still declare an old minimum version.
    cmake -S "$work/$name" -B "$work/$name/_build" -G Ninja \
        -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_INSTALL_PREFIX="$prefix" \
        -DCMAKE_INSTALL_LIBDIR=lib \
        -DCMAKE_PREFIX_PATH="$prefix" \
        -DCMAKE_INSTALL_RPATH="$prefix/lib" \
        -DCMAKE_POLICY_VERSION_MINIMUM=3.5 \
        -DCMAKE_POSITION_INDEPENDENT_CODE=ON \
        -DBUILD_SHARED_LIBS=ON \
        -DBUILD_TESTING=OFF \
        "$@"
    cmake --build "$work/$name/_build" --parallel "$jobs"
    cmake --install "$work/$name/_build"
}

meson_build() {
    name=$1
    shift
    meson setup "$work/$name/_build" "$work/$name" \
        --prefix="$prefix" --libdir=lib --buildtype=release "$@"
    meson install -C "$work/$name/_build"
}

autotools_build() {
    name=$1
    shift
    (cd "$work/$name" && ./configure --prefix="$prefix" --libdir="$prefix/lib" \
        --disable-static "$@" && make -j "$jobs" && make install)
}

build() {
    case "$1" in
    mozjpeg)
        # Only the libjpeg API, as the Windows build.
        cmake_build mozjpeg -DENABLE_STATIC=OFF -DWITH_TURBOJPEG=OFF \
            -DPNG_SUPPORTED=OFF ;;
    png)
        cmake_build png -DPNG_STATIC=OFF -DPNG_TESTS=OFF -DPNG_TOOLS=OFF ;;
    webp)
        cmake_build webp -DWEBP_BUILD_ANIM_UTILS=OFF -DWEBP_BUILD_CWEBP=OFF \
            -DWEBP_BUILD_DWEBP=OFF -DWEBP_BUILD_GIF2WEBP=OFF \
            -DWEBP_BUILD_IMG2WEBP=OFF -DWEBP_BUILD_VWEBP=OFF \
            -DWEBP_BUILD_WEBPINFO=OFF -DWEBP_BUILD_WEBPMUX=OFF \
            -DWEBP_BUILD_EXTRAS=OFF ;;
    lcms)
        autotools_build lcms ;;
    exif)
        autotools_build exif --disable-docs --disable-nls ;;
    highway)
        cmake_build highway -DHWY_ENABLE_CONTRIB=OFF -DHWY_ENABLE_EXAMPLES=OFF \
            -DHWY_ENABLE_TESTS=OFF ;;
    brotli)
        cmake_build brotli -DBROTLI_DISABLE_TESTS=ON ;;
    jxl)
        # The release tarball has no git submodules; everything they would
        # provide comes from the prefix or is switched off, as on Windows.
        cmake_build jxl -DJPEGXL_ENABLE_TOOLS=OFF -DJPEGXL_ENABLE_DOXYGEN=OFF \
            -DJPEGXL_ENABLE_MANPAGES=OFF -DJPEGXL_ENABLE_BENCHMARK=OFF \
            -DJPEGXL_ENABLE_EXAMPLES=OFF -DJPEGXL_ENABLE_SJPEG=OFF \
            -DJPEGXL_ENABLE_OPENEXR=OFF -DJPEGXL_ENABLE_SKCMS=OFF \
            -DJPEGXL_ENABLE_TRANSCODE_JPEG=OFF -DJPEGXL_ENABLE_JNI=OFF \
            -DJPEGXL_ENABLE_DEVTOOLS=OFF -DJPEGXL_ENABLE_PLUGINS=OFF \
            -DJPEGXL_ENABLE_VIEWERS=OFF -DJPEGXL_BUNDLE_LIBPNG=OFF \
            -DJPEGXL_FORCE_SYSTEM_BROTLI=ON -DJPEGXL_FORCE_SYSTEM_LCMS2=ON \
            -DJPEGXL_FORCE_SYSTEM_HWY=ON ;;
    aom)
        cmake_build aom -DENABLE_NASM=ON -DENABLE_DOCS=OFF -DENABLE_TESTS=OFF \
            -DENABLE_TESTDATA=OFF -DENABLE_APPS=OFF -DENABLE_TOOLS=OFF \
            -DENABLE_EXAMPLES=OFF -DCONFIG_AV1_HIGHBITDEPTH=1 \
            -DCONFIG_WEBM_IO=0 ;;
    heif)
        # AV1 through aom only; no HEVC and no other codec (AC-REL-002.4).
        cmake_build heif -DWITH_EXAMPLES=OFF -DWITH_FUZZERS=OFF \
            -DENABLE_PLUGIN_LOADING=OFF -DWITH_GDK_PIXBUF=OFF \
            -DWITH_AOM_DECODER=ON -DWITH_AOM_ENCODER=ON \
            -DWITH_LIBDE265=OFF -DWITH_X265=OFF -DWITH_X264=OFF \
            -DWITH_DAV1D=OFF -DWITH_RAV1E=OFF -DWITH_SvtEnc=OFF \
            -DWITH_KVAZAAR=OFF -DWITH_FFMPEG_DECODER=OFF \
            -DWITH_JPEG_DECODER=OFF -DWITH_JPEG_ENCODER=OFF \
            -DWITH_OpenJPEG_DECODER=OFF -DWITH_OpenJPEG_ENCODER=OFF \
            -DWITH_OPENJPH_DECODER=OFF -DWITH_OPENJPH_ENCODER=OFF \
            -DWITH_OpenH264_DECODER=OFF -DWITH_OpenH264_ENCODER=OFF \
            -DWITH_UVG266=OFF -DWITH_VVDEC=OFF -DWITH_VVENC=OFF ;;
    uhdr)
        # Against the prefix's mozjpeg, as the Windows build.
        cmake_build uhdr -DUHDR_BUILD_EXAMPLES=OFF -DUHDR_BUILD_DEPS=OFF \
            -DUHDR_ENABLE_HEIF=OFF -DUHDR_MAX_DIMENSION=65500 ;;
    imagequant)
        meson_build imagequant ;;
    vips)
        # The supported formats, gain maps, colour and metadata; libpng
        # rather than libspng, everything built in (no modules).
        meson_build vips \
            -Dmodules=disabled -Dintrospection=disabled -Ddeprecated=false \
            -Dexamples=false -Dcplusplus=false -Ddocs=false -Dcpp-docs=false \
            -Dtests=false -Dvapi=false -Dman=false -Dpo=false \
            -Dspng=disabled -Dpng=enabled -Djpeg=enabled -Dwebp=enabled \
            -Dheif=enabled -Djpeg-xl=enabled -Duhdr=enabled -Dlcms=enabled \
            -Dexif=enabled -Dhighway=enabled -Dimagequant=enabled \
            -Dquantizr=disabled -Dtiff=disabled -Dmagick=disabled \
            -Dpoppler=disabled -Dopenslide=disabled -Dpdfium=disabled \
            -Drsvg=disabled -Dopenexr=disabled -Dmatio=disabled \
            -Dcfitsio=disabled -Dnifti=disabled -Dfftw=disabled \
            -Dpangocairo=disabled -Dfontconfig=disabled -Dopenjpeg=disabled \
            -Darchive=disabled -Draw=disabled -Dcgif=disabled -Dorc=disabled ;;
    *)
        echo "$pins: no build steps for [linux.$1]" >&2
        exit 1 ;;
    esac
}

# Every download is checked before anything is built.
for lib in $libraries; do
    fetch "$lib"
done
for lib in $libraries; do
    echo "=== Building $lib $(pin "$lib" version)"
    unpack "$lib"
    build "$lib"
done

# libheif must not have picked up an HEVC codec (AC-REL-002.4).
if readelf -d "$prefix/lib/libheif.so" | grep -E 'NEEDED.*(de265|x265)'; then
    echo "libheif links an HEVC codec" >&2
    exit 1
fi

echo "libvips $(pin vips version) and its libraries are in $prefix"
