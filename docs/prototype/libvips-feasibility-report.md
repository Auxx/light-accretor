# libvips Feasibility Report

> Status: **In progress.** Task 1 done (2026-12-15). Plan:
> [`2026-12-15-libvips-feasibility.md`](../superpowers/plans/2026-12-15-libvips-feasibility.md).

This report answers the questions in the plan, one section per task, with
the evidence from the spike (`spikes/libvips-check`).

## Task 1: libvips on Windows, spike scaffold

**Answer:** rs-vips 0.8.0 builds and links against the official Windows build
of libvips 8.19.0 with Rust 1.100.1 (MSVC). That build has every loader,
saver and colour operation Light Accretor needs. AVIF has the AV1 codec from
aom only, and HEVC isn't supported at all.

### Set-up

- `scripts/fetch-libvips.ps1` downloads `vips-dev-x64-all-8.19.0.zip` from
  [libvips/build-win64-mxe v8.19.0](https://github.com/libvips/build-win64-mxe/releases/tag/v8.19.0),
  checks its SHA-256 (`93ec360e…9ca49e9`, the digest GitHub lists for the
  release asset) and unpacks it into `third_party/libvips/windows-x86_64/`
  (git-ignored). The plan called the file `vips-dev-w64-all-…`; it's named
  `x64` since this release.
- **Import library:** the zip ships an MSVC import library,
  `lib/libvips.lib` (plus a `.lib` and `.def` for every bundled DLL). No
  need to generate one from the DLL's exports.
- **Linking:** rs-vips' build script tries vcpkg first and falls back to
  `libvips.lib`, which is what happened here. It links **only** libvips, but
  its safe wrapper calls glib and gobject directly (`g_object_unref`,
  `g_value_*`, `g_free`, …), so the spike's `build.rs` also links
  `libglib-2.0.lib` and `libgobject-2.0.lib`. **The core needs the same.**
  The spike also links `libheif.lib` to ask libheif about its codecs.
- The zip has no headers for the codec libraries (only `glib-2.0` and
  `vips`), so the few libheif functions the spike calls are declared by hand.
- `VIPS_CONFIG` exists only as a macro in `vips/version.h`; libvips has no
  run-time function for it. The spike's `build.rs` embeds it at build time.
- `scripts/spike.ps1` puts `bin/` on `PATH` and runs the spike with
  `cargo run --release`. The spike pins Rust 1.100.1 in its
  `rust-toolchain.toml` (the machine's `stable` is still 1.91.1).
- At run time the JPEG XL loader and saver come from a module DLL,
  `bin/vips-modules-8.19/vips-jxl.dll`, which libvips finds next to
  `libvips-42.dll`. Packaging must keep that folder.

### `probe` output

```text
libvips version: 8.19.0

VIPS_CONFIG (excerpt, the lines that matter for Light Accretor):
  enable modules: true
  SIMD support with libhwy: true
  ICC profile support with lcms2: true
  EXIF metadata support with libexif: true
  JPEG load/save with libjpeg: true
  UHDR load/save with libuhdr: true
  JXL load/save with libjxl: true (dynamic module: true)
  PNG load/save with libpng: true
  HEIC/AVIF load/save with libheif: true (dynamic module: false)
  WebP load/save with libwebp: true

Operations:
  PNG              pngload yes, pngsave yes
  JPEG             jpegload yes, jpegsave yes
  Gain map JPEG    uhdrload yes, uhdrsave yes, UHDR2scRGB yes
  JPEG XL          jxlload yes, jxlsave yes
  AVIF (libheif)   heifload yes, heifsave yes
  WebP             webpload yes, webpsave yes
  Colour           CICP2scRGB yes, scRGB2CICP yes, sRGB2scRGB yes, scRGB2sRGB yes, icc_transform yes
  Resize           thumbnail yes, thumbnail_image yes, resize yes

libheif 1.23.7
  AV1: decoder yes, encoder yes
    decoder aom        AOMedia Project AV1 Decoder v3.15.3
    encoder aom        AOMedia Project AV1 Encoder v3.15.3
  HEVC: decoder no, encoder no
```

Codec library versions (from the zip's `versions.json`): libjpeg is mozjpeg
(`0826579`), libpng 1.6.59, libuhdr 2.0.2, libjxl 0.13.0, libheif 1.23.7,
aom 3.15.3, libwebp 1.6.0, lcms 2.20, libexif 0.6.26, glib 2.91.0.

Notes:

- **PNG goes through libpng, not libspng.**
- **AVIF:** aom is the only AV1 encoder and decoder; there is no rav1e,
  SVT-AV1 or dav1d.
- The build also has loaders Light Accretor doesn't use (TIFF, EXR, RAW,
  PDF, SVG, ImageMagick, …). Whether the core restricts libvips to the
  supported formats (for example with `vips_operation_block_set`) is left
  for the requirements.

### HEVC HEIF fails cleanly

Tested with `examples/example.heic` from libheif (commit `b97d0c2`,
SHA-256 `7f8b363e…5dd98f3f2`, HEVC, 1280×854), with `spike load`:

```text
loader: VipsForeignLoadHeifFile
open: 1280x854, 3 bands, Uchar
decode: error: … Avg (vips_avg) failed. …
heif: Error while loading plugin: Support for this compression format has
not been built in: HEVC (a suitable decoder plugin is libde265) (11.6003)
heifload: load error
```

- No crash: the error comes back as a normal libvips error with a clear
  message.
- **But opening the file succeeds.** The header loads, and the error only
  shows up when pixels are decoded. The core can't treat "opens" as
  "supported": it must check the compression format up front, or report the
  decode error per source image.
- libvips also prints one `VIPS-WARNING … error in tile` line per tile to
  stderr. The core should route or silence glib logging.

For comparison, `samples/lr/sample.avif` (S3) opens and decodes with the
same loader (800×450, 3 bands, `ushort`).

### Checkpoint 1

- Does rs-vips 0.8.0 build and link against the official Windows build of
  8.19.0? **Yes**, once glib and gobject are linked as well.
- Which codecs does that build have? All the ones we need: libpng, mozjpeg,
  libuhdr, libjxl (as a module), libheif with aom (AV1 only), libwebp.
