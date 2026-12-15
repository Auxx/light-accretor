# libvips Feasibility Report

> Status: **In progress.** Tasks 1–3 done (2026-12-15); Checkpoint 2 (the
> owner's look in Chrome) is open. Plan:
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

### Checkpoint 2 (open)

Open `spikes/libvips-check/out/index.html` in Chrome on Windows with HDR
on (`pwsh scripts/spike.ps1 make-refs`, `… roundtrip`, `… html` re-create
it). Every HDR result should look like the PQ reference under it, with the
ramp's top half and the 4× patches above SDR white. Every SDR result should
look normal, with highlights clipped to white. The 10-bit JPEG XL rows are
expected to be black.
