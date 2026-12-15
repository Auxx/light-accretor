# libvips Feasibility Report

> Status: **In progress.** Tasks 1 and 2 done (2026-12-15). Plan:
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

## Task 2: Inspect the samples

**Answer:** libvips loads every sample (S1–S8, S10–S14), picks the right
loader by itself, and reports CICP for every compliant HDR file. It misses
HDR in two cases, and the core has to cover both itself:

- **DaVinci Resolve PNGs (S1, S2):** libvips sees no HDR at all. The only
  signal is the `cicp` tag inside the ICC profile, which libvips doesn't
  read.
- **JPEG XL with custom primaries (S12):** libvips reports CICP primaries
  `2` ("unspecified"), and for ProPhoto's gamma 1.8 also transfer `2`. Only
  the ICC profile that libjxl creates from the colour encoding describes
  them.

`spike inspect <file|folder> [--all]` prints, for each file: the loader,
size, bands, band format, interpretation, orientation, resolution, the CICP
fields, the ICC profile (version, class, description, tags, and the `cicp`
tag if there is one, parsed by the spike, since libvips doesn't), EXIF, XMP
(and whether it has `hdrgm`), IPTC, the GPS field count, the `gainmap-*`
fields and what `get_gainmap()` returns. With `--all` it also lists every
metadata field with its GLib type and value. It ends with the table below.
S9 is missing (see `samples/README.md`).

### Summary

`pwsh scripts/spike.ps1 inspect samples`:

| # | File | Loader | Image | CICP (P/T/M/range) | ICC profile | Gain map | HDR signalled by |
| --- | --- | --- | --- | --- | --- | --- | --- |
| S1 | `resolve/pq.png` | `pngload` | 800×450, 3 bands, ushort, rgb16 | – | v4.4 "Rec. 2100", `cicp` tag 9/16/0/1 | none | **only** the ICC `cicp` tag (PQ); no CICP fields |
| S2 | `resolve/hlg.png` | `pngload` | 800×450, 3 bands, ushort, rgb16 | – | v4.4 "Rec. 2100", `cicp` tag 9/18/0/1 | none | **only** the ICC `cicp` tag (HLG); no CICP fields |
| S3 | `lr/sample.avif` | `heifload` | 800×450, 3 bands, ushort, rgb16 | 9/16/9/1 | none | none | CICP fields (PQ) |
| S4 | `lr/sample.jxl` | `jxlload` | 800×450, 3 bands, ushort, rgb16 | 9/16/0/1 | v4.4 "Rec2100PQ", `cicp` tag 9/16/0/1 | none | CICP fields (PQ) |
| S5 | `lr/sample.jpg` | `uhdrload` | 800×450, 3 bands, uchar, srgb | – | v4.0 "Display P3" | 800×450, 3 bands, uchar, srgb | gain map |
| S6 | `lr/sample-sdr.jpg` | `jpegload` | 800×450, 3 bands, uchar, srgb | – | v2.1 "Adobe RGB (1998)" | none | nothing (SDR) |
| S7 | `fh.png` | `pngload` | 3840×2160, 3 bands, ushort, rgb16 | 9/16/0/1 | v4.4 "RGB_D65_202_Rel_PeQ", `cicp` tag 9/16/0/1 | none | CICP fields (PQ) |
| S8 | `android.jpg` | `uhdrload` | 2272×2274, 3 bands, uchar, srgb | – | v4.3 "Display P3 Gamut with sRGB Transfer" | 505×505, 1 band, uchar, b-w | gain map |
| S10 | `android2.jpg` | `jpegload` | 3072×4080, 3 bands, uchar, srgb | – | v4.0 "sRGB IEC61966-2.1" | none | nothing (SDR) |
| S10 | `generated/android2-rotated.jpg` | `jpegload` | 3072×4080, 3 bands, uchar, srgb | – | v4.0 "sRGB IEC61966-2.1" | none | nothing (SDR) |
| S11 | `lr/sample-sdr2.jpg` | `jpegload` | 800×450, 3 bands, uchar, srgb | – | v4.0 "Display P3" | none | nothing (SDR) |
| S12 | `generated/prophoto-sdr.jxl` | `jxlload` | 800×450, 3 bands, ushort, rgb16 | 2/2/0/1 | v4.4 "RGB_0.3457;0.3585_0.7347;0.2653;0.1596;0.8404;0.0366;0.0001_Rel_g0.555556" | none | nothing (SDR); CICP primaries and transfer unspecified (2): only the ICC profile has them |
| S12 | `generated/davinci-wg-pq.jxl` | `jxlload` | 800×450, 3 bands, ushort, rgb16 | 2/16/0/1 | v4.4 "RGB_D65_0.8;0.313;0.1682;0.9877;0.079;-0.1155_Rel_PeQ" | none | CICP fields (PQ); CICP primaries unspecified (2): only the ICC profile has them |
| S13 | `lr/sample-large.jxl` | `jxlload` | 7360×4912, 3 bands, ushort, rgb16 | 9/16/0/1 | v4.4 "Rec2100PQ", `cicp` tag 9/16/0/1 | none | CICP fields (PQ) |
| S14 | `settings.png` | `pngload` | 24×24, 4 bands, uchar, srgb | – | none | none | nothing (SDR) |

### How libvips identifies each HDR sample

| Sample | Signal libvips gives | What the core must do |
| --- | --- | --- |
| S3 AVIF (`nclx`) | `cicp-*` fields 9/16/9/1, no ICC profile | Use CICP. Matrix 9 describes the coded YCbCr and doesn't matter after decoding. |
| S4, S13 JPEG XL | `cicp-*` fields 9/16/0/1, plus an ICC profile from libjxl (which has its own `cicp` tag) | Use CICP. |
| S7 PNG (`cICP`) | `cicp-*` fields 9/16/0/1, plus the file's `iCCP` profile (also with a `cicp` tag) | Use CICP. |
| S12 JPEG XL, custom primaries | `cicp-*` with primaries 2 (and transfer 2 for gamma 1.8); the primaries, white point and transfer function only in the ICC profile | Use the CICP transfer function when it's set; otherwise, and always for primaries 2, use the ICC profile. Task 3/4 checks whether `CICP2scRGB` refuses primaries 2 or treats them as BT.709. |
| S1, S2 Resolve PNG | **Nothing.** No `cicp-*` fields; the ICC profile has a `cicp` tag (9/16 or 9/18) that libvips ignores. libvips would treat these as SDR with an ICC profile. | Parse the ICC profile's `cicp` tag (done in the spike's `icc.rs`) and set the `cicp-*` fields before any colour conversion. Supports the repair in the brief, section 2. |
| S5, S8 gain map JPEG | `uhdrload` is chosen automatically; `gainmap-data` plus ISO 21496-1 parameters as `gainmap-*` fields | Use `uhdrload` and the `gainmap-*` fields (Task 5). |

### Other findings

- **Light level metadata:** PNG `cLLI` and AVIF `clli` show up as
  `clli-max-content-light-level` / `clli-max-frame-average-light-level` (S7:
  562/70 nits; S3: 704/17). The JPEG XL **intensity target** (S4: 704, S13:
  604 nits) isn't exposed at all. This matters for tone mapping (Task 7),
  which needs the source's peak brightness.
- **Gain maps come in two kinds:**
  - S8 (Pixel): a 1-band gain map at a quarter of the size
    (`gainmap-scale-factor` 4).
  - S5 (Lightroom): a 3-band gain map at full size.

  The parameters are per channel (arrays of 3) with ISO 21496-1 names:
  `max-content-boost`, `min-content-boost`, `gamma`, `offset-sdr`,
  `offset-hdr`, `hdr-capacity-min`/`-max` and `use-base-cg`. S8's headroom
  (`hdr-capacity-max`) is 5.36 (2.4 stops), S5's is 3.5 (1.8 stops).
  libvips doesn't say whether the parameters came from the ISO 21496-1
  metadata or from the `hdrgm` XMP (both samples have both).
- **`uhdrload` drops XMP.** For S5, `jpegload` (forced with
  `vips jpegload`) gives `xmp-data` (738 bytes, which includes Lightroom's
  `xmpMM` document IDs as well as `hdrgm`). `uhdrload` gives no `xmp-data`
  at all, for S5 or S8. As things stand, gain map JPEG → anything loses the
  source's XMP. Follow up in Task 8.
- **Orientation** is read from EXIF into `orientation` (6 for the rotated
  S10) but not applied: both versions of S10 load as 3072×4080. The core
  has to rotate (`autorot`) itself. See Task 8.
- **Resolution:** JPEG uses JFIF/EXIF (S5, S6, S11: 240 DPI), PNG uses `pHYs`
  (72 DPI). The Lightroom AVIF and JPEG XL files load at 1 px/mm (25.4 DPI),
  which is also what their EXIF says. That's what Lightroom writes there;
  JPEG's 240 DPI isn't carried over.
- **No colour information** (S14): libvips calls it `srgb`, with no ICC
  profile and no CICP. The core treats it as sRGB.
- **SDR JPEGs** (S6 Adobe RGB, S11 Display P3, S8's base image in "Display
  P3 Gamut with sRGB Transfer") are described only by their ICC profile;
  JPEG never has `cicp-*` fields.
- **GPS:** S8 and S10 carry GPS in EXIF (11 and 10 fields), which libvips
  exposes as `exif-ifd3-GPS*` fields (Task 8).
- **Other metadata fields:** PNG text chunks come through as
  `png-comment-N-<key>` (HDRFrame writes its capture settings there), and
  JPEG thumbnails as `jpeg-thumbnail-data`. AVIF adds `heif-compression`
  (`av1`), `heif-primary` and `n-pages`.
