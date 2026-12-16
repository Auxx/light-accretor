# libvips 8.19.0 Issues

> Status: **Collecting.** Problems found during the
> [libvips feasibility check](../superpowers/plans/2026-12-15-libvips-feasibility.md),
> kept here so that they can be analysed in more detail and turned into bug
> reports once the plan is finished. Evidence is in the
> [feasibility report](libvips-feasibility-report.md).

Versions: libvips 8.19.0 (official Windows build `vips-dev-x64-all-8.19.0`,
with libjxl 0.13.0, libheif 1.23.7, aom 3.15.3, libpng 1.6.59, libuhdr
2.0.2), rs-vips 0.8.0. Source references are to the `v8.19.0` tag.
Task 10 repeated every check on Fedora 45 with libvips 8.19.0 built from
source against Fedora's libjxl 0.11.2, libheif 1.23.7 and libultrahdr
1.4.0: every issue below reproduces there too, except where an issue says
otherwise.

Each issue has a kind:

- **Bug:** libvips does something wrong, and it's confirmed by a test.
- **Limitation:** works as designed or documented, but Light Accretor has
  to work around it.
- **Suspected:** from reading the source; not yet confirmed by a test.

Every issue also records how the Light Accretor core works around it.

The repro commands are PowerShell, with the libvips `bin` folder on `PATH`.

## Summary

| ID | Kind | Area | Short description | Report upstream? |
| --- | --- | --- | --- | --- |
| [LV-1](#lv-1-jxlsave-bitdepth-below-16-writes-a-dark-image) | Bug | `jxlsave` | `bitdepth` 10 or 12 on 16-bit input writes an image ~64× (or 16×) too dark | Yes |
| [LV-2](#lv-2-cicp2scrgb-skips-the-transfer-function-for-float-input) | Bug | `CICP2scRGB` | Float input with PQ/HLG CICP gets no transfer function | Yes |
| [LV-3](#lv-3-cicp2scrgb-ignores-its-options-and-its-defaults) | Bug | `CICP2scRGB` | Options ignored; documented defaults not applied; uninitialised variables | Yes |
| [LV-4](#lv-4-unspecified-cicp-values-are-decoded-as-bt709-and-linear) | Limitation | `CICP2scRGB`, `jxlload` | Primaries/transfer 2 ("unspecified") silently become BT.709/linear | Maybe (warn or fail) |
| [LV-5](#lv-5-hdr-with-custom-primaries-only-through-icc-profiles) | Limitation | colour, `jxlsave` | Custom primaries need ICC; PQ ICC through lcms is inaccurate in the shadows | Maybe (feature request) |
| [LV-6](#lv-6-scrgb2cicp-clips-after-the-hlg-inverse-ootf) | Limitation | `scRGB2CICP` | Out-of-gamut colours change brightness in HLG | Probably not |
| [LV-7](#lv-7-built-in-p3-profile-is-the-compact-sp3c) | Limitation | `profile_load` | Built-in `p3` profile differs slightly from Display P3 | Probably not |
| [LV-8](#lv-8-avif-from-scrgb2cicp-is-encoded-as-rgb) | Limitation | `scRGB2CICP` + `heifsave` | Lossy AVIF is coded as RGB 4:4:4, not YCbCr | Maybe (docs) |
| [LV-9](#lv-9-uhdrload-drops-xmp) | Bug | `uhdrload` | Gain map JPEGs load without their XMP (and `uhdrsave` doesn't write it: LV-21) | Yes |
| [LV-10](#lv-10-hdr-signalled-only-by-an-icc-cicp-tag-is-ignored) | Limitation | `pngload`, ICC | A `cicp` tag inside an ICC profile isn't read | Maybe (feature request) |
| [LV-11](#lv-11-jxlload-doesnt-expose-the-intensity-target) | Limitation | `jxlload`, `jxlsave` | JPEG XL intensity target not exposed on load, and not set from CLLI on save | Maybe |
| [LV-12](#lv-12-hevc-heif-opens-and-fails-only-on-decode) | Limitation | `heifload` | HEVC HEIF without a decoder opens fine and fails only on decode, with one warning per tile | Maybe |
| [LV-13](#lv-13-colour-metadata-survives-colour-conversion) | Limitation (docs) | `CICP2scRGB`, `scRGB2CICP`, savers | The source's ICC profile and CICP fields stay attached after conversion and end up in the output | Yes (docs, or remove them) |
| [LV-14](#lv-14-jxlsave-doesnt-write-orientation-into-the-codestream) | Bug | `jxlsave` | EXIF orientation is copied, but the JPEG XL codestream orientation stays 1, so the image loads sideways | Yes |
| [LV-15](#lv-15-jpegsave-flattens-alpha-onto-black-silently) | Limitation | `jpegsave` | Alpha is flattened onto black without a warning | Probably not |
| [LV-16](#lv-16-uhdrsave-from-scrgb-uses-libultrahdrs-fixed-defaults) | Limitation (libultrahdr) | `uhdrsave` | From scRGB: dark Reinhard base, boost fixed at 49×, `max_content_boost` ignored, BT.709 only | Yes (docs; maybe expose SDR + HDR input) |
| [LV-17](#lv-17-uhdr2scrgb-has-no-display-headroom) | Limitation | `UHDR2scRGB` | Always applies the full boost; no ISO 21496-1 weight for a display headroom | Maybe (feature request) |
| [LV-18](#lv-18-only-thumbnail-updates-the-gain-map) | Limitation | `resize`, `extract_area`, `autorot`, … | Keep the original gain map; a crop misaligns it | Maybe (docs) |
| [LV-19](#lv-19-thumbnail-isnt-hdr-safe) | Limitation | `thumbnail` | scRGB input comes back as 8-bit sRGB; float CICP input breaks in linear mode; CICP 2/2 isn't linearised | Maybe (docs; float depth is a bug) |
| [LV-20](#lv-20-jpegsave-turns-hdr-images-into-gain-map-jpegs) | Limitation (docs) | `jpegsave` | scRGB, CICP PQ/HLG or gain map images are passed to `uhdrsave` | Maybe (docs) |
| [LV-21](#lv-21-uhdrsave-drops-xmp-and-fails-without-keep-gainmap) | Bug | `uhdrsave` | Never writes XMP (with libultrahdr 2.0.2); fails when `keep` excludes `Gainmap` | Yes |
| [LV-22](#lv-22-dpi-only-through-exif) | Limitation | `jpegsave`, `webpload`, `heifload` | No JFIF density; WebP/AVIF loaders ignore EXIF resolution; stale Photoshop resolution kept | Maybe |
| [LV-23](#lv-23-jxlload-decodes-lossy-jpeg-xl-with-an-icc-profile-to-8-bit-linear-srgb) | Bug | `jxlload` (+ libjxl 0.11 encoder) | Lossy JPEG XL with an ICC profile loads as clipped, banded 8-bit linear sRGB | Yes |
| [LV-24](#lv-24-10--and-12-bit-avif-is-shifted-not-scaled) | Limitation | `heifload`, `heifsave` | 10- and 12-bit AVIF is shifted to and from 16 bit: loads 0.1% dark, saves truncated | Maybe |
| [RV-1](#rv-1-rs-vips-links-only-libvips) | Bug | rs-vips 0.8.0 | Build script doesn't link glib/gobject on Windows | Yes (rs-vips) |
| [RV-2](#rv-2-rs-vips-set-and-remove-change-shared-images) | Limitation | rs-vips 0.8.0 | `set_*`/`remove` change the image in place, which may be a shared, cached result | Maybe (docs) |

## LV-1: `jxlsave` bitdepth below 16 writes a dark image

**Kind:** Bug. **Found in:** Task 3.

With a 16-bit (`ushort`) input and `bitdepth` 10 or 12, the JPEG XL file
holds the image divided by 2^(16−bitdepth) and requantised. The file header
says 10 (or 12) bit, and both `jxlload` and libjxl's own `djxl` decode it
the same way, so the encoder side is at fault.

Repro (a 0…65535 grey ramp):

```powershell
vips identity id.v --ushort --size 65536
vips bandjoin "id.v id.v id.v" rgb.v
vips copy rgb.v in16.png --interpretation rgb16
vips jxlsave in16.png b10.jxl --bitdepth 10 --lossless
vips jxlsave in16.png b12.jxl --bitdepth 12 --lossless
vips max b10.jxl   # 1025, expected 65535
vips max b12.jxl   # 4097, expected 65535
```

Lossy (`--bitdepth 10` without `--lossless`) gives 1024. 16 bit, and
8 bit from `uchar` input, are correct.

**Analysis so far:** `jxlsave.c` shifts `ushort` input right by
16 − bitdepth (`vips_rshift_const1`), keeps `JXL_TYPE_UINT16`, and calls
`JxlEncoderSetFrameBitDepth` with `JXL_BIT_DEPTH_FROM_CODESTREAM`, which
should tell libjxl that the samples are already in the codestream's range.
The result looks as if libjxl still treated them as full-range 16-bit
(`FROM_PIXEL_FORMAT`): 1023/65535 × 1023 ≈ 16, decoded as 16 × 64.06 =
1025. To check:

- whether `JxlEncoderSetFrameBitDepth` is called after
  `JxlEncoderAddImageFrame` or on other frame settings, or fails silently;
- whether libjxl 0.13.0 honours `FROM_CODESTREAM` for `UINT16` input;
- whether libvips' CI tests `bitdepth` < 16.

**Workaround in the core:** save JPEG XL at 16 bit or float only.

## LV-2: `CICP2scRGB` skips the transfer function for float input

**Kind:** Bug (or an undocumented limitation). **Found in:** Task 3.

`jxlload` returns float JPEG XL files as `float`/`scrgb` images that hold
the file's signal values (PQ or HLG), plus CICP fields. `CICP2scRGB` on
float input (`CICP2SCRGB_LOOPF`) applies the primaries matrix and, for HLG,
the OOTF, but no transfer function. The OOTF is then applied to non-linear
values.

Repro (a float PQ BT.2020 JPEG XL of a 0…10× SDR white ramp, from
`spike roundtrip`):

```powershell
vips CICP2scRGB jxl-float-pq-bt2020-lossless.jxl f.v
vips max f.v   # 0.83, expected 10.0 (the same image as 16-bit PNG gives 10.0004)
```

Decoding is off by ΔE ITP 155–223.

**Analysis so far:** in `CICP2scRGB.c`, `build()` maps `scRGB`
interpretation to `VIPS_FORMAT_FLOAT` input and builds no LUT for it. The
loop for float doesn't call `vips_CICP2scRGB_transfer()`. The open question
is what libvips intends a float image with PQ CICP fields to mean: signal
values, or already-linear light. `jxlload` labels it `scrgb`, which says
linear. One of the two operations is wrong. A clean fix is probably either:

- `jxlload` asks libjxl for linear output (`JxlDecoderSetPreferredColorProfile`)
  when it labels an image `scrgb`; or
- `CICP2scRGB` applies the transfer function to float input.

**Workaround in the core:** quantise float to 16 bit before `CICP2scRGB`,
or decode float with our own transfer functions.

## LV-3: `CICP2scRGB` ignores its options and its defaults

**Kind:** Bug. **Found in:** Task 3 (source), confirmed by test.

`vips_CICP2scRGB_build()` reads the image's CICP fields into local
variables `cicp_primaries` and `cicp_transfer`, and copies them into the
object's fields only when the matching option isn't set. It then builds the
matrix and the LUT from the **local variables**, not from the object's
fields. So:

- options passed by the caller are ignored when the image has CICP fields;
- on an image without CICP fields, the local variables are never set
  (uninitialised), and neither the options nor the documented defaults
  (BT.709, sRGB transfer) are used.

Repro:

```powershell
# An sRGB-tagged 16-bit PNG, asking for PQ BT.2020 instead:
vips CICP2scRGB png-16-srgb-srgb-lossless.png b.v --transfer-characteristics pq --colour-primaries bt2020
vips max b.v      # 1.0: options ignored (PQ would give up to 49)

# An untagged 16-bit ramp, with or without options:
vips CICP2scRGB in16.png n.v
vips avg n.v      # 0.5: data passed through as linear, not decoded as sRGB
```

The untagged result depends on stack contents (it happened to be
"unknown transfer", so values passed through), so it may differ between
builds.

`scRGB2CICP` reads the same way but builds from the object's fields, so its
options work.

**Workaround in the core:** always set the four CICP fields on the image
before `CICP2scRGB`, and never pass its options.

## LV-4: Unspecified CICP values are decoded as BT.709 and linear

**Kind:** Limitation. **Found in:** Tasks 2 and 3.

`jxlload` reports JPEG XL custom primaries as CICP primaries 2
("unspecified"), and a gamma that H.273 has no code for (such as ProPhoto's
1.8) as transfer 2. `CICP2scRGB` maps primaries it doesn't know to the
identity matrix (BT.709) and transfers it doesn't know to "pass through"
(linear), without an error or a warning. So a custom-primaries JPEG XL
decoded through CICP gets the wrong colours silently.

Samples: S12 (`samples/generated/prophoto-sdr.jxl`: CICP 2/2;
`samples/generated/davinci-wg-pq.jxl`: CICP 2/16).

**To discuss upstream:** `CICP2scRGB` could fail on values it can't
convert, or `jxlload` could leave out the CICP fields it can't express.

**Workaround in the core:** use the ICC profile whenever CICP primaries or
transfer is 2.

## LV-5: HDR with custom primaries only through ICC profiles

**Kind:** Limitation. **Found in:** Task 3.

`scRGB2CICP` and `jxlsave` know only H.273 primaries, so JPEG XL with
custom primaries can only be written by attaching an ICC profile
(`icc_export`). For PQ that has two problems:

- **Accuracy:** with libjxl's own DaVinci Wide Gamut PQ profile (from S12),
  lcms gets the shadows wrong. About 1.4 nits comes back as 0.6, which gives
  a ramp ΔE ITP mean of 5.5 and a maximum of 31 at 16 bit lossless.
- **Signalling:** lossless JPEG XL keeps the ICC profile as is (`jxlinfo`:
  "688-byte ICC profile"), so after loading there are **no** CICP fields,
  and PQ can only be recognised from the profile itself (its `cicp` tag, or
  libjxl's `…_PeQ` description). Lossy JPEG XL converts the profile into a
  structured encoding (custom xy, PQ), which loads as CICP 2/16.

**To check:** whether the shadow error comes from lcms' handling of a
sampled PQ curve (interpolation), from `icc_export`/`icc_import` precision,
or from the profile's table size.

**Possible feature request:** let `jxlsave` take custom primaries
(a structured `JxlColorEncoding`) without an ICC profile, for example from
`cicp-*` plus primaries/white point metadata.

**Workaround in the core:** do the matrix and transfer function for custom
primaries in our own code.

## LV-6: `scRGB2CICP` clips after the HLG inverse OOTF

**Kind:** Limitation. **Found in:** Task 3.

For HLG, `scRGB2CICP` converts to the target primaries, applies the inverse
OOTF to the unclipped values (negative components included, for colours
outside the target gamut), and clips per channel after the OETF. An
out-of-gamut colour therefore changes brightness: BT.2020 blue at 1× SDR
white, written as HLG Display P3, comes back as 1.187 instead of 1.117
(ΔE ITP 4). In-gamut colours are exact.

Not a bug as such: any clipping is a choice. It only matters if Light
Accretor wants gamut mapping.

**Workaround in the core:** clip to the target gamut before `scRGB2CICP`,
if this turns out to be visible. **Part 1 (2026-12-16):** it was: the
`patches` reference written as a 16-bit HLG Display P3 PNG was off by ΔE
ITP 3.98 (the BT.2020 colours outside P3), so the core clips every HDR
result to its gamut in linear light first; the same file is then within
the Exact limit.

## LV-7: Built-in `p3` profile is the compact "sP3C"

**Kind:** Limitation. **Found in:** Task 3.

`vips_profile_load("p3")` (used with `icc_export output_profile=p3`) gives
the compact "sP3C" profile. Compared with Lightroom's "Display P3" (S11):
red Z is 0 instead of −0.00105, and blue Z is 0.78308 instead of 0.78407.
In JPEG and WebP that shifts the clipped P3 red corner by ΔE ITP 8.5.
Everything else is within 0.4.

**Workaround in the core:** embed a full Display P3 profile.

## LV-8: AVIF from `scRGB2CICP` is encoded as RGB

**Kind:** Limitation. **Found in:** Task 3.

`scRGB2CICP` sets `cicp-matrix-coefficients` to 0 (identity). `heifsave`
passes that to libheif's `nclx`, and identity forces 4:4:4 RGB coding in
AV1. That's needed for lossless, but unusual for lossy. With the matrix set
to 9 (BT.2020) or 1 (BT.709) before saving, libheif encodes YCbCr (the
`nclx` stays correct: 9/16/9/1). On the synthetic ramp that was 16–20%
smaller and at least as accurate. To re-measure on real images in Task 9.

**Workaround in the core:** set the matrix coefficients for lossy AVIF.

## LV-9: `uhdrload` drops XMP

**Kind:** Bug (probably). **Found in:** Task 2.

Gain map JPEGs (S5, S8) load with `uhdrload` without an `xmp-data` field.
`jpegload` on the same file gives 738 bytes of XMP (S5), with Lightroom's
`xmpMM` document IDs as well as `hdrgm`. So any gain map JPEG → other
format conversion loses the source's XMP.

Repro:

```powershell
vips jpegload samples/lr/sample.jpg a.v; vipsheader -a a.v | Select-String xmp   # xmp-data: 738 bytes
vips uhdrload samples/lr/sample.jpg b.v; vipsheader -a b.v | Select-String xmp   # nothing
```

**Cause (Task 5):** `uhdrload` decodes the base image with `jpegload` from
the JPEG block that libultrahdr returns (`uhdr_dec_get_base_image`), which
has no XMP, and then restores only EXIF and ICC.

**Task 8:** `uhdrsave` doesn't write XMP either (LV-21), so a gain map
JPEG → gain map JPEG conversion loses it on both sides.

**Workaround in the core:** read XMP with `jpegload` (or our own parser)
and attach it to the image.

## LV-10: HDR signalled only by an ICC `cicp` tag is ignored

**Kind:** Limitation. **Found in:** Task 2.

DaVinci Resolve's HDR PNGs (S1, S2) carry no `cICP` chunk; they describe
HDR with an ICC v4.4 profile whose `cicp` tag says 9/16 or 9/18. `pngload`
reads only the `cICP` chunk, so libvips sees an SDR image with an ICC
profile.

**Possible feature request:** set the `cicp-*` fields from an ICC
profile's `cicp` tag when the file has no other CICP signal.

**Workaround in the core:** parse the profile's `cicp` tag (the spike's
`icc.rs`) and set the `cicp-*` fields ourselves. Task 7 and the HDR PNG
prototype cover the rest of the repair.

## LV-11: `jxlload` doesn't expose the intensity target

**Kind:** Limitation. **Found in:** Tasks 2 and 3.

- On load, the JPEG XL intensity target (S4: 704 nits, S13: 604 nits)
  isn't exposed as a metadata field. PNG `cLLI` and AVIF `clli` are
  (`clli-*`).
- On save, `jxlsave` sets the intensity target only from a `stonits` field,
  not from `clli-*`. libvips' PQ files get libjxl's default of 10000 nits,
  and HLG files 1000 (checked with `jxlinfo`).

Tone mapping (Task 7) needs the source's peak brightness.

**Workaround in the core:** read the intensity target ourselves, or measure
the peak from the pixels; set `stonits` before saving.

## LV-12: HEVC HEIF opens and fails only on decode

**Kind:** Limitation. **Found in:** Task 1.

With no HEVC decoder in the build, opening an HEVC HEIF succeeds (header,
size, bands). The failure only comes when pixels are read: "Support for
this compression format has not been built in: HEVC". libvips also prints
one `VIPS-WARNING … error in tile` line per tile to stderr.

**Workaround in the core:** check `heif-compression` (it's `hevc`) right
after opening, and report the file as unsupported; route or silence glib
logging.

## LV-13: Colour metadata survives colour conversion

**Kind:** Limitation (at least a documentation gap). **Found in:** Task 4.

`CICP2scRGB` and `scRGB2CICP` change the pixels but keep the image's
metadata. `CICP2scRGB`'s documentation says the CICP fields should be
updated or removed; it says nothing about the ICC profile. `scRGB2CICP`
writes the four `cicp-*` fields, but takes any it isn't given as options
from the input image. So the source's **ICC profile**, and for example its
**matrix coefficients**, end up in the output, and the savers use them:

- `pngsave` writes `iCCP` (the old profile) next to `cICP` (the new
  encoding);
- `heifsave` for SDR writes only the ICC profile (an `nclx` box next to an
  ICC profile only for PQ/HLG), so the new encoding is lost;
- `jxlsave` for SDR prefers the ICC profile over CICP.

Repro (S6 is an Adobe RGB JPEG; save its pixels as sRGB):

```powershell
vips icc_import samples/lr/sample-sdr.jpg x.v --embedded --pcs xyz
vips XYZ2scRGB x.v lin.v
vips scRGB2CICP lin.v srgb.v --colour-primaries bt709 --transfer-characteristics srgb --depth 8
vips copy srgb.v leak.png; vips copy srgb.v leak.avif; vips copy srgb.v leak.jxl
exiftool -ProfileDescription -ColorPrimaries leak.png leak.avif   # PNG: Adobe RGB + BT.709; AVIF: Adobe RGB only
jxlinfo leak.jxl                                                 # Primaries: Custom (Adobe RGB's)
```

The AVIF and JPEG XL show sRGB pixels as Adobe RGB everywhere; the PNG only
in tools that ignore `cICP`.

The matrix case: S3 (AVIF, nclx 9/16/9) decoded and re-encoded with
`scRGB2CICP` without a `matrix_coefficients` option gives a lossy AVIF
coded as YCbCr with matrix 9. S7 (PNG, matrix 0) gives RGB.

**To discuss upstream:** should `scRGB2CICP` (and `CICP2scRGB`, which
produces scRGB) remove `icc-profile-data`, as `vips__foreign_convert_saveable`
already does for its own scRGB → CICP step? Or at least document it.

**Workaround in the core:** whenever the colour encoding changes, remove
`icc-profile-data`, set all four `cicp-*` fields explicitly, and update or
remove `clli-*`.

## LV-14: `jxlsave` doesn't write orientation into the codestream

**Kind:** Bug. **Found in:** Task 4.

An image with `orientation` 6 (from EXIF) saved with `jxlsave` keeps
Orientation 6 in its EXIF box, but the JPEG XL codestream's own orientation
(`JxlBasicInfo.orientation`) stays 1. JPEG XL readers use the codestream
value: `jxlload` reports orientation 1, and `jxlinfo` shows no orientation.
The image loads sideways. `heifsave` does this right: it writes an `irot`
box from the orientation.

Repro:

```powershell
vips resize samples/generated/android2-rotated.jpg small.v 0.25   # keeps orientation 6
vips jxlsave small.v o.jxl
vipsheader -f orientation o.jxl   # 1
exiftool -Orientation o.jxl       # Rotate 90 CW (EXIF)
```

**To check:** `jxlsave.c` should set `jxl->info.orientation` from
`vips_image_get_orientation()`, and probably reset the EXIF value to 1, as
libjxl readers ignore it.

**Workaround in the core:** `autorot` before saving (the core does this
for every format anyway).

## LV-15: `jpegsave` flattens alpha onto black silently

**Kind:** Limitation. **Found in:** Task 4.

Saving an RGBA image as JPEG drops alpha by flattening onto black (the
default `background` of the save conversion), with no warning. S14, a
black icon on a transparent background, becomes an all-black square.

**Workaround in the core:** flatten onto a background chosen by the output
(white by default?) before saving JPEG, and tell the user.

## LV-16: `uhdrsave` from scRGB uses libultrahdr's fixed defaults

**Kind:** Limitation (libultrahdr 2.0.2 behaviour, reached through libvips).
**Found in:** Task 5.

`uhdrsave` of an scRGB image (or a CICP PQ/HLG one, which it converts to
scRGB first) gives libultrahdr only the HDR image: linear BT.709 half floats
(`UHDR_CG_BT_709`, `UHDR_CT_LINEAR`). libultrahdr then:

- **tone-maps the base itself** (`globalTonemap`: Reinhard on max(R,G,B)
  with headroom = 10000/203 for linear input), which puts SDR white at 50%
  linear. Measured: source 1× SDR white → base 0.50; 4× → 0.80.
- **forces the one-pass gain map** (`mEncPreset = UHDR_USAGE_REALTIME`,
  "overriding the config option"), which fixes `max_content_boost` at
  10000/203 = 49.26 and `min_content_boost` at 1, whatever the content.
  The `max_content_boost` option (`uhdr_enc_set_min_max_content_boost`)
  only reaches the two-pass method, so it has no effect.
  - With `hdr-capacity-max` also at 49.26, a display with 4× headroom
    applies only 36% of the gain. `peak_brightness` sets
    `hdr-capacity-max` (1000 nits → 4.93) and is the only lever.
- **clips to BT.709:** Display P3 / BT.2020 patches are off by ΔE ITP 32
  against the source, 1.1 against the source clipped to BT.709.
- writes a 1-band gain map only (`uhdr_enc_set_using_multi_channel_gainmap(0)`).

libvips also ignores the return values of
`uhdr_enc_set_gainmap_scale_factor`, `uhdr_enc_set_target_display_peak_brightness`
and `uhdr_enc_set_min_max_content_boost`, so invalid values fail silently.

Repro: `spike gainmap`, section "Create from PQ/HLG with libultrahdr"; or

```powershell
vips uhdrsave ramp.v ramp.jpg --max-content-boost 4
vipsheader -f gainmap-max-content-boost ramp.jpg   # 49.26 49.26 49.26
```

**Possible requests:** document this; pass the image's gamut (not always
BT.709); check the libultrahdr return codes; let callers hand libultrahdr
both an SDR and an HDR image (its API supports that, and then uses the
two-pass method with the content's real range).

**Workaround in the core:** make the base image (our own tone mapping, in
Display P3) and the gain map (3 bands, the content's real range) ourselves,
and save through `uhdrsave`'s SDR + gain map path, which writes them as
given (Task 5: ΔE ITP mean 0.45–0.72 on the references).

## LV-17: `UHDR2scRGB` has no display headroom

**Kind:** Limitation. **Found in:** Task 5.

`UHDR2scRGB` always applies the full `max_content_boost` (ISO 21496-1
weight 1), as if the display had at least `hdr-capacity-max` headroom.
There is no option for the display's headroom, so libvips can't render a
gain map JPEG for a 2× display, or convert it to PQ/HLG at a chosen
headroom.

**Workaround in the core:** apply the gain map ourselves; the spike's
`apply_gain` matches `UHDR2scRGB` within ΔE ITP mean 0.01–0.05 at weight 1
and takes any weight.

## LV-18: Only `thumbnail` updates the gain map

**Kind:** Limitation. **Found in:** Task 5.

`thumbnail` / `thumbnail_image` resize, crop and rotate the gain map with
the image (`thumbnail.c`). No other operation does: after `resize`,
`extract_area`, `crop`, `autorot`, `rot`, `flip` or `embed`, the image keeps
the original `gainmap-data`, and `uhdrsave` writes it unchanged.

- After `resize`, the file carries a gain map larger than the image (S5:
  800×450 behind 400×225), and `gainmap-scale-factor` reads 1. Viewers
  stretch the gain map over the image, so it still looks right.
- After a crop, the gain map no longer lines up: S5 cropped to 300×300 with
  `extract_area` is off by ΔE ITP mean 11.7 (p99 89), against 3.7 with
  `thumbnail_image … crop centre`.
- After a rotation, it would be rotated wrongly (not tested).

**Workaround in the core:** use `thumbnail_image` for gain map JPEGs, or
apply the same geometry to the gain map and set it as `gainmap` on a copy.

## LV-19: `thumbnail` isn't HDR-safe

**Kind:** Limitation, with one bug. **Found in:** Task 6.

`thumbnail` / `thumbnail_image` (`thumbnail.c`) pick a processing space
for SDR thumbnails:

- **scRGB float input** (no CICP) is converted with `vips_colourspace` to
  **8-bit sRGB**, in default and in `linear` mode. HDR is clipped at SDR
  white.
- **CICP input, default mode:** resized as signal values (PQ/HLG/sRGB
  codes). Fine detail darkens by up to 95% for PQ.
- **CICP input, `linear`:** `CICP2scRGB` → resize → `scRGB2CICP` with
  `depth = in->BandFmt == USHORT ? 16 : 8`. Correct for 16-bit input
  (ΔE ITP 0.00). Two problems:
  - **Float input** (float JPEG XL) hits LV-2 (no transfer function) and is
    then re-encoded at **8 bit** (bug: depth should follow the input, and
    float should stay float). Repro: `thumbnail_image` with `linear` on
    `jxl-float-pq-bt2020-lossless.jxl` from `spike roundtrip` gives
    `uchar sRGB` with CICP 9/16, peak 0.83.
  - **CICP 2/2** (custom primaries from `jxlload`, LV-4) counts as CICP, so
    "linear" mode passes the values through unconverted.
- **ICC input, `linear`:** `icc_import` → resize → `icc_export` at depth 8,
  so a 16-bit ICC source comes back 8-bit.

Repro: `spike resize`, section "`thumbnail_image` vs `resize`".

**Workaround in the core:** resize decoded scRGB with `resize`
(+ `extract_area` / `smartcrop`) after `autorot`. Use `thumbnail` only
for gain map JPEGs, where it handles the gain map (LV-18).

## LV-20: `jpegsave` turns HDR images into gain map JPEGs

**Kind:** Limitation (by design, worth documenting). **Found in:** Task 8.

`jpegsave` passes the image to `uhdrsave` when it has a `gainmap` or
`gainmap-data` field, is `scRGB`, or is CICP with PQ/HLG (`jpegsave.c`).
So "save this HDR image as JPEG" gives a libultrahdr gain map JPEG, with
LV-16's dark base image and fixed boost, the libultrahdr ICC profile
("Display P3 Gamut with sRGB Transfer") even with `keep: none`, and no XMP
(LV-21). Seen with S7 (16-bit PQ PNG) → `jpegsave`.

**Workaround in the core:** for an SDR JPEG output, tone-map, convert to
8-bit sRGB (or P3) and remove the gain map and CICP fields before
`jpegsave`; for a gain map JPEG output, call `uhdrsave` with our own base
image and gain map (Task 5).

## LV-21: `uhdrsave` drops XMP and fails without `keep: Gainmap`

**Kind:** Bug. **Found in:** Task 8.

- `uhdrsave` never writes XMP, even when the image has `xmp-data` and
  `keep` includes `Xmp`: libultrahdr's encoder only takes EXIF
  (`uhdr_enc_set_exif_data`), and the base JPEG's own APP1 XMP doesn't
  survive the re-assembly. **Depends on the libultrahdr version:** with
  libultrahdr 2.0.2 (Windows build) the XMP is lost; with 1.4.0 (Fedora 45)
  the attached XMP is in the file (Task 10). `uhdrsave.c` itself never
  mentions XMP, so the difference is in libultrahdr.
- With a `keep` that leaves out `Gainmap` (including `keep: none`), the
  gain map fields are removed before `uhdrsave` reads them, and the save
  fails: `vips_image_get: field "gainmap-max-content-boost" not found`.

Repro (`spike metadata`, "Gain map JPEG"):

```powershell
vips uhdrsave samples/lr/sample.jpg out.jpg --keep none   # fails
```

**To discuss upstream:** write XMP (merged with libultrahdr's `hdrgm` XMP),
and either always keep the gain map in `uhdrsave` or fall back to a plain
JPEG.

**Workaround in the core:** keep `Gainmap` and remove unwanted fields one
by one; add XMP to the finished file ourselves if the requirements want it.

## LV-22: DPI only through EXIF

**Kind:** Limitation. **Found in:** Task 8.

- `jpegsave` writes no JFIF APP0 header, so a JPEG's DPI lives only in
  EXIF; with `keep: none` it has none (readers then assume 72).
- `webpload` and `heifload` don't apply the EXIF resolution to `xres` /
  `yres` (they read back 25.4 DPI, libvips' default), while `jpegload`,
  `pngload` and `jxlload` do.
- `keep: all` on JPEG copies the source's Photoshop APP13 block, whose
  resolution can contradict the new EXIF resolution (S6: 240 vs 300 DPI).

**Workaround in the core:** keep a minimal EXIF (resolution only) for
outputs with a DPI setting (Task 8 shows it works in every format); drop
`iptc-data` unless IPTC is wanted.

## LV-23: `jxlload` decodes lossy JPEG XL with an ICC profile to 8-bit linear sRGB

**Kind:** Bug (probable cause from the behaviour; libvips source not yet
read). **Found in:** Task 10.

A lossy JPEG XL is stored in XYB. When its colour space is an ICC profile
rather than an enum colour encoding, libjxl can't give the pixels back in
that space without a colour management system, and returns linear sRGB
instead. `jxlload` takes that as it is: the image loads as 8 bits per
channel, tagged CICP 1/8 with a synthesised ICC profile
`RGB_D65_SRG_Rel_Lin`. The result is clipped to the sRGB gamut and badly
banded in the shadows.

- On Fedora 45, libjxl 0.11.2's encoder keeps even the standard sRGB
  (`sRGB IEC61966-2.1`) and Display P3 profiles as ICC, so every lossy
  JPEG XL that `jxlsave` writes from an image with an ICC profile hits this.
  In the Task 4 round trip, S11 (Display P3) went from ΔE ITP max 58 / p99
  14 on Windows to max 119 / p99 51 on Fedora. In the orientation test,
  S10 came back too dark (mean 64 instead of 114).
- libjxl 0.13.0 (Windows build) turns those profiles into an enum colour
  encoding, so the same save works there.
- It isn't the saver's platform that matters: the Windows build loads the
  Fedora-written file the same way (CICP 1/8, linear). Any lossy JPEG XL
  with a real ICC profile, from any software, will load like this on both
  platforms.

Repro (Fedora 45, `spike samples --only S11`; then on either platform):

```sh
jxlinfo out/srt/S11-sample-sdr2/jxl-8-srgb-displayp3-lossy.jxl  # 548-byte ICC profile
vipsheader -a out/srt/S11-sample-sdr2/jxl-8-srgb-displayp3-lossy.jxl  # cicp 1/8, uchar
```

**To discuss upstream:** give libjxl a CMS (`JxlDecoderSetCms`) and ask for
the embedded profile's space, or at least ask for float or 16-bit output
when the decoder falls back to linear.

**Workaround in the core:** when saving JPEG XL, remove the ICC profile and
set the CICP fields (as LV-13 already requires), so the file gets an enum
colour encoding with any libjxl. For reading, check what loading a lossy
ICC JPEG XL gives and, if it's linear, request float output ourselves;
this needs a test once the core exists.

## LV-24: 10- and 12-bit AVIF is shifted, not scaled

**Kind:** Limitation. **Found in:** core part 1 (2026-12-16).

- `heifload` returns 10- and 12-bit AVIF as `ushort` values shifted left
  (10 bit: × 64, so 1023 becomes 65472, not 65535). Everything that reads
  `ushort` as 0–65535 then sees the image about 0.1% too dark, which is up
  to ΔE ITP 0.5 in bright PQ. S3 has `bits-per-sample` 10 and only
  multiples of 64.
- `heifsave` with `bitdepth` 10 or 12 keeps the top bits of 16-bit input
  (`v >> 6`): it truncates instead of rounding. A 16-bit ramp saved
  losslessly at 10 bit matched `v >> 6` for all 4096 values and the rounded
  code for only 3089.

**Workaround in the core:** after `heifload`, scale 10- and 12-bit images
by 65535 / (max code << shift); before `heifsave`, scale 16-bit values to
code · 2^shift + 2^(shift − 1), so that the truncation stores the nearest
code. The 12-bit AVIF results of S4 and S12 went from ΔE ITP mean 0.119 to
0.088.

## RV-1: rs-vips links only libvips

**Kind:** Bug (rs-vips 0.8.0). **Found in:** Task 1.

On Windows (MSVC), rs-vips' `build.rs` links only `libvips.lib` (when
vcpkg doesn't find libvips). Its safe wrapper calls glib and gobject
directly (`g_object_unref`, `g_value_*`, `g_free`, …), so the link fails
unless the application also links `libglib-2.0.lib` and
`libgobject-2.0.lib`. The non-Windows fallback does link `glib-2.0` and
`gobject-2.0`.

rs-vips 0.8.0 also has no way to list an image's metadata fields
(`vips_image_get_fields`) or to get the raw `VipsImage*`; the spike calls
the C API through `rs_vips::bindings` for that. Possible feature request.

**Workaround in the core:** link glib and gobject in our own `build.rs`.

## RV-2: rs-vips `set_*` and `remove` change shared images

**Kind:** Limitation (rs-vips 0.8.0, libvips convention). **Found in:**
Task 5.

rs-vips' `set_int`, `set_image`, `set_blob_copy`, `remove` and the like call
`vips_image_set_*` on the image itself. Results of operations such as
`resize` come from libvips' operation cache, so two identical calls return
the same `VipsImage`; setting metadata on one changes it for every holder.
In the spike, `src.resize(s)` followed by `set_image("gainmap", …)` on the
result also put that gain map on an earlier `src.resize(s)` result. libvips'
convention is to call `vips_copy()` first, which is never cached
(`VIPS_OPERATION_NOCACHE`); rs-vips doesn't do it for you, and its
documentation doesn't say so.

**Workaround in the core:** change metadata only on a fresh `copy()`.
