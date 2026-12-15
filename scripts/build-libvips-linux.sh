#!/bin/sh
# Builds libvips 8.19.0 from source into third_party/libvips/linux-x86_64,
# against the distribution's codec libraries. Tested on Fedora 45.
#
# Build dependencies on Fedora 45:
#   sudo dnf install meson ninja-build gcc pkg-config glib2-devel expat-devel \
#     zlib-ng-compat-devel libjpeg-turbo-devel libpng-devel libwebp-devel \
#     libtiff-devel libexif-devel lcms2-devel highway-devel \
#     libimagequant-devel libheif-devel libjxl-devel libultrahdr-devel
# For the spike's checks also: libjxl-utils (jxlinfo), perl-Image-ExifTool.
set -eu

VERSION=8.19.0
SHA256=a2eb91459bd12bbe25c5a76e186efb410f56291bec4b8939a40f80228c153464

root=$(cd "$(dirname "$0")/.." && pwd)
src="$root/third_party/libvips/src"
prefix="$root/third_party/libvips/linux-x86_64"
tarball="$src/vips-$VERSION.tar.xz"

mkdir -p "$src"
if [ ! -f "$tarball" ]; then
    curl -sSL -o "$tarball" \
        "https://github.com/libvips/libvips/releases/download/v$VERSION/vips-$VERSION.tar.xz"
fi
echo "$SHA256  $tarball" | sha256sum -c -
rm -rf "$src/vips-$VERSION"
tar -xf "$tarball" -C "$src"

cd "$src/vips-$VERSION"
# The same format set as the Windows build: libpng rather than libspng, no
# loaders the product doesn't need, everything built in (no modules).
meson setup build \
    --prefix="$prefix" --libdir=lib --buildtype=release \
    -Dmodules=disabled -Dintrospection=disabled -Ddeprecated=false \
    -Dexamples=false -Dcplusplus=false -Ddocs=false -Dcpp-docs=false \
    -Dtests=false -Dvapi=false \
    -Dspng=disabled -Dpng=enabled -Djpeg=enabled -Dwebp=enabled \
    -Dheif=enabled -Djpeg-xl=enabled -Duhdr=enabled -Dlcms=enabled \
    -Dexif=enabled -Dtiff=enabled -Dhighway=enabled -Dimagequant=enabled \
    -Dmagick=disabled -Dpoppler=disabled -Dopenslide=disabled \
    -Dpdfium=disabled -Drsvg=disabled -Dopenexr=disabled -Dmatio=disabled \
    -Dcfitsio=disabled -Dnifti=disabled -Dfftw=disabled \
    -Dpangocairo=disabled -Dfontconfig=disabled -Dopenjpeg=disabled \
    -Darchive=disabled -Draw=disabled -Dcgif=disabled -Dorc=disabled
meson compile -C build
meson install -C build

echo "Installed into $prefix"
echo "Use it with:"
echo "  export PKG_CONFIG_PATH=$prefix/lib/pkgconfig"
echo "  export LD_LIBRARY_PATH=$prefix/lib"
