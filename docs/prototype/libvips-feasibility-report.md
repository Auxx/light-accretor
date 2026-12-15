# libvips Feasibility Report

> Status: **Done** (2026-12-15). All five checkpoints are settled. Plan:
> [`2026-12-15-libvips-feasibility.md`](../superpowers/plans/2026-12-15-libvips-feasibility.md).

This report answers the questions in the plan. **Answers** below gives each
answer in short, with what the core has to do itself; the sections after it,
one per task, have the evidence from the spike (`spikes/libvips-check`).
The decisions that follow from it are in
[`decisions.md`](../architecture/decisions.md) (D-1 to D-3), and the libvips
problems found on the way, with repro commands, in
[`libvips-issues.md`](libvips-issues.md).

## Answers

### Does rs-vips 0.8.0 build against libvips 8.19.0, and cover what we need?

**Yes, on both platforms** (Tasks 1, 10). Every loader, saver and colour
operation Light Accretor needs is there and callable from Rust.

The core has to:

- link glib and gobject itself on Windows, because rs-vips links only
  libvips (RV-1);
- change metadata only on a fresh `copy()`, because rs-vips changes cached,
  shared images in place (RV-2).

### How does each format signal its colour primaries and transfer function?

Evidence: Tasks 2–4.

- **HDR PNG, AVIF and JPEG XL:** by CICP (`cICP`, `nclx`, the JPEG XL
  colour encoding), which libvips reads into `cicp-*` fields and writes from
  them.
- **SDR JPEG and WebP:** only by an ICC profile.
- **Adobe RGB and custom primaries:** only by an ICC profile in every
  format (H.273 has no code for them). On loading a JPEG XL with custom
  primaries, libvips reports CICP primaries 2 ("unspecified") and only the
  ICC profile libjxl makes has them.
- **DaVinci Resolve PNGs:** only by a `cicp` tag inside the ICC profile,
  which libvips doesn't read: they load as SDR.

The core has to:

- read the ICC profile's `cicp` tag itself;
- fall back to the ICC profile whenever a CICP value is 2;
- when it re-encodes, remove the source's ICC profile and set all four CICP
  fields itself, because libvips carries the source's colour metadata
  through conversions (LV-13).

### Does libvips read and write PQ and HLG correctly?

**Yes, with workarounds** (Tasks 3, 4, 10):

- PNG 16 bit, AVIF 10 and 12 bit and JPEG XL 16 bit carry PQ and HLG with
  BT.2020 and Display P3 primaries to well under ΔE ITP 1 losslessly.
- Every real HDR sample survives exactly.

The core has to:

- save JPEG XL at 16 bit, because 10 and 12 bit come out dark (LV-1);
- quantise float JPEG XL input to 16 bit before `CICP2scRGB` (LV-2);
- set CICP on the image rather than passing it as options (LV-3);
- set a YCbCr matrix for lossy AVIF (LV-8);
- `autorot` before saving, because JPEG XL orientation is broken (LV-14);
- for HDR JPEG XL with custom primaries, do the matrix and the PQ curve
  itself (LV-5).

### Gain map JPEGs: read, resize, create?

Evidence: Task 5.

- **Reading:** correct (`uhdrload`, `UHDR2scRGB`), but only at the file's
  full boost.
- **Resizing:** only `thumbnail` / `thumbnail_image` resize and crop the
  gain map with the image (LV-18).
- **Creating:** libvips' own path (`uhdrsave` from an HDR image) gives
  libultrahdr's dark base image, a gain map fixed at 49× and BT.709 only
  (LV-16).

**The core makes the SDR base image and a 3-band gain map itself and hands
both to `uhdrsave`**, which writes them unchanged. Gain map JPEGs lose XMP
in libvips (LV-9, LV-21); the core adds it back itself (owner decision).

### Gain map JPEG → PQ/HLG: which headroom?

Evidence: Task 5.

- Converting at the file's full boost is exact (ΔE ITP ≤ 0.27).
- `UHDR2scRGB` can't use any other headroom (LV-17).
- The spike's own gain application with the ISO 21496-1 weight works for
  any headroom; the preview needs it too.

Full boost by default (owner decision, D-2.7). A headroom setting is for the
requirements.

### Resizing HDR in linear light?

**Yes:** `resize` on the scRGB float image keeps values above SDR white and
the average brightness (Task 6).

- Sharp kernels ring below black next to bright highlights. **mitchell** is
  the HDR default.
- `thumbnail` isn't HDR-safe (LV-19), so it's used only for gain map JPEGs.
- When an image is smaller than a fill target, it's left unchanged (owner
  decision).

### Tone mapping?

**libvips has none:** `scRGB2sRGB` clips everything above SDR white, and
libultrahdr's curve is internal and dark (Task 7).

**The core tone-maps in Rust:**

- a knee curve on max(R,G,B): identity up to the knee, then a roll-off to
  the source's peak;
- **knee at 0.75 × SDR white by default, adjustable per output** (owner
  decision);
- the same curve for SDR outputs and for gain map base images;
- it takes 0.1–0.3 s for 36 MP;
- the source's peak comes from MaxCLL, the JPEG XL intensity target (needs
  our own reader, LV-11), the gain map's capacity, or a measured 99.9th
  percentile.

### Metadata and DPI?

Evidence: Task 8.

- `keep` works the same in every format.
- **Removing single fields gives fine control:** GPS can be stripped while
  the rest of EXIF stays, or EXIF cut down to the resolution alone.
- IPTC is written only to JPEG.
- DPI needs EXIF in every format but PNG (LV-22).
- `jpegsave` routes HDR images to `uhdrsave` (LV-20).

### Speed and memory?

Evidence: Tasks 9, 10.

- **Time:** about **6–7 s per 36 MP HDR photo for three outputs** on a
  20-thread desktop (14–21 s on one thread). The full-size JPEG XL encode
  takes 75–80% of it.
- **Memory:** 1.2–1.6 GB peak per image (more on Linux unless glibc's
  malloc arenas are limited).
- **So:** one image at a time, with all threads; the decoded image stays
  lazy.

### Linux, and where libvips comes from?

Evidence: Task 10.

- Fedora 45 packages libvips 8.18.3 and libjxl 0.11.2. With those codecs,
  lossy JPEG XL from an image with an ICC profile is broken (LV-23).
- libvips 8.19.0 built from source gives the same results as on Windows,
  apart from codec version differences.

**The application bundles libvips and its codec libraries on Linux**, built
from pinned sources (owner decision). On Windows it uses the official build.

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

## Task 3: Reference images and round trips

**Answer:** libvips carries PQ and HLG with BT.2020 and Display P3 primaries
correctly in PNG (16 bit), AVIF (10 and 12 bit) and JPEG XL (16 bit and
float), and SDR in every format. Losslessly, the decoded files match the
reference to well under one ΔE ITP. Where libvips fails, it's in specific
places, and the core can avoid all of them:

1. **`jxlsave` with `bitdepth` below 16 writes an image about 64× too dark.**
   Every 10-bit JPEG XL result is broken (ΔE ITP ≈ 500). Use 16 bit or
   float.
2. **`CICP2scRGB` ignores the transfer function for float input.** A float
   JPEG XL with PQ or HLG decodes wrong (ΔE ITP 155–223) unless it's first
   quantised to 16 bit, or decoded by our own code.
3. **Custom primaries (JPEG XL) only work through ICC profiles, and lcms
   with a PQ ICC profile is inaccurate in the shadows** (ΔE ITP mean 2–5.5).
   A lossless file written that way has no CICP fields at all after
   loading. The core needs its own maths for custom primaries.

Each is described below.

### What was run

- `make-refs` writes three scRGB float references to `out/refs/` (1.0 =
  SDR white = 203 nits, libvips' scale for PQ and HLG):
  - `ramp`: grey, 0 to 10× SDR white (top half) and 0 to 1× (bottom half).
  - `patches`: white, the sRGB, Display P3 and BT.2020 primaries, and the P3
    and BT.2020 secondaries, with the largest channel at 1× and at 4× SDR
    white.
  - `detail`: line, checkerboard and zone-plate patterns for Task 6.

  For each it also writes a 16-bit PQ BT.2020 PNG with a `cICP` chunk. The
  spike encodes these itself, with the `png` crate, so the visual reference
  doesn't depend on libvips. exiftool and libvips both read their tags as
  9/16/0/1.
- `roundtrip` encodes `ramp` and `patches` for every row of the plan's
  table, saves, loads, decodes back to scRGB and compares. 196 results.
  - Encoding: `scRGB2CICP` (primaries, transfer function, depth 8 or 16)
    where CICP can describe the target. Otherwise `scRGB2XYZ` → `icc_export`
    with a profile:
    - Adobe RGB, taken from S6;
    - ProPhoto and DaVinci Wide Gamut PQ, taken from S12;
    - libvips' built-in `srgb` and `p3`, for JPEG and WebP, which have no
      CICP.
  - Bit depth comes from the saver's `bitdepth`. Float JPEG XL is the 16-bit
    CICP signal in a float image.
  - "scRGB saved as is" rows let libvips choose.
  - Lossless where the format allows it, then lossy: AVIF Q 60, JPEG XL
    Q 90, JPEG Q 90 (Q 100 stands in for lossless), WebP Q 90.
  - Decoding works the way the core would: `CICP2scRGB` when CICP is
    complete; otherwise the embedded ICC profile (`icc_import` → `XYZ2scRGB`,
    ×10000/203 for a PQ profile); otherwise assume sRGB.
  - The comparison uses the spike's own colour maths (`colour.rs`: matrices
    derived from the primaries' xy, Bradford adaptation for ProPhoto's D50,
    PQ, HLG with the BT.2100 OOTF at 1000 nits, ΔE ITP per BT.2124). It
    compares against what the file *should* hold: the reference clipped to
    the target's gamut and range. Expected clipping, such as SDR highlights
    or out-of-gamut patches, doesn't count as error.
  - "ΔE ITP max" counts pixels of at least 1 nit only. Near black, one
    8-bit step is ΔE ITP 7–25, which says nothing about tagging. The p99 and
    mean cover all pixels.
- Tags are checked with exiftool 13.54 (`cICP` in PNG, `nclx` in AVIF,
  and ICC profile descriptions) and with `jxlinfo` from libjxl 0.12.0 (the
  JPEG XL colour encoding). libjxl's tools are the owner's local install;
  `roundtrip` looks for `jxlinfo` in `JXLINFO`, then on `PATH`, then in
  `C:\soft\libjxl\bin`. The tools are one minor version behind the libjxl
  0.13.0 in libvips, which doesn't matter for reading the header.
- `html` writes `out/index.html`, which shows every result above its
  reference.

The full table is in `out/roundtrip.md` (and `.tsv`). The summary below uses
the lossless results unless it says otherwise.

### Results

| Format | Bits | Transfer × primaries | Tag in the file (exiftool) | ΔE ITP max, ramp / patches | Verdict |
| --- | --- | --- | --- | --- | --- |
| PNG | 16 | PQ, HLG × BT.2020, P3 | `cICP` 9 or 12 / 16 or 18 / 0 / 1 | 0.02 / 0.01 | ✅ |
| PNG | 8, 16 | sRGB × sRGB, P3, BT.2020 | `cICP` 1, 12 or 9 / 13 / 0 / 1 | 8 bit: 1.4 / 1.0; 16 bit: 0.01 / 0.004 | ✅ (SDR PNGs get a `cICP` chunk, not an ICC profile) |
| PNG | 8, 16 | Adobe RGB (ICC) | `iCCP` "Adobe RGB (1998)" | 2.6 / 0.3 | ✅ |
| AVIF | 10, 12 | PQ, HLG × BT.2020, P3 | `nclx` …/0/1 | 10 bit: 0.7–0.8 / 0.5–0.7; 12 bit: 0.2 / 0.1–0.2 | ✅ (lossy: mean 0.6–1.0 / 1.0–3.6) |
| AVIF | 8, 10 | sRGB × sRGB, P3, BT.2020 | `nclx` …/13/0/1 | 8 bit: 1.4 / 1.0; 10 bit: 0.7 / 0.3 | ✅ |
| AVIF | 8, 10 | Adobe RGB (ICC) | ICC "Adobe RGB (1998)" only, no `nclx` | 2.6 / 0.3 | ✅ |
| JPEG XL | **10** | PQ, HLG × BT.2020, P3, custom | 10-bit, Rec.2100 or P3 / PQ or HLG (correct; the pixels are wrong) | **≈ 520–600** | ❌ libvips bug 1 |
| JPEG XL | 16 | PQ, HLG × BT.2020, P3 | 16-bit, Rec.2100 or P3 / PQ or HLG / D65 | 0.02 / 0.01 | ✅ (lossy: mean 0.3 / 0.8) |
| JPEG XL | float | PQ, HLG × BT.2020, P3 | 32-bit float, Rec.2100 or P3 / PQ or HLG / D65 | 0.02 / 0.02 | ⚠️ only through 16 bit (bug 2) |
| JPEG XL | 16 | PQ × DaVinci Wide Gamut (ICC) | lossless: the ICC profile as is; lossy: custom xy / PQ / D65 | 31 / 14 (mean 5.5 / 2.1) | ⚠️ limit 3 |
| JPEG XL | 8 | sRGB × sRGB, P3 | sRGB or P3 / sRGB / D65 | 1.4 / 0.4 | ✅ |
| JPEG XL | 8 | Adobe RGB, ProPhoto (ICC) | lossless: the ICC profile as is; lossy: custom xy / gamma, ProPhoto with a D50 white | 2.6 / 0.3; 3.5 / 1.5 | ✅ |
| JPEG XL | float | scRGB saved as is (linear BT.709) | 32-bit float, sRGB / Linear / D65 | 0.00 / 0.00 | ✅ exact; loads as CICP 1/8 |
| JPEG | 8 | sRGB, Display P3, Adobe RGB (ICC) | ICC "sRGB", "sP3C", "Adobe RGB (1998)" | 2.2–2.6 / 0.6, **8.5**, 1.2 | ✅, with a P3 caveat (below) |
| WebP | 8 | sRGB, Display P3 (ICC) | ICC "sRGB", "sP3C" | 2.2 / 0.03, **8.0** | ✅ lossless; lossy 4:2:0 bleeds at saturated edges |
| PNG, AVIF | 16, 12 | scRGB saved as is | `cICP` / `nclx` 9/16/0/1 | 0.02 / 0.01; 0.2 / 0.2 | ✅ libvips picks PQ BT.2020 itself |

Clipping behaved as expected everywhere:

- SDR targets clip the ramp above 1.0 (32% of its pixels).
- HLG clips above 1000 nits (14%).
- PQ clips nothing.
- Out-of-gamut patches clip to the target's gamut (6–88% of the patch
  pixels, depending on the target).

### libvips bugs and limits found

These are collected, with repro commands, in
[`libvips-issues.md`](libvips-issues.md) (LV-1 to LV-8 here), for analysis
and bug reports once the plan is finished. `jxlinfo` also shows that
libvips leaves the JPEG XL intensity target at libjxl's default (10000 nits
for PQ, 1000 for HLG), see LV-11.

1. **`jxlsave` with `bitdepth` < 16 on 16-bit input (bug).** libvips shifts
   the samples down to the requested depth (`vips_rshift_const1`), sets
   `JXL_BIT_DEPTH_FROM_CODESTREAM` and passes them on as `JXL_TYPE_UINT16`.
   libjxl still reads them as full-range 16-bit values. The file ends up
   holding the 16-bit value divided by 64 and requantised to 10 bits: every
   decoded value is a multiple of 65535/1023. For example, the ramp's 54332
   becomes 13 × 64.06 = 833. The image is black or nearly so, with about
   14 grey levels. 8 bit (from `uchar`) and 16 bit are fine. **The core
   saves JPEG XL at 16 bit or float**, until this is fixed upstream (to be
   reported).
2. **`CICP2scRGB` on float input applies the matrix (and the HLG OOTF) but
   no transfer function.** `jxlload` gives float JPEG XL files as `scrgb`
   images that hold PQ or HLG signal values, plus CICP fields. Decoding
   those directly is off by ΔE ITP 155–223. The spike quantises to 16 bit
   first (`×65535`, `ushort`, `rgb16`, then `CICP2scRGB`); the core should
   do the same, or use its own transfer functions for float.
3. **`CICP2scRGB`'s options don't work** (from the 8.19.0 source).
   `build()` picks the matrix and the transfer LUT from local variables that
   are only filled from the image's CICP fields. So `colour_primaries` and
   `transfer_characteristics` passed as options are ignored, and on an
   image without CICP fields the variables are uninitialised. **The core
   always sets the CICP fields on the image and never passes these
   options.** (`scRGB2CICP` doesn't have this problem; its options work.)
4. **Primaries 2 ("unspecified") are treated as BT.709** by `CICP2scRGB`,
   and transfer 2 as linear. Combined with Task 2's finding that `jxlload`
   reports custom primaries as 2, a custom-primaries JPEG XL decoded through
   CICP alone gets the wrong colours silently. The core falls back to the
   ICC profile whenever primaries or transfer function is 2.
5. **Custom primaries are only reachable through ICC profiles**, since
   `scRGB2CICP` knows only the H.273 codes:
   - With libjxl's DaVinci Wide Gamut PQ profile, lcms gets the shadows
     wrong: about 1.4 nits comes back as 0.6, which gives a ramp ΔE ITP
     mean of 5.5. The wide-gamut patches are within 14.
   - Lossy JPEG XL loads with CICP 2/16 (PQ known). Lossless JPEG XL loads
     with **no CICP fields at all**, so PQ can only be recognised from the
     profile: its `cicp` tag, or libjxl's `…_PeQ` name.

   For HDR with custom primaries, the core should do the matrix and the PQ
   curve itself, and hand libjxl a structured colour encoding (which libvips
   can't do; see Task 4).
6. **`scRGB2CICP` clips after the HLG inverse OOTF, per channel.** An
   out-of-gamut colour going into HLG Display P3 changes a little in
   brightness: BT.2020 blue comes back as 1.187 instead of 1.117, ΔE ITP 4.
   This only affects colours outside the target gamut. It only matters if
   we want gamut mapping rather than clipping.
7. **libvips' built-in `p3` profile is the compact "sP3C"** (red's Z clamped
   from −0.00105 to 0, blue's Z 0.78308 instead of 0.78407). In JPEG and
   WebP that shifts the clipped P3 red corner by ΔE ITP 8.5. Everything
   else is within 0.4. The core should embed a full Display P3 profile, such
   as the one in S11, rather than `p3`.
8. **AVIF from `scRGB2CICP` is encoded as RGB**, because matrix
   coefficients 0 (identity) forces 4:4:4 RGB in AV1. Setting
   `cicp-matrix-coefficients` to 9 (BT.2020) or 1 (BT.709) before
   `heifsave` makes libheif encode YCbCr, with the same `nclx` primaries and
   transfer function (exiftool: 9/16/9/1). On the ramp that was 16–20%
   smaller and at least as accurate (mean ΔE ITP 0.55 against 0.91 for PQ).
   The synthetic images are too small to judge compression properly; Task 9
   uses real images. **The core sets the matrix for lossy AVIF.**
   `heifsave` defaults to 12 bit for 16-bit input.
9. Lossy WebP (4:2:0) and lossy JPEG XL have large *maximum* errors only at
   the edges between saturated patches (WebP up to 95 at a P3 red edge;
   JPEG XL 30–48), with means of 0.6–2.1. That's normal for lossy
   compression of synthetic edges, not a tagging problem.

### What libvips does automatically

- Saving an scRGB float image to PNG or AVIF converts it to **PQ, BT.2020,
  16 bit** (AVIF: 12 bit) and drops any ICC profile. This is in
  `vips__foreign_convert_saveable`, and the results matched (ΔE ITP 0.02).
- Saving it to JPEG XL keeps it as **float, linear BT.709** (CICP 1/8 on
  load), exactly. Whether Chrome shows such a file as HDR is part of
  Checkpoint 2.
- `heifsave` adds a second `colr` box (`nclx` next to ICC) only for HDR
  transfer functions. An SDR AVIF with an ICC profile has no `nclx`.

### Checkpoint 2

Open `spikes/libvips-check/out/index.html` in Chrome on Windows with HDR
on (`pwsh scripts/spike.ps1 make-refs`, `… roundtrip`, `… html` re-create
it). Every HDR result should look like the PQ reference under it, with the
ramp's top half and the 4× patches above SDR white. Every SDR result should
look normal, with highlights clipped to white. The 10-bit JPEG XL rows are
expected to be black.

**Owner's check (2026-12-15): the page looks right in Chrome on Windows.**

## Task 4: Real samples through the round trip

**Answer:** The real samples confirm Task 3. Lossless PNG, AVIF and JPEG
XL with the source's own transfer function and primaries reproduce every
CICP sample exactly, or to within rounding when the bit depth goes down.
Transparency survives everywhere except JPEG. Two new problems matter for
the core:

1. **Colour metadata from the source follows the pixels through
   `CICP2scRGB` / `scRGB2CICP`.** That covers the ICC profile, and any CICP
   field not passed as an option, such as the matrix coefficients. If the
   output's primaries differ from the source's, the file gets the wrong
   profile: S6 (Adobe RGB) saved as CICP sRGB becomes an AVIF or JPEG XL
   that says Adobe RGB (LV-13).
2. **JPEG XL doesn't store orientation in the codestream.** A file saved
   with EXIF orientation 6 loads sideways (LV-14).

### What was run

`samples` (`pwsh scripts/spike.ps1 samples`, 74 s on the dev machine, most
of it AVIF encoding of the 4K S7):

- Load each sample and decode it to scRGB the way the core would (Task 3's
  `decode`).
- Save it in every format that can hold the same transfer function and
  primaries:
  - HDR CICP (S3, S4, S7): PNG 16; AVIF 10 and 12; AVIF 10 YCbCr; JPEG XL
    16 and float.
  - SDR with H.273 primaries (S11, S14): PNG, AVIF and JPEG XL with CICP;
    JPEG and WebP with the source's ICC profile (or `srgb`).
  - ICC-only sources (S6 Adobe RGB, S12 ProPhoto): every format, with the
    source's own profile.
  - S12 DaVinci Wide Gamut PQ: only JPEG XL can carry it.
- Load each result, decode it again, and compare with the first decode.
- For S14, also compare the alpha band as stored in each file.
- For orientation, shrink S10 rotated (EXIF orientation 6) to a quarter with
  `resize`, which keeps the metadata, and save it to every format two ways:
  as loaded, and after `autorot`. Then reload it, check what libvips and
  independent tools (exiftool, `jxlinfo`) see, and whether `autorot` gives
  an upright image.
- `out/samples.md` and `out/orientation.md` have the full tables, and
  `out/index.html` shows every result over its original.

### Results (lossless unless it says otherwise)

| Sample | Outputs | ΔE ITP max / mean | Notes |
| --- | --- | --- | --- |
| S3 AVIF, PQ BT.2020, 10-bit | PNG 16, AVIF 10 and 12, JPEG XL 16 and float | 0.00 / 0.00 (float 0.02) | The 10-bit source survives 10-bit AVIF exactly. |
| S4 JPEG XL, PQ BT.2020, 16-bit | PNG 16, JPEG XL 16 and float | ≤ 0.02 / 0.00 | |
| | AVIF 10, 12 | 0.96 / 0.49; 0.23 / 0.12 | Rounding to 10 or 12 bit. |
| S7 PNG, PQ BT.2020, 16-bit, 4K | PNG 16, JPEG XL 16 and float | ≤ 0.01 / 0.00 | |
| | AVIF 10, 12 | 0.81 / 0.28; 0.23 / 0.11 | |
| S6 JPEG, Adobe RGB (ICC), 8-bit | PNG 8, AVIF 8, JPEG XL 8, WebP (ICC) | 3.7 / 0.10 | lcms float → 8 bit → float. |
| | JPEG Q 100 | 13.9 / 0.34 | |
| S11 JPEG, Display P3 (ICC), 8-bit | PNG 8 (CICP 12/13) | 1.2 / 0.21 | Decoded via CICP, against the source's ICC decode. |
| | AVIF 8, JPEG XL 8, WebP | 0.00 / 0.00 | Decoded via the **source's ICC profile, which leaked into the file** (LV-13). |
| S12 JPEG XL, ProPhoto (ICC), 16-bit | PNG 16, JPEG XL 16, AVIF 10 | 4.1–4.8 / 0.48–0.52 | lcms at 16 bit is not exact. |
| | JPEG, WebP (8 bit) | 24 / 2.7; 8.2 / 1.3 | ProPhoto at 8 bit bands. |
| S12 JPEG XL, DaVinci WG PQ (ICC) | JPEG XL 16 | 62 / 3.3 | LV-5 again: lcms with a PQ profile. |
| S14 PNG, RGBA, no colour information | PNG, AVIF, JPEG XL, WebP (lossless and lossy) | 0.00 / 0.00 | Alpha kept: exact, lossy AVIF within 5/255. |
| | JPEG | 0.00 / 0.00 on colour | **Alpha dropped**; flattened onto black, so the black icon becomes an all-black square. |

Lossy results (AVIF Q 60, JPEG XL Q 90, JPEG Q 90, WebP Q 90) average
ΔE ITP 1.1–2.0 for JPEG XL and 1.8–4.2 for the others. The largest errors,
50–170, are in small, saturated, bright reds in the Lightroom samples,
where chroma subsampling and quantisation hit hardest. Picking quality
settings is for the requirements and Task 9, not a libvips problem.

### Colour metadata leaks into the output (LV-13)

`CICP2scRGB` and `scRGB2CICP` change the pixels but keep the image's
metadata. Only `scRGB2CICP` rewrites the four `cicp-*` fields, and only
from its options or, for options not passed, from the **source's** fields.
So:

- The **ICC profile** of the source stays attached. Savers then use it:
  - PNG writes `iCCP` next to `cICP`. Browsers follow `cICP`, but tools
    that read only ICC don't.
  - SDR AVIF writes only the ICC profile; `heifsave` adds an `nclx` box
    next to an ICC profile only for PQ or HLG.
  - SDR JPEG XL gives the ICC profile priority over CICP.

  Repro: S6 (Adobe RGB) → `icc_import` → `XYZ2scRGB` → `scRGB2CICP`
  (BT.709, sRGB) → save. The PNG says Adobe RGB and BT.709, the AVIF says
  only Adobe RGB, and the JPEG XL says custom Adobe RGB primaries (checked
  with exiftool and `jxlinfo`). That gives wrong colours everywhere except
  in browsers showing the PNG. In this task's results it was harmless only
  because every output kept the source's primaries: S7's AVIF and JPEG XL
  carry its PQ profile, and S11's carry "Display P3".
- **Matrix coefficients** come from the source: S3's lossy AVIF outputs are
  YCbCr with matrix 9 (S3's own), while S7's (matrix 0 in the source) are
  RGB. That's why S3's "RGB" and "YCbCr" AVIFs came out identical.

**The core removes `icc-profile-data` (and the `clli-*` fields, if the
brightness changed) and sets all four `cicp-*` fields itself whenever it
changes an image's colour encoding.**

### Transparency

- libvips carries alpha correctly through the colour operations:
  `sRGB2scRGB` scales it to 0–1, and `scRGB2CICP` scales it back to 0–255
  or 0–65535.
- PNG, AVIF, JPEG XL and WebP keep it, lossless and lossy.
- `jpegsave` silently flattens the image onto black. **The core must
  flatten onto a background it chooses** (a setting of the output) before
  saving JPEG, or warn.

### Orientation (S10)

| Format | Saved | Loads as | `orientation` after load | In the file | After `autorot` |
| --- | --- | --- | --- | --- | --- |
| JPEG | as loaded | 768×1020 | 6 | EXIF 6 | upright ✅ |
| PNG | as loaded | 768×1020 | 6 | EXIF 6 (`eXIf`) | upright ✅ |
| WebP | as loaded | 768×1020 | 6 | EXIF 6 | upright ✅ |
| AVIF | as loaded | 1020×768 | 1 | `irot` 3 **and** EXIF 6 | upright ✅ (libheif applies `irot` on load) |
| JPEG XL | as loaded | 768×1020 | 1 | EXIF 6, but codestream orientation 1 | **sideways** ❌ |
| all | after `autorot` | 1020×768 | 1 | EXIF 1 | upright ✅ |

- libvips reads EXIF orientation but doesn't apply it on load (Task 2).
  JPEG, PNG and WebP keep it as EXIF.
- `heifsave` turns orientation into an `irot` box, and `heifload` applies
  it. The AVIF still carries the stale EXIF orientation 6. A viewer that
  applied both would rotate twice; browsers use `irot` only.
- `jxlsave` copies EXIF but doesn't set the JPEG XL codestream's
  orientation, which is what JPEG XL readers (libvips, libjxl, browsers) go
  by. The file loads sideways (LV-14).
- **The core applies `autorot` before saving** (and writes orientation 1).
  That's correct in every format, and simplest. Whether Chrome honours EXIF
  orientation in PNG and WebP is part of the visual check: the page's
  orientation section shows every file.

`samples/README.md` said the rotated S10 should look "Portrait when shown
correctly". Its pixels are portrait (3072×4080), so orientation 6 shows it
as landscape. The README now says so.

## Task 5: Gain map JPEGs

**Answer:** libvips reads gain map JPEGs correctly and can write them, but
its HDR → gain map JPEG path goes through libultrahdr's built-in defaults,
which don't fit Light Accretor. **The core should make the SDR base image
and the gain map itself and hand both to `uhdrsave`.** That works: libvips
writes our base image, gain map and metadata unchanged.

- **Reading.** `UHDR2scRGB` matches the spike's own ISO 21496-1 gain
  application within ΔE ITP mean 0.01–0.05. It **always applies the full
  boost**, the file's maximum headroom: there's no option for the display's
  headroom. Rendering for a given headroom (the ISO 21496-1 weight) is easy
  to do ourselves; the spike does it.
- **Resizing.** `thumbnail` resizes, crops and rotates the gain map along
  with the image. `resize`, `extract_area` and `autorot` don't: they keep
  the original gain map. After `resize` that only wastes bytes, but after a
  crop the gain map no longer lines up.
- **Creating from PQ/HLG with libultrahdr** (`uhdrsave` of an scRGB image):
  - the base image is tone-mapped with a Reinhard curve that puts SDR white
    at **50% linear**, so it's dark;
  - the gain map always spans 1–49.26× (the PQ peak over 203 nits), and
    `max_content_boost` is ignored;
  - wide-gamut colours are clipped to BT.709.
- **Gain map JPEG → PQ/HLG:** exact (ΔE ITP ≤ 0.27 losslessly), at the full
  boost: S5 peaks at 709 nits, S8 at 1018.

### What was run

`gainmap` (`pwsh scripts/spike.ps1 gainmap`) writes `out/gm/`,
`out/gainmap.md` and a section of `out/index.html`. S9 (an iPhone /
ISO 21496-1-only file) is still missing, so only S5 (Lightroom: 3-channel
gain map at full size, with offsets and gamma) and S8 (Pixel: 1-channel gain
map at a quarter of the size) were tested.

### Reading (S5, S8)

| Sample | Gain map | Metadata | HDR peak (`UHDR2scRGB`) | Own gain application vs `UHDR2scRGB` |
| --- | --- | --- | --- | --- |
| S5 | 800×450, 3 bands | max boost 4.54/4.51/4.44, min 0.63–0.69, gamma 0.42–0.46, offsets 1/64, capacity 1–3.5 | 3.49× SDR white (709 nits) | ΔE ITP max 0.16, mean 0.01 |
| S8 | 505×505, 1 band | max boost 5.36, min 1, gamma 1, offsets 0, capacity 1–5.36 | 5.01× (1018 nits) | ΔE ITP max 0.28, mean 0.05 |

- **Headroom:** `UHDR2scRGB` has no option. It applies weight 1 (the full
  `max_content_boost`), whatever the display. With the ISO 21496-1 weight
  for a 2× display, the spike's own rendering peaks at 1.8× (S5, weight
  0.55) and 1.95× (S8, weight 0.41). The core needs this for the preview
  (Task 7) and for converting to PQ/HLG with a chosen headroom (an open
  question in the brief).
- `UHDR2scRGB` decodes the base through its ICC profile (both samples are
  Display P3). It applies a 3-band gain in the base's gamut and a 1-band
  gain in BT.709, which gives the same result when the offsets are 0. It
  scales the gain map up to the image size with a linear kernel.

### Resizing (S5, S8; `uhdrsave` Q 90; compared with the original's HDR resized the same way)

| Method | Gain map in the result | HDR look, ΔE ITP mean (S5 / S8) |
| --- | --- | --- |
| No resize, saved again (baseline) | original | 2.6 / 0.5 |
| `thumbnail_image` to 400 wide | resized with the image (S8 keeps scale factor 4: 89×89 for 400×400) | 4.2 / 4.6 |
| `thumbnail_image`, `linear` | same | 4.2 / 4.3 |
| `resize` | **the original, full size** (S5: 800×450 behind 400×225; `gainmap-scale-factor` reads 1) | 4.3 / 4.3 |
| `resize`, then the gain map resized by hand and set as `gainmap` | resized | 4.2 / 4.5 |
| `thumbnail_image` 300×300, crop centre | cropped with the image | 3.7 / 5.3 |
| `resize` + `extract_area` | **the original, uncropped** | **11.7** (p99 89) / 4.9 |

- Only `thumbnail` and `thumbnail_image` (in `thumbnail.c`) know about gain
  maps. `resize`, `extract_area`, `autorot`, `rot` and the like keep the
  original gain map:
  - after a resize the look survives, because viewers stretch the gain map
    over the image, but the file carries a gain map larger than the image;
  - after a crop, the gain map no longer lines up (S5's p99 is 89). S8's
    crop is almost the whole image, so it doesn't show there.
- The extra error over the baseline (about 2 for S5, about 4 for S8) comes
  from a few high-contrast edges. Kernels and the order of operations differ
  between resizing the SDR base and gain map, and resizing the HDR image.
  Whether it's visible is for Checkpoint 3.
- **The core uses `thumbnail_image` for gain map JPEGs**, or resizes and
  crops the gain map itself with the same geometry and sets it as
  `gainmap` on a copy.

### Creating a gain map JPEG from PQ/HLG with libultrahdr

`uhdrsave` of an scRGB (or CICP PQ/HLG) image hands libultrahdr linear
BT.709 half floats, with no SDR image. libultrahdr 2.0.2 then does
everything itself (`jpegr.cpp`):

- **Base image:** a global Reinhard curve on max(R, G, B) with headroom
  10000/203 = 49.26, about `y / (1 + y)`. Measured on the ramp: source
  0.5 / 1 / 2 / 4 / 8× SDR white → base 0.33 / **0.50** / 0.67 / 0.80 / 0.89.
  SDR white ends up at half brightness, so the whole SDR picture is darker
  than a normal SDR export.
- **Gain map:** libultrahdr forces its fast one-pass method whenever it
  tone-maps itself, and that method fixes `max_content_boost` at
  49.26 (10000/203) and `min_content_boost` at 1, whatever the content.
  The `max_content_boost` option only reaches the two-pass method, so it
  has no effect. `peak_brightness` only changes `hdr-capacity-max`
  (1000 nits → 4.93).
  - Consequence: with capacity max 49.26, a display with 4× headroom
    applies only log2(4)/log2(49.26) = 36% of the gain. Highlights are much
    dimmer than intended unless `peak_brightness` is set to the content's
    peak.
- **Gamut:** BT.709 only. Display P3 and BT.2020 patches are clipped:
  ΔE ITP mean 1.1 against the source clipped to BT.709, but 32 against the
  unclipped source.
- **Other options:**
  - `gainmap_scale_factor` works (1: ramp mean 0.81, max 3.6; 2: mean 1.35,
    max 35; 4: mean 1.9, max 51).
  - The gain map is always 1 band.
  - Q defaults to 75.
- Real PQ sources (S3, S4) come out with ΔE ITP mean 6.3–7.0 (p99 23–25)
  against their sources.
- Re-encoding a gain map JPEG through scRGB (S5, S8 → `UHDR2scRGB` →
  `uhdrsave`) goes through the same path (mean 3.1 / 3.9). The old gain map
  fields left on the image make no difference.

### Creating a gain map JPEG with our own base image and gain map

`uhdrsave` of an SDR image that carries a `gainmap` image and the
`gainmap-*` fields writes them as given; libultrahdr only packages them. The
spike's prototype (`own_gainmap`):

- **Base:** the source clipped to Display P3, sRGB transfer function,
  8 bit, with S11's Display P3 profile. The clipping stands in for the tone
  mapping that Task 7 will choose.
- **Gain:** log2((HDR + 1/64) / (SDR + 1/64)), either per channel in
  Display P3 (3 bands) or on luminance (1 band), full resolution, gamma 1,
  min/max boost from the image, capacity max = max boost, `use_base_cg` 1,
  Q 90.

| Source | 3-band gain map: HDR vs source (clipped to P3) | 1-band gain map | SDR base vs source clipped to P3 |
| --- | --- | --- | --- |
| ramp | ΔE ITP max 3.2, mean 0.45 (max boost 9.86) | same | max 3.0, mean 0.49 |
| patches | max 3.2, mean 0.72 (max boost 5.3/4.3/4.0) | **max 68, mean 10.2** | max 2.6, mean 0.46 |
| S3 | max 66, p99 10.7, mean 2.4 (max boost 3.7) | p99 22, mean 3.7 | max 66, mean 2.4 |
| S4 | max 62, p99 9.7, mean 2.3 | p99 22, mean 3.6 | max 62, mean 2.2 |

- The metadata comes back exactly as written. The Display P3 profile stays
  on the base, and the HDR rendition keeps P3 colours.
- The HDR error is about the base image's own JPEG error. The gain map adds
  almost nothing on top.
- **A 1-band gain map can't restore colours whose SDR channels were
  clipped:** the saturated patches shift in hue (mean 10). The core should
  use a 3-band gain map, or a tone mapping that keeps hue in the base.
- So the core has full control over the base image's look (Task 7), its
  gamut (P3 instead of BT.709), the gain map's range (the content's real
  peak instead of 49×) and `hdr-capacity-max`.

### Gain map JPEG → PQ / HLG (S5, S8)

`UHDR2scRGB` (full boost), then `scRGB2CICP` (BT.2020), lossless:

| Output | S5 (peak 709 nits) | S8 (peak 1018 nits) |
| --- | --- | --- |
| AVIF 12 bit PQ / HLG | ΔE ITP max 0.23 / 0.23 | 0.25 / 0.27 (HLG clips 0.3% above 1000 nits) |
| JPEG XL 16 bit PQ / HLG | 0.02 / 0.01 | 0.02 / 0.01 |
| PNG 16 bit PQ | 0.02 | 0.02 |

- The headroom used is the file's full `max_content_boost` (S8:
  5.36 → 1018 nits), because `UHDR2scRGB` has no other option. Choosing a
  different headroom (the brief's open question) needs our own gain
  application.
- No gain map fields end up in AVIF, JPEG XL or PNG files. Only `uhdrsave`
  uses them.

### Also found

- **rs-vips changes images in place.** Operations like `resize` come from
  libvips' operation cache, so two identical calls return the same image
  object, and rs-vips' `set_*` and `remove` change that shared object for
  every holder. The spike's first resize test did exactly that and showed a
  gain map on an image that never had one. `copy()` is never cached
  (`VIPS_OPERATION_NOCACHE`), so **the core changes metadata only on a fresh
  `copy()`** (RV-2).
- LV-9 (XMP lost) has a cause: `uhdrload` decodes the base JPEG block that
  libultrahdr returns (`uhdr_dec_get_base_image`), and restores only EXIF
  and ICC.

### Checkpoint 3

The "Gain map JPEGs" section of `out/index.html`. Check it in Chrome **with
HDR on** (each gain map JPEG over its reference: S5/S8 original over
libvips' PQ rendition; created files over the PQ source) and **with HDR off
or on an SDR display** (the base image alone should look like a normal SDR
picture). libultrahdr's own base images are expected to look dark; ours are
expected to look normal but with clipped highlights, since there's no tone
mapping yet.

**Owner's check (2026-12-15): the page looks right in Chrome on Windows.**

## Task 6: Resizing HDR images

**Answer:** `resize` on an scRGB float image is correct for HDR with every
kernel except `nearest`:

- values above SDR white survive;
- fine detail keeps its average brightness (within 0.1%);
- the total light is preserved.

The sharp kernels (lanczos3, mks2013, mks2021, cubic, lanczos2) ring
strongly around bright HDR highlights: next to a 10× highlight they go
**below black**. **mitchell** rings least short of plain `linear`, and is
the candidate default for HDR. `thumbnail_image` is not safe for HDR
inputs. **The core resizes with `resize` (and `extract_area` /
`smartcrop`) in scRGB, after `autorot`, and uses `thumbnail` only for gain
map JPEGs (Task 5).**

`resize` (`pwsh scripts/spike.ps1 resize`) writes `out/resize.md`, and
`out/index.html` gets a "Resize kernels" section.

### Kernels (scRGB float, `resize`)

Test images:

- `detail` from Task 3: 1-px lines 0/1 and 0/4, a 1-px checkerboard
  0.2/1, a zone plate 0–4;
- `highlights`: an 8×8 square and a 1-px line at 10× SDR white on a 0.18
  grey.

Scales 0.5, 0.3 and 0.125.

| Kernel | Detail: change in average brightness | Highlights: peak at 0.5 / 0.3 | Darkest pixel next to a highlight (grey is 0.18) at 0.5 / 0.3 | Below black? |
| --- | --- | --- | --- | --- |
| nearest | −100% to +100% (aliasing) | 10 / 10 | 0.18 / 0.18 | no |
| linear | ±0.1% | 10.0 / 10.0 | 0.18 / 0.18 | no |
| cubic | 0.0% | 10.2 / 11.4 | −0.17 / −0.16 | **yes** |
| mitchell | 0.0% | 10.2 / 10.7 | 0.06 / 0.11 | no |
| lanczos2 | 0.0% | 10.2 / 11.5 | −0.24 / −0.17 | **yes** |
| lanczos3 | 0.0% | 10.2 / 12.5 | −0.48 / −0.46 | **yes** |
| mks2013 | 0.0% | 10.8 / 13.5 | −0.46 / −0.74 | **yes** |
| mks2021 | 0.0% | 10.2 / 12.0 | −0.37 / −0.29 | **yes** |

- No kernel produced NaN or infinite values, and every kernel but
  `nearest` keeps the total light (energy 0.999–1.000).
- **Ringing:** around a highlight 10× brighter than its surroundings,
  every kernel with negative lobes undershoots below zero. The size of the
  dip scales with the highlight, so it's much worse than in SDR. Saved as
  PQ, HLG or sRGB, these negative values clip to black, giving dark rings
  around bright highlights.
  - `mitchell` stays positive (darkest 0.06 against the grey 0.18) and
    overshoots little.
  - `linear` doesn't ring at all, but blurs (at 0.125 the 8×8 square peaks
    at 5.7 instead of 8.0).
  - Candidate default for HDR: mitchell; lanczos3 stays an option for SDR.
    The requirements decide which kernels to offer (an open question in the
    brief). The visual check is the page's kernel section.
- **Resizing signal values instead of linear light** (lanczos3, 0.5): the
  detail quadrants lose 23–95% of their brightness for PQ, 28–88% for HLG,
  and 14–89% for 8-bit sRGB. Fine detail goes much darker. Resizing must
  happen in linear light.

### `thumbnail_image` vs `resize`

Each input shrunk to half its width, compared with "decode to scRGB, then
`resize`":

| Input | `thumbnail_image` default | `linear: true` |
| --- | --- | --- |
| scRGB float | **8-bit sRGB**, peak 1.0: HDR clipped | **8-bit sRGB**, peak 1.0 |
| PQ BT.2020 16 bit (CICP), `detail` | resizes PQ signal values: ΔE ITP mean 107 | correct: 16-bit PQ, ΔE ITP 0.00 |
| S7 (PQ, cICP) | mean 0.14, max 592 at edges | mean 0.02 (max 482: negative ringing clipped by the PQ re-encode) |
| S12 ProPhoto 16 bit (CICP 2/2 + ICC) | 16 bit, signal values | **not linear**: CICP 2/2 counts as CICP, and `CICP2scRGB` passes transfer 2 through (LV-4), ΔE ITP mean 0.68 both ways |
| Float PQ JPEG XL (CICP) | float, signal values | **8-bit sRGB**, broken (peak 0.83, mean 89): `CICP2scRGB` skips the transfer function (LV-2), and the re-encode treats float as depth 8 |

`thumbnail` (from `thumbnail.c`):

- turns anything that isn't CICP into sRGB or B_W, at 8 bit;
- re-encodes CICP images at 16 bit only if the input was `ushort`;
- ICC imports always export at depth 8.

It's built for SDR thumbnails. For HDR it only works for 16-bit CICP input
with `linear: true` (LV-19).

### Fits

Fits made with plain operations on the decoded scRGB image after `autorot`,
next to the same fits with `thumbnail_image` and `size: down`:

| Fit | S7 3840×2160 | S10 rotated (upright 4080×3072) | S14 24×24 | S14 cropped to 24×12 |
| --- | --- | --- | --- | --- |
| Box 1000×1000 | 1000×563 | 1000×753 | 24×24 | 24×12 |
| Long edge 1000 | 1000×563 | 1000×753 | 24×24 | 24×12 |
| 25% | 960×540 | 1020×768 | 6×6 | 6×3 |
| Fill 500×500, crop centre | 500×500 | 500×500 | 24×24 | **24×12** |
| Fill 500×500, crop attention (`smartcrop`) | 500×500 | 500×500 | 24×24 | **24×12** |

- Both ways give the same sizes. `size: down` (and the plain path's
  `min(scale, 1)`) never enlarges.
- `thumbnail` rotates by EXIF orientation *before* applying the box. The
  plain path has to `autorot` first, as the core will.
- `smartcrop` with `attention` works on scRGB float (S7: a 300×300 crop
  around (150, 371) of a 960×540 image).
- When an image is smaller than a "fill" target, both ways return it
  unchanged (24×12 for 500×500) rather than cropping it to the target's
  shape (12×12). **Owner decision (2026-12-15): that's correct.** An image
  that already fits inside the target isn't changed.
- The plain path's scRGB result still carries the source's CICP fields and
  ICC profile (LV-13); the core removes them before encoding.

## Task 7: Tone mapping (HDR → SDR)

**Answer:** libvips has no tone mapping: `scRGB2sRGB` clips everything
above SDR white. libultrahdr's tone mapper can't be called on its own. It
only runs inside `uhdrsave` from scRGB, and it's a one-line Reinhard curve
that the spike reproduces exactly. **The core does tone mapping itself, in
Rust, on a memory buffer, and uses the same curve for SDR outputs and for
the base images of gain map JPEGs (Task 5's own-base path).** It's fast:
0.1–0.3 s for 36 MP. The open question for Checkpoint 4 is the curve's
character. The candidates are on the page.

`tonemap` (`pwsh scripts/spike.ps1 tonemap`, 15 s) writes `out/tm/` and
`out/tonemap.md`, and `out/index.html` gets a "Tone mapping" section.

### libvips and libultrahdr

- `scRGB2sRGB` on the ramp: 0.5× SDR white → 187, and everything from 1×
  up → 255. `vips -l` lists no tone mapping operation; `tonelut` is a tone
  curve for Lab images.
- libultrahdr's tone mapper (`globalTonemap` in `jpegr.cpp`) is internal:
  not in its public API, and not exposed by libvips except as the base image
  of `uhdrsave` from scRGB. It's Reinhard on max(R,G,B), keeping hue:
  `y (1 + y / H²) / (1 + y)` with H = 10000/203 = 49.26 for linear and PQ
  input (1000/203 for HLG). The spike's reimplementation matches real
  libultrahdr base images within ΔE ITP mean 0.5–2.1 (ramp, patches, S3,
  S4, S7; S13 5.1, mostly JPEG detail at 1600 wide).
- That curve puts SDR white at 0.50 and 4× at 0.80, so libultrahdr's base
  images are dark: mean luminance 0.17 against 0.27 for plain clipping (S3).

### Curves tried

All work on max(R,G,B) and scale R, G and B by the same factor, so hue and
saturation are kept. Colours outside sRGB are then clipped by `scRGB2sRGB`;
gamut mapping is a separate question. SDR value of a grey at
0.5 / 1 / 2 / 4 / 8× SDR white:

| Curve | 0.5× | 1× | 2× | 4× | 8× | Notes |
| --- | --- | --- | --- | --- | --- | --- |
| Clip (`scRGB2sRGB`) | 0.50 | 1.00 | 1.00 | 1.00 | 1.00 | Highlights lost |
| Reinhard, H 49.26 (libultrahdr) | 0.33 | 0.50 | 0.67 | 0.80 | 0.89 | Everything darker, low contrast |
| Reinhard, H = source peak (10×) | 0.34 | 0.51 | 0.68 | 0.83 | 0.96 | The same, peak → white |
| BT.2390 EETF, peak 10× → 203 nits | 0.47 | 0.70 | 0.88 | 0.98 | 1.00 | Shadows kept; the knee starts well below SDR white |
| BT.2390 EETF, peak 5× → 203 nits | 0.50 | 0.78 | 0.96 | 1.00 | 1.00 | |
| **Knee at 0.75, roll-off to the peak (10×)** | **0.50** | **0.88** | **0.96** | **0.98** | **1.00** | The SDR range untouched up to 0.75; only highlights compressed |

- **BT.2390** (ITU-R BT.2390 EETF, from the source's peak down to 203 nits,
  in PQ) keeps shadows and midtones exactly. But for a 10× peak its knee
  starts at about 0.45× SDR white, so SDR white itself comes out at 0.70.
- **Knee** is the spike's own: identity up to `k` = 0.75 × SDR white, then
  extended Reinhard on the excess, with slope 1 at the knee and the source's
  peak → white. It's closest to "an SDR export of the same photo": SDR
  content stays as it is, and highlights roll off instead of clipping.
- Mean luminance of the SDR results (S3 / S7): clip 0.27 / 0.24, knee
  0.26 / 0.24, BT.2390 0.25 / 0.24, Reinhard (peak) 0.18 / 0.18,
  libultrahdr 0.17 / 0.17.

### Speed (S13, 7360×4912, Rust over a memory buffer)

| Step | Time |
| --- | --- |
| Load (`jxlload`), decode to scRGB, copy into a Rust buffer | 0.67 s |
| Reinhard, 1 thread | 0.11 s |
| Knee, 1 thread | 0.09 s |
| BT.2390, 1 thread | 3.4 s (two PQ conversions per pixel) |
| BT.2390, 20 threads | 0.29 s |
| Reinhard from libvips arithmetic (`maxpair`, `linear`, `divide`, `multiply`), evaluated to memory | 0.62 s |
| BT.2390 (20 threads), back to libvips, `scRGB2sRGB`, JPEG Q 90 | 0.65 s |

- A tone curve on max(R,G,B) is cheap in Rust. BT.2390's PQ round trip is
  the only costly part, and a 1D lookup table on max(R,G,B) would remove it.
- Building curves from libvips arithmetic is possible and stays lazy, but
  it's slower here and awkward for anything with a knee. The core can map
  over the buffer between `CICP2scRGB` (or `UHDR2scRGB`) and the encoder,
  or write a libvips-style per-tile function later (Task 9 measures memory).

### Inputs the tone mapping option needs

The source's **peak brightness**, which sets where the curve puts white:

| Source | MaxCLL in the file | Measured max of max(R,G,B), BT.2020 (BT.709) | 99.9th percentile |
| --- | --- | --- | --- |
| S3 (AVIF) | 704 nits | 751 (778) nits | 3.49× |
| S4 (JPEG XL) | – (intensity target 704, not exposed: LV-11) | 714 (759) nits | 3.50× |
| S7 (PNG) | 562 nits | 514 (672) nits at 1600 wide | 0.91× |
| S13 (JPEG XL) | – (intensity target 604) | 938 nits at full size, 553 at 1600 wide | 0.99× |

- MaxCLL is defined on the source's own RGB. Measured that way it agrees
  with the file within 10% for S3. Measuring in BT.709 overstates
  saturated colours.
- **Measuring needs care.** A few small speculars set the maximum: S7's
  99.9th percentile is 0.91× SDR white, but its maximum is 3.3×. Resizing
  first changes the maximum too (S13: 938 → 553 nits). The peak should be
  measured on the full-size image. A tone mapper that maps the absolute
  maximum to white makes such images dimmer than they need to be; a high
  percentile, or MaxCLL when present, is the better input.
- Sources, in order: `clli-max-content-light-level` (PNG `cLLI`, AVIF
  `clli`), the JPEG XL intensity target (needs our own reader, LV-11), a
  gain map's `hdr-capacity-max` × SDR white, and otherwise measured.
- For gain map JPEG outputs, the same peak sets `max_content_boost` and
  `hdr-capacity-max` (Task 5).

### Checkpoint 4

**Owner decision (2026-12-15):** the knee curve at 0.75 looks best. The
knee position becomes a setting the photographer can adjust (an output
setting in the UI), so the SDR rendering follows their intent; 0.75 is the
default.

What was shown:

The "Tone mapping" section of `out/index.html` shows, for the ramp, the
patches, S3, S4, S7 and S13:

- libultrahdr's base image;
- clip;
- Reinhard with libultrahdr's headroom;
- Reinhard with the source's peak;
- BT.2390;
- knee;
- the HDR source as PQ.

The owner compares them with HDR off (or on an SDR display) and picks a
direction: the knee position, or BT.2390, or something else. This replaces
the brief's open question "tone mapping method".

## Task 8: Metadata and DPI

**Answer:** `keep` works as documented and the same way in every format,
with two format limits: IPTC is written only by JPEG, and JPEG XL keeps
its ICC profile inside the codestream. The core gets fine control by
**removing individual metadata fields** before saving: libvips rebuilds
EXIF from the `exif-ifdN-*` fields, so GPS can be removed while the rest
of EXIF stays, and EXIF can be cut down to just the resolution.

Several things need the core's care:

- **Orientation:** without EXIF, JPEG, PNG and WebP come out sideways.
  JPEG XL is always sideways (LV-14). → `autorot` before saving.
- **DPI:** JPEG, WebP, AVIF and JPEG XL store DPI only in EXIF. libvips'
  JPEG writer writes no JFIF header, and the WebP and AVIF loaders don't
  read the EXIF resolution back (LV-22).
- **`jpegsave` of an HDR image** (scRGB, CICP PQ/HLG, or anything with gain
  map fields) is routed to `uhdrsave` and becomes a libultrahdr gain map
  JPEG (LV-20).
- **Gain map JPEGs lose XMP** on load and on save, and `uhdrsave` fails if
  `keep` excludes the gain map (LV-9, LV-21).

`metadata` (`pwsh scripts/spike.ps1 metadata`) writes `out/md/` and
`out/metadata.md`. Everything is checked with exiftool 13.54.

### `keep` (what's in the file)

Sources:

- S10 rotated, a quarter size: EXIF with 10 GPS tags and orientation 6,
  XMP, ICC sRGB.
- S6 with IPTC: S6 plus IPTC keywords and a by-line, added with exiftool.
  S6 itself has a Photoshop APP13 block but no IPTC records.
- S7: HDR PNG with EXIF, XMP, ICC and cICP.

| keep | JPEG | PNG | WebP | AVIF | JPEG XL |
| --- | --- | --- | --- | --- | --- |
| none | nothing | nothing | nothing | nothing | nothing |
| exif | EXIF (incl. GPS, orientation) | EXIF (`eXIf`) | EXIF | EXIF | EXIF |
| xmp | XMP | XMP | XMP | XMP | XMP |
| iptc | IPTC + Photoshop APP13 | **nothing** | **nothing** | **nothing** | **nothing** |
| icc | ICC | ICC | ICC | ICC | (in the codestream; exiftool can't see it, `jxlinfo` can) |
| other | nothing | nothing (S7's PNG text chunks aren't kept) | nothing | nothing | nothing |
| all | all of the above | EXIF, XMP, ICC | EXIF, XMP, ICC | EXIF, XMP, ICC | EXIF, XMP |

- The counts match the source exactly: for example, S10 has 74 EXIF tags
  (10 of them GPS) before and after.
- **IPTC exists only in JPEG.** Other formats drop it, even with
  `keep: all`. Photographers' captions, keywords and copyright usually also
  live in XMP (IPTC Core), which every format keeps.
- PNG text chunks (S7's "Software: HDRFrame") are **not** kept, even with
  `keep: all`. Not important for Light Accretor.
- **S7 saved as JPEG is a gain map JPEG.** `jpegsave` passes scRGB images,
  CICP PQ/HLG images and images with gain map fields to `uhdrsave`
  (`jpegsave.c`). It writes ICC "Display P3 Gamut with sRGB Transfer"
  (libultrahdr's) even with `keep: none`, and drops XMP (LV-20).

### DPI

S6 (240 DPI in the file) with `xres`/`yres` set to 300 DPI on a copy:

| Format | `keep: all` | `keep: none` | libvips reads back (all / none) |
| --- | --- | --- | --- |
| JPEG | EXIF 300 DPI, plus the source's **stale Photoshop APP13 240 DPI** | **nothing** (no JFIF header at all) | 300 / 72 |
| PNG | `pHYs` 11811 px/m (300 DPI) + EXIF 300 | `pHYs` 300 DPI | 300 / 300 |
| WebP | EXIF 300 DPI | nothing | **25.4** / 25.4 |
| AVIF | EXIF 300 DPI | nothing | **25.4** / 25.4 |
| JPEG XL | EXIF 300 DPI | nothing | 300 / 25.4 |

- libvips writes DPI into EXIF from `xres`/`yres` when it writes EXIF.
- PNG's `pHYs` is written whatever `keep` says. The other formats have no
  DPI field of their own, and libvips' JPEG writer doesn't write JFIF
  density. **So a JPEG, WebP, AVIF or JPEG XL with DPI needs EXIF.**
- libvips' WebP and AVIF loaders don't read the EXIF resolution back (the
  JPEG and JPEG XL loaders do). That only matters for reading.
- `keep: all` on JPEG also copies the source's Photoshop APP13 block, whose
  resolution (240) then contradicts the EXIF (300). The core should drop
  `iptc-data` unless the output keeps IPTC, or rewrite it.
- **EXIF with only the resolution works.** Remove every `exif-ifd*` field
  except IFD0 `XResolution`, `YResolution` and `ResolutionUnit` (and
  `jpeg-thumbnail-data`), then save with `keep: exif`. Every format gets a
  6-tag EXIF block (resolution plus orientation), and JPEG, PNG and JPEG XL
  read back 300 DPI. That's how a print output can carry DPI with all other
  metadata stripped.

### Removing GPS, keeping the rest of EXIF

Removing the `exif-ifd3-*` fields (the GPS IFD: 10 fields in S10) from a
copy and saving with `keep: all` leaves **EXIF 64 tags, GPS 0** in every
format, with orientation, XMP and ICC unchanged. libvips' EXIF writer drops
any tag whose field has been removed from the image (`exif.c`). The same
works for any other EXIF tag (camera serial number, owner name, …). It also
works for the embedded thumbnail: remove `jpeg-thumbnail-data`.

### Orientation when EXIF isn't kept

S10 rotated (orientation 6), reloaded with libvips and `autorot`:

| keep | JPEG | PNG | WebP | AVIF | JPEG XL |
| --- | --- | --- | --- | --- | --- |
| none, xmp | **sideways** | **sideways** | **sideways** | upright (`irot`) | **sideways** |
| exif, all | upright | upright | upright | upright | **sideways** (LV-14) |

AVIF is always right because `heifsave` turns orientation into an `irot`
box, which isn't metadata. **The core applies `autorot` before saving** and
writes orientation 1, so dropping EXIF is always safe.

### Gain map JPEGs (`uhdrsave`)

| Input | keep | In the file |
| --- | --- | --- |
| S5 via `uhdrload` (no XMP: LV-9) | all | EXIF, ICC "Display P3", gain map |
| S5 with the XMP from `jpegload` attached by hand | all | EXIF, ICC, gain map: **no XMP** |
| the same | none | **error**: "field gainmap-max-content-boost not found" |
| the same | all but `Gainmap` | **error**, the same |

- `uhdrsave` never writes XMP: libultrahdr's encoder takes only EXIF
  (`uhdr_enc_set_exif_data`). So a gain map JPEG output always loses XMP,
  and with it the photographer's captions and copyright in XMP.
- `keep` without `Gainmap` removes the gain map fields before `uhdrsave`
  reads them, so it fails instead of writing a plain JPEG. To strip
  metadata from a gain map JPEG, keep `Gainmap` and remove the unwanted
  fields one by one.
- **Owner decision (2026-12-15):** where libvips loses XMP, the core adds
  it itself. For gain map JPEGs that means reading the source's XMP with
  `jpegload` (or its own parser) on load, and inserting an APP1 XMP segment
  into the finished file on save, merged with the `hdrgm` XMP that
  libultrahdr writes.

## Task 9: Speed and memory

**Answer:** For one 36 MP HDR photo (S13), all three outputs take
**7 s with 8 or more threads and 21 s with one**, at a peak of
**1.2–1.6 GB**. The full-size JPEG XL encode dominates (5.4–16.7 s). More
than 8 threads barely helps on this machine, and keeping the decoded image
in memory saves little but costs about 400 MB. **The core should process
one image at a time with all threads**, rather than several images in
parallel, and keep the decoded image lazy.

`perf` (`pwsh scripts/spike.ps1 perf`, 96 s) runs each configuration in a
child process of its own, so that the OS's peak memory figures belong to
that configuration alone. It writes `out/perf.md` and `out/perf/`.

### What was run

From S13 (7360×4912 JPEG XL, PQ BT.2020, 16 bit, 3 MB): load and decode to
scRGB once, then produce the three outputs a typical profile has:

1. **Thumbnail AVIF:** long edge 1024, `resize` with mitchell, PQ BT.2020,
   10 bit, YCbCr (matrix 9), Q 60. 53 KB.
2. **Full-size JPEG XL:** PQ BT.2020, 16 bit, Q 90 (libjxl's default
   effort). 3.2 MB.
3. **Gain map JPEG with our own base image:** knee tone map at 0.75 into
   Display P3 8 bit (peak from the 99.9th percentile), a 3-band gain map at
   half resolution, `uhdrsave` Q 90. 6.0 MB.
   - In Rust over `f32`/`u8` buffers, on as many threads as libvips gets.
   - This is the intended design, not Task 5's prototype, which keeps
     several `f64` copies of the image.
   - The gain map is point-sampled at half resolution, so its quality isn't
     judged here.

*lazy*: every output reads from the lazily decoded image. *memory*: the
decoded scRGB image is copied to memory once (`copy_memory`) first.

| Threads | Mode | Load + decode | Thumbnail AVIF | Full JPEG XL | Gain map JPEG | Total | Peak working set | Peak commit | libvips' own high-water mark |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | lazy | 0.01 s | 2.58 s | 16.70 s | 2.00 s | **21.3 s** | 1195 MB | 1193 MB | 641 MB |
| 2 | lazy | 0.01 s | 1.44 s | 10.47 s | 1.32 s | 13.2 s | 1199 MB | 1198 MB | 900 MB |
| 4 | lazy | 0.01 s | 0.84 s | 7.51 s | 0.94 s | 9.3 s | 1454 MB | 1394 MB | 1181 MB |
| 8 | lazy | 0.01 s | 0.59 s | 6.26 s | 0.77 s | 7.6 s | 1208 MB | 1207 MB | 643 MB |
| 20 | lazy | 0.01 s | 0.60 s | 5.78 s | 0.71 s | **7.1 s** | 1226 MB | 1228 MB | 643 MB |
| 1 | memory | 1.02 s | 1.65 s | 16.36 s | 1.96 s | 21.0 s | 1607 MB | 1603 MB | 925 MB |
| 4 | memory | 0.42 s | 0.49 s | 7.24 s | 0.95 s | 9.1 s | 1613 MB | 1616 MB | 1228 MB |
| 20 | memory | 0.35 s | 0.36 s | 5.42 s | 0.72 s | 6.9 s | 1640 MB | 1651 MB | 927 MB |

The machine is the dev PC with 20 logical CPUs, under Windows 11.

### What the numbers say

- **The JPEG XL encode is the cost.** At 16 bit, Q 90 and default effort it
  takes 75–80% of the time, and it scales poorly beyond 4–8 threads
  (libjxl's own threading). Lower effort is the obvious lever if JPEG XL
  outputs are too slow; that's to be measured when the requirements set
  the options.
- **Everything else is fast:** thumbnail AVIF 0.4–0.6 s, tone map + gain map
  + `uhdrsave` 0.7 s with 8+ threads. The Rust tone map and gain map scale
  with the thread count (2.0 s → 0.7 s).
- **Loading is lazy.** `jxlload` decodes on first use, and the whole image
  at once (libjxl doesn't decode in tiles). "Load + decode" in lazy mode is
  only opening the file; the decode lands in the first output.
- **Memory:**
  - About 1.2 GB per 36 MP image. The decoded scRGB float image alone is
    434 MB (36 MP × 3 × 4 bytes), and the gain map path holds one more
    `f32` copy plus the 8-bit base and gain map.
  - `copy_memory` adds about 400 MB and saves only 0.2–0.3 s in total.
  - libvips' own allocations peak at 0.64–1.2 GB, depending on how many
    threads each hold buffers.
- **Inputs for the non-functional requirements:**
  - About 7 s per 36 MP HDR image for three outputs on an 8+ thread
    desktop, and about 21 s on one thread.
  - About 1.2–1.6 GB peak per image being processed. Processing 4 such
    images in parallel would need 5–6 GB and wouldn't be faster, because
    libvips and libjxl already use the cores. So: one image at a time,
    all threads.
  - Batch time scales with the number of images × outputs; the full-size
    JPEG XL dominates.
- Task 10 has the same measurement on Fedora: faster, with more resident
  memory because of glibc's malloc arenas.

## Task 10: Fedora 45 (WSL)

**Answer:** Fedora 45 packages libvips **8.18.3**, so the spike used
libvips **8.19.0 built from source** against Fedora's own codec libraries.
With that build, every check gives the same result as on Windows **except
JPEG XL**:

- **Lossy JPEG XL from an image with an ICC profile is broken with Fedora's
  libjxl 0.11.2** (LV-23).
- Lossy JPEG XL quality differs slightly, as expected between libjxl
  versions.
- `uhdrsave` keeps XMP with Fedora's libultrahdr 1.4.0.
- Fedora is faster (5.6 s against 7.1 s for S13's three outputs) but uses
  more resident memory unless glibc's malloc arenas are limited.

**For packaging, the core should bundle its own codec libraries on Linux
(libjxl ≥ 0.13 at least) rather than take the distribution's**, and it
should never hand libjxl an ICC profile for HDR or standard colour spaces.

### Set-up

- `dnf list vips*`: 8.18.3 (`vips`, `vips-heif`, `vips-jxl`, …). Fedora's
  codec libraries:

  | Library | Fedora 45 | Windows build |
  | --- | --- | --- |
  | libjxl | 0.11.2 | 0.13.0 |
  | libultrahdr | 1.4.0 (git 2025-12-02) | 2.0.2 |
  | libheif | 1.23.7 | 1.23.7 |
  | AV1 in libheif | aom 3.15.3, dav1d, FFmpeg (decode); aom, SVT-AV1, rav1e (encode) | aom 3.15.3 only |
  | HEVC in libheif | none | none |
  | libpng | 1.6.59 | 1.6.59 |
  | JPEG | libjpeg-turbo 3.1.4 | mozjpeg |
  | lcms2 | 2.16 | (bundled) |

- `scripts/build-libvips-linux.sh` (POSIX `sh`) downloads the 8.19.0
  tarball, checks its SHA-256 (`a2eb9145…8c153464`) and builds it with
  Meson into `third_party/libvips/linux-x86_64` (git-ignored):
  - the same format set as the Windows build: libpng rather than libspng,
    and everything built in (no modules);
  - the Fedora `-devel` packages it needs are listed at the top of the
    script.
- `scripts/spike.sh` is the counterpart of `spike.ps1`: it sets
  `PKG_CONFIG_PATH` and `LD_LIBRARY_PATH`, and `build.rs` finds libvips and
  libheif through `pkg-config`. rs-vips needed nothing extra on Linux:
  `vips.pc` brings glib and gobject.
- The spike now asks `heifsave` for the aom encoder explicitly, since
  Fedora's libheif also has SVT-AV1 and rav1e. Windows only has aom, so its
  results don't change.
- Fedora's exiftool needs `perl-IO-Compress` and `perl-IO-Compress-Brotli`.
  Without them it silently skips compressed chunks: PNG `iCCP`, and JPEG
  XL's Brotli-compressed EXIF and XMP boxes. The first comparison then
  showed "missing" ICC profiles and JPEG XL metadata that were really
  there.
- Fedora's `jxlinfo` (0.11) prints the colour encoding on one line, so the
  spike's parser now reads both layouts.

### What was run

All of `make-refs`, `roundtrip`, `samples`, `gainmap`, `resize`,
`tonemap`, `metadata`, `perf` and `html`, in the WSL checkout. A new
command then compared both platforms' `out` folders:
`spike compare <other out> --name Windows --other-name Fedora` writes
`out/compare.md`. It compares:

- the round-trip tables row by row (ΔE, clipping, method, tags, sizes);
- the text tables by the numbers in them (2% tolerance);
- `resize.md` and `metadata.md` line by line.

### Results

| Area | Same as Windows? | Difference |
| --- | --- | --- |
| Synthetic round trips (196 rows) | Yes, except lossy JPEG XL | Lossy JPEG XL ΔE ITP max differs by up to ±15 (mostly lower on Fedora: ramp 4.5 → 3.5). The rows sit within each other's range, as expected between libjxl versions. |
| Real samples (70 rows) | Yes, except lossy JPEG XL | **S11 (Display P3) lossy JPEG XL: ΔE max 58 → 119, p99 14 → 51 (LV-23).** S12 ProPhoto lossy: 79 → 126, probably the same cause. S7 lossy: 45 → 55. |
| Lossless (every format) | Yes | The same ΔE as on Windows. |
| PNG / AVIF / WebP / JPEG sizes | Yes | PNG 16 bit smaller on the synthetic images (−21%: Fedora's zlib-ng); same within 1% on the samples. AVIF, WebP and JPEG identical. |
| JPEG XL sizes | Nearly | −4% to +5% (libjxl version). |
| Orientation | Yes | LV-14 reproduces. On Fedora the "after autorot" JPEG XL also looked wrong, but only because of LV-23: its pixels came back linear (mean 64 instead of 114). The orientation itself is right. |
| Gain map JPEGs (read, resize, create, convert) | Yes | All numbers match. `uhdrsave` files from small images are 5–6% larger (libultrahdr version). |
| Resize, tone mapping | Yes | Every line matches. |
| Metadata | Yes, except one | `uhdrsave` writes the attached XMP with libultrahdr 1.4.0 (LV-21 updated). `uhdrload` still drops it (LV-9). |
| HEVC HEIF | Yes | Unsupported on both (LV-12). |

The issues found on Windows (LV-1 to LV-22) all reproduce on Fedora, apart
from the XMP part of LV-21.

### Speed and memory (S13, 20 logical CPUs, WSL2)

| Threads | Mode | Thumbnail AVIF | Full JPEG XL | Gain map JPEG | Total (Windows) | Peak resident | libvips' own high-water mark |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | lazy | 2.44 s | 9.65 s | 2.10 s | **14.2 s** (21.3 s) | 1559 MB | 641 MB |
| 2 | lazy | 1.37 s | 6.47 s | 1.37 s | 9.2 s (13.2 s) | 1744 MB | 922 MB |
| 4 | lazy | 0.84 s | 4.86 s | 1.04 s | 6.8 s (9.3 s) | 1798 MB | 1203 MB |
| 8 | lazy | 0.67 s | 4.47 s | 0.86 s | 6.0 s (7.6 s) | 2125 MB | 643 MB |
| 20 | lazy | 0.71 s | 4.09 s | 0.80 s | **5.6 s** (7.1 s) | 2187 MB | 858 MB |
| 1 | memory | 1.65 s | 9.37 s | 1.99 s | 14.0 s (21.0 s) | 1888 MB | 925 MB |
| 4 | memory | 0.48 s | 4.63 s | 1.01 s | 6.5 s (9.1 s) | 1966 MB | 1228 MB |
| 20 | memory | 0.34 s | 3.71 s | 0.84 s | 5.3 s (6.9 s) | 2403 MB | 927 MB |

Peak resident is `VmHWM`. `VmPeak` (in `out/perf.md` as "peak commit") is
virtual size, which isn't comparable with Windows' commit charge.

- **The JPEG XL encode is 40% faster** (9.7 s against 16.7 s on one
  thread). This is either libjxl 0.11 against 0.13 at the same default
  effort, or Fedora's GCC build against the MXE cross build; the core's own build will tell.
  Everything else takes the same time on both.
- **Resident memory is 0.3–1 GB higher, but libvips' own high-water mark is
  the same.** The difference is glibc's per-thread malloc arenas holding
  freed memory. With `MALLOC_ARENA_MAX=2` the peak falls from 1608 to
  1324 MB (1 thread) and from 2167 to 1650 MB (20 threads), with no change
  in speed. **The core should limit the arenas on Linux** (or use another
  allocator); that's to be measured in the core.
- The output files are the same size, except the JPEG XL (3.4 MB against
  3.2 MB).

### Checkpoint 5

Both platforms give the same results, except where the codec library
versions differ. The report says why for each. The Fedora run also wrote
`spikes/libvips-check/out/index.html` in the WSL checkout, for a look in
Chrome on Linux with HDR (through Weaselway). **Owner's check
(2026-12-15): it looks the same as on Windows.**

**Owner decision (2026-12-15):** the application bundles libvips and its
codec libraries on Linux, so that it doesn't depend on outdated
distribution packages (D-1.2).

The page can be opened again with:

```sh
google-chrome ~/dev/light-accretor/spikes/libvips-check/out/index.html
```
