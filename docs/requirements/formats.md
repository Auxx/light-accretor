# Formats and colour

> Status: **Approved** (owner, 2026-12-15)

This file covers reading and writing the supported formats: which files the
core accepts, how it recognises and decodes their colour, how it tags the
results, the **colour primaries** setting, transparency, and the encoding
settings of an output. It is MVP area 1,
[Formats and colour](../product/mvp.md#1-formats-and-colour-req-fmt). The HDR
conversions (tone mapping, gain maps, PQ ↔ HLG) are [REQ-HDR](hdr.md) (MVP
area 2), resizing is [REQ-SIZE](sizing.md), metadata,
orientation and DPI are [REQ-META](metadata.md), and the CLI that runs the
checks is [REQ-CLI](cli.md).

It cites the [architecture decisions](../architecture/decisions.md) (D-x.y)
and the libvips problems in [libvips-issues.md](../prototype/libvips-issues.md)
(LV-n) instead of repeating them. The samples (S1–S14) are those in
[samples/README.md](../../samples/README.md). Points marked _(My call.)_ come
from the MVP with that mark or were decided while writing this file.

## How conversions are checked

Exit criterion 2 of the MVP asks for results that pass the core's automated
checks; the criteria in this file and in REQ-SIZE, REQ-META and REQ-HDR use
the method and the limits below. They come from the
[feasibility check](../prototype/libvips-feasibility-report.md) (Tasks 3, 4
and 10), which the owner checked visually in Chrome on Windows and Linux.

- **References.** The spike's synthetic references move into the core's
  tests: `ramp` (grey, 0 to 10× SDR white), `patches` (the sRGB, Display P3
  and BT.2020 primaries and secondaries at 1× and 4× SDR white) and
  `detail` (fine patterns, for REQ-SIZE), all as linear BT.709 floats with
  1.0 = SDR white = 203 nits. For a sample, the reference is the sample as
  the core decodes it (REQ-FMT-003).
- **What the result should hold.** The reference clipped to the result's
  gamut and range: SDR clips above SDR white, HLG above 1000 nits, and
  colours outside the result's primaries clip to them (D-2.5). Expected
  clipping is not counted as an error.
- **The comparison.** The result is loaded and decoded by the core, and
  compared pixel by pixel with ΔE ITP (ITU-R BT.2124), computed by the
  core's own colour code (from the spike's `colour.rs`), not by libvips.
  **max**, **p99** and **mean** count pixels of at least 1 nit only: near
  black, one 8-bit step is ΔE ITP 7–25, so the `ramp` reference written as
  an ideally quantised 8-bit sRGB image has a mean of 0.44 over every pixel
  and 0.21 over those of at least 1 nit. (Part 1 measurement, 2026-12-16;
  _my call_. The feasibility check's numbers below match the second way of
  counting.)
- **Tags.** Each result's colour metadata is read back from the file itself:
  the PNG chunks (`cICP`, `iCCP`) and the AVIF `colr` boxes by the test
  code's own small parsers, the JPEG XL colour encoding and everything else
  through libvips. exiftool and `jxlinfo` are not needed on the runners.
  _(My call.)_

**ΔE ITP limits.** Each result belongs to the first class that fits it:

| Class | Results | Measured in the feasibility check (max / p99 / mean) | Limit |
| --- | --- | --- | --- |
| **Exact** | Lossless at 16 bit or float with the source's own transfer function; lossless 8-bit results of 8-bit sources with the same encoding | ≤ 0.02 / 0.02 / 0.003 (S3, S4, S7, S14; references) | max 0.1, mean 0.01 |
| **12 bit** | Lossless AVIF at 12 bit | 0.23 / 0.20 / 0.12 (S4, S7) | max 0.5, mean 0.2 |
| **10 bit** | Lossless AVIF at 10 bit | 0.96 / 0.80 / 0.49 (S4) | max 1.5, mean 0.7 |
| **8 bit** | Other lossless 8-bit results with sRGB, Display P3 or BT.2020 primaries (from a source with more precision, or with its colour signalled differently, such as S11's ICC profile becoming CICP) | 1.4 / 1.0 / 0.21 (references, S11) | max 2.0, mean 0.3 |
| **8 bit, converted** | Lossless 8-bit results with sRGB, Display P3 or BT.2020 primaries whose values the conversion moved off the source's 8-bit grid: other primaries than the source's, or resized | 2.0–3.0 / 1.0–2.2 / 0.43–0.74 (S6, S11 to other primaries; S10 resized) | max 4, mean 1.0 |
| **ICC** | Lossless results whose colour goes through an ICC profile (Adobe RGB, custom primaries) | 16 bit: 4.8 / 6.3 / 0.52 (S12); 8 bit: 8.2 / 7.0 / 1.3 (S6, S12) | at 10 bit or more: max 6, mean 0.7; at 8 bit: max 10, mean 1.5 |
| **Lossy** | Lossy results, and every JPEG, at the test qualities: AVIF Q 60, JPEG XL, JPEG and WebP Q 90 | max 39–178 (at saturated edges) / 5.7–20.6 / 1.1–4.9 (S3–S14); in part 1, AVIF of S10 (12 MP, sharp detail): 116 / 25.6 / 5.0, and with a box of 1000×1000: 83 / 29.2 / 6.5 | p99 35, mean 8; no limit on max |

The limits leave room above the measured values for the core's own code and
for codec differences between the runners (Task 10); a result above its
limit fails the check. REQ-HDR adds the classes for tone mapping and gain
maps ([How HDR conversions are checked](hdr.md#how-hdr-conversions-are-checked)).
_(My call for the classes and the margins. Part 1 added **8 bit, converted**
and raised the **Lossy** limit from p99 25, mean 6, after its first
measurements, 2026-12-16: the feasibility check had no 8-bit results with
other primaries or resized, and no lossy result of S10.)_

## REQ-FMT-001: Supported source images

The core decides whether a file is a supported format by its content, not by
its extension. It accepts a file only when libvips opens it with one of the
loaders for the five supported formats: `pngload`, `jpegload`, `uhdrload`
(gain map JPEG), `jxlload`, `webpload`, and `heifload` for AVIF (AV1
compression). Every other libvips loader is blocked, so that a file never
reaches a loader for a format Light Accretor doesn't support (TIFF, PDF, SVG,
ImageMagick and the like). _(My call: it also limits what an untrusted file
can reach.)_

A file that isn't a supported format is reported as **not supported**, with
the reason, and skipped (vision, non-goals; _my call_ from the MVP). The
reason names the format when the core can tell it from the file's signature
(for example "HEIF with HEVC compression", "TIFF", "GIF"), and otherwise
says that the file isn't an image in a supported format. A HEIF file with
HEVC compression opens in libvips and fails only when its pixels are
decoded, so the core checks `heif-compression` right after opening (LV-12).
_(My call for the wording.)_

Other cases _(my calls)_:

- **Several frames** (animated WebP, APNG, AVIF sequences, animated JPEG XL):
  only the first frame is processed, and the result is a still image.
- **Greyscale** sources are processed as RGB, and their results are RGB.
- **CMYK** JPEGs are converted through their ICC profile, or libvips'
  default CMYK profile when they have none, and processed as RGB.
- **Damaged files:** a file that libvips can't decode, or that is truncated,
  is reported with the decoder's reason and skipped; the core neither
  crashes nor writes a partial result. libvips loads with `fail_on`
  `truncated`, so a truncated JPEG isn't silently filled with grey.
- **Orientation** is applied on loading ([REQ-META-005](metadata.md)).

**Acceptance criteria**

- **AC-FMT-001.1** Every sample, S1–S14, is accepted, and each is opened by
  the loader the feasibility check found (Task 2): `pngload` for S1, S2, S7
  and S14; `heifload` for S3; `jxlload` for S4, S12 and S13; `uhdrload` for
  S5 and S8; `jpegload` for S6, S10 and S11. A WebP made by the core's own
  `webpsave` is opened by `webpload`.
- **AC-FMT-001.2** A file with a supported format's content but another
  extension (S10 copied to `android2.png`) is accepted and read as a JPEG; a
  file with a supported extension but other content is not.
- **AC-FMT-001.3** A file whose content starts with a HEIF `ftyp` box with
  the brand `heic`, a TIFF file, a GIF file and a text file renamed to
  `.jpg` are each reported as not supported, with "HEIF (HEVC)", "TIFF",
  "GIF" and "not an image in a supported format" respectively in the reason,
  and the core does not crash.
- **AC-FMT-001.4** Loaders other than the six above are blocked: asking
  libvips through the core to load a TIFF file fails, even though the
  Windows build of libvips has a TIFF loader.
- **AC-FMT-001.5** An animated WebP with two frames of different colours
  gives a still result with the first frame's colour.
- **AC-FMT-001.6** A 1-band greyscale PNG and a CMYK JPEG (both made in the
  test with libvips) are accepted; their results are 3-band RGB, and the
  grey one has equal R, G and B within one 8-bit step.
- **AC-FMT-001.7** S10 cut to half of its length is reported as damaged and
  no result file is written for it.

## REQ-FMT-002: Recognising the colour encoding

The core recognises a source image's transfer function and colour
primaries, and whether it is SDR or HDR, in the order of D-2.3:

1. the `cicp-*` fields, when neither the primaries nor the transfer function
   is 2 ("unspecified", LV-4);
2. the `cicp` tag inside the ICC profile, read by the core (LV-10);
3. the ICC profile itself; a PQ profile is recognised by its `cicp` tag or
   by libjxl's `…_PeQ` description (LV-5);
4. a gain map (`uhdrload`);
5. otherwise sRGB.

For a gain map JPEG, steps 1–3 and 5 give the base image's encoding and the
gain map makes the image HDR. A source with the PQ or HLG transfer function,
or with a gain map, is HDR; a source with a linear transfer function (CICP
8, as libvips writes float JPEG XL) also counts as HDR, since its values may
go above SDR white. Every other source is SDR. _(My call for linear.)_

**Standard profiles.** An ICC profile whose primaries, white point and
transfer function match sRGB, Display P3 or BT.2020 with the sRGB transfer
function (within 0.001 in xy, and within 1% of the curve's value, or 0.0001
where it is below 0.01) counts as that standard encoding, so that a result
can carry it as CICP or as the core's own profile (REQ-FMT-005), and it is
decoded as that encoding (REQ-FMT-003). Any other profile is kept as the
source's own (Adobe RGB, ProPhoto, custom primaries); a gamma 2.2 curve is
not the sRGB one. _(My call.)_

**Acceptance criteria**

- **AC-FMT-002.1** The core recognises the samples as follows:

  | Sample | SDR or HDR | Transfer function | Colour primaries | Recognised from |
  | --- | --- | --- | --- | --- |
  | S1 `resolve/pq.png` | HDR | PQ | BT.2020 | the ICC profile's `cicp` tag (step 2) |
  | S2 `resolve/hlg.png` | HDR | HLG | BT.2020 | the ICC profile's `cicp` tag (step 2) |
  | S3 `lr/sample.avif` | HDR | PQ | BT.2020 | CICP (step 1) |
  | S4 `lr/sample.jxl` | HDR | PQ | BT.2020 | CICP (step 1) |
  | S5 `lr/sample.jpg` | HDR (gain map) | sRGB (base image) | Display P3 (base image) | the ICC profile, a standard profile (step 3), and the gain map (step 4) |
  | S6 `lr/sample-sdr.jpg` | SDR | the profile's (gamma 563/256) | Adobe RGB | the ICC profile (step 3) |
  | S7 `fh.png` | HDR | PQ | BT.2020 | CICP (step 1) |
  | S8 `android.jpg` | HDR (gain map) | sRGB (base image) | Display P3 (base image) | the ICC profile, a standard profile (step 3), and the gain map (step 4) |
  | S10 `android2.jpg`, rotated copy | SDR | sRGB | sRGB | the ICC profile, a standard profile (step 3) |
  | S11 `lr/sample-sdr2.jpg` | SDR | sRGB | Display P3 | the ICC profile, a standard profile (step 3) |
  | S12 `generated/prophoto-sdr.jxl` | SDR | the profile's (gamma 1.8) | custom (ProPhoto, D50 white) | the ICC profile (step 3; CICP is 2/2) |
  | S12 `generated/davinci-wg-pq.jxl` | HDR | PQ | custom (DaVinci Wide Gamut) | the ICC profile (step 3; CICP is 2/16) |
  | S13 `lr/sample-large.jxl` | HDR | PQ | BT.2020 | CICP (step 1) |
  | S14 `settings.png` | SDR | sRGB | sRGB | nothing (step 5) |

- **AC-FMT-002.2** A copy of S1 with its ICC profile removed is recognised as
  SDR sRGB (step 5), which shows that S1's HDR comes from the `cicp` tag.

## REQ-FMT-003: Decoding into the working colour space

Every source image is decoded into the working colour space of D-2.1, linear
scRGB float with 1.0 = SDR white = 203 nits, before it is resized or
tone-mapped, and every result is encoded from it. PQ and HLG use the
reference levels of D-2.2. Decoding follows the encoding found by
REQ-FMT-002:

- **CICP** (steps 1 and 2): the core sets all four `cicp-*` fields on a fresh
  copy of the image and calls `CICP2scRGB` without options (LV-3, D-1.6).
  Float input with PQ or HLG is first quantised to 16 bit (LV-2).
- **ICC profile** (step 3): `icc_import` (relative colorimetric, XYZ) and
  `XYZ2scRGB`. A **standard profile** (REQ-FMT-002) is decoded like the
  standard encoding it counts as, with `CICP2scRGB`: lcms is less accurate
  near black (the `ramp` reference as an 8-bit lossless WebP with the core's
  sRGB profile was off by ΔE ITP max 2.2 through lcms, 1.4 through
  `CICP2scRGB`), and a result then decodes the same whether its colour is
  signalled by CICP or by the core's profile. _(My call, part 1.)_
  **HDR with custom primaries** (a PQ or HLG ICC profile) is
  decoded by the core's own colour code instead: the matrix from the
  profile's primaries and white point, and the core's PQ or HLG curve,
  because lcms is inaccurate with PQ profiles (LV-5, D-1.4).
- **Gain map JPEG** (step 4): the base image is decoded through its ICC
  profile; its HDR rendition is for REQ-HDR.
- **Nothing** (step 5): decoded as sRGB.

`heifload` gives 10- and 12-bit AVIF as 16-bit values shifted left (1023
becomes 65472), which would decode about 0.1% too dark (ΔE ITP up to 0.5 in
bright PQ); the core scales them to the full 16-bit range first (LV-24).
_(My call, part 1.)_

**Acceptance criteria**

- **AC-FMT-003.1** S3, S4, S7 and S13 decoded by the core match the same
  pixels decoded by the core's own PQ and BT.2020 code, independently of
  libvips, within the **Exact** limit.
- **AC-FMT-003.2** S1 and S2 decoded by the core match their pixels decoded
  as PQ and HLG BT.2020 by the core's own code within the **Exact** limit.
- **AC-FMT-003.3** S12 `davinci-wg-pq.jxl` (S4 converted to DaVinci Wide
  Gamut) decoded by the core matches S4 decoded by the core within ΔE ITP
  max 0.1, mean 0.03. _(My call for the limit: the first measurement, in
  part 1, gave 0.04 / 0.019.)_
- **AC-FMT-003.4** S12 `prophoto-sdr.jxl` (S6 converted to ProPhoto RGB)
  decoded by the core matches S6 decoded by the core within the **ICC**
  limit at 8 bit. (Part 1 measured 8.5 / 3.7 / 1.08: the sample tool made
  S12 from S6 decoded by ffmpeg, whose JPEG decoder differs from libjpeg's,
  so the two don't hold quite the same pixels; _my call_ for the 8-bit
  limit.)
- **AC-FMT-003.5** The `ramp` and `patches` references saved as 32-bit float
  JPEG XL with PQ and HLG BT.2020 decode within the **Exact** limit (the LV-2
  workaround); without the workaround the same files are off by more than
  ΔE ITP 100, which shows the test can fail.

## REQ-FMT-004: Non-compliant HDR PNGs

A **non-compliant HDR PNG** from DaVinci Resolve (S1, S2), which describes HDR
only with the `cicp` tag of an ICC v4.4 profile in `iCCP`, is read as HDR
(REQ-FMT-002, REQ-FMT-003) and written as a compliant result: an HDR PNG
result has a `cICP` chunk and no `iCCP` (REQ-FMT-005), which is the repair
the brief describes (§2).

_Limited:_ files from other applications are covered when the same repair
covers them; the HDR PNG prototype (brief §5, step 3) finds out which, and
any other repair is deferred (MVP area 1).

**Acceptance criteria**

- **AC-FMT-004.1** S1 written as an HDR PNG keeping its transfer function and
  primaries has a `cICP` chunk 9/16/0/1, no `iCCP` chunk, and matches S1's
  decode within the **Exact** limit.
- **AC-FMT-004.2** S2 written the same way has a `cICP` chunk 9/18/0/1, no
  `iCCP` chunk, and matches S2's decode within the **Exact** limit.

## REQ-FMT-005: Writing results

A result is written in the output's format, with the extension `.png`,
`.jpg`, `.jxl`, `.avif` or `.webp`, and follows its format's specification.
Its colour metadata is set by the core, never carried over from the source:
before encoding, the core removes the source's ICC profile and `cicp-*`
fields from a fresh copy and sets the result's own (LV-13, D-2.8, D-1.6).
How each result is tagged:

| Result | PNG | AVIF | JPEG XL | JPEG | WebP |
| --- | --- | --- | --- | --- | --- |
| **HDR** (PQ or HLG; D-2.8) | 16 bit; `cICP` P/T/0/1; no `iCCP` | 10 or 12 bit; `nclx` P/T/M/1; no ICC profile | 16 bit; enum colour encoding; no ICC profile | gain map JPEG (REQ-HDR) | – (SDR only) |
| **SDR**, sRGB, Display P3 or BT.2020 primaries | `cICP` P/13/0/1 and the matching profile in `iCCP` | `nclx` P/13/M/1; no ICC profile | enum colour encoding (primaries, sRGB transfer function); no ICC profile | the matching profile | the matching profile |
| **SDR**, Adobe RGB or custom primaries (kept from the source) | the source's profile in `iCCP` | the source's profile | the source's profile | the source's profile | the source's profile |

P is the CICP primaries code (1 sRGB, 12 Display P3, 9 BT.2020), T the
transfer function (16 PQ, 18 HLG, 13 sRGB) and M the AVIF matrix
(REQ-FMT-009). "The matching profile" is an ICC profile that the core makes
itself for sRGB, Display P3 or BT.2020 with the sRGB transfer function: a
small matrix-and-curve profile, so that Display P3 isn't libvips' compact
`p3` (LV-7) and no third party's profile is copied into results. _(My call:
own profiles, and a profile in SDR PNGs next to `cICP` for applications that
read only ICC.)_

**sRGB profile.** An untagged image is shown as sRGB by browsers, so the
profile of an SDR result with sRGB primaries can be left out to save about
500 bytes, which matters for small thumbnails. Whether it is written is an
output setting, **sRGB profile**: **on** (the default) writes it as the
table says; **off** writes a JPEG or WebP result with sRGB primaries with no
ICC profile, and a PNG result with `cICP` 1/13/0/1 but no `iCCP`. It
doesn't apply to any other result: Display P3, BT.2020, Adobe RGB and
custom primaries always carry their profile, and AVIF and JPEG XL carry
CICP, which costs a few bytes. (Owner decision, 2026-12-15, for the option;
_my call_ for the default and for PNG.)

The libvips workarounds of D-1.5 apply: JPEG XL is saved at 8 or 16 bit,
never 10 or 12 (LV-1); AVIF is saved with the aom encoder, and at 10 or 12
bit its 16-bit values are scaled so that `heifsave`, which truncates, stores
the nearest code (LV-24); an HDR result is clipped to its gamut before
`scRGB2CICP`, which would clip HLG only after the inverse OOTF and change
the brightness of colours outside the gamut (LV-6); an SDR JPEG is
encoded to 8 bit before `jpegsave`, without CICP or gain map fields, so that
`jpegsave` doesn't turn it into a gain map JPEG (LV-20). A JPEG XL result
never carries an ICC profile for a standard encoding, so that it gets an
enum colour encoding with any libjxl (LV-23).

A result larger than its format allows (for example more than 16383 pixels
on a side for WebP) is an error that names the limit, and no file is
written. _(My call.)_

**Acceptance criteria**

- **AC-FMT-005.1** The `ramp` and `patches` references written as HDR (PQ and
  HLG; BT.2020 and Display P3) as PNG, AVIF (10 and 12 bit) and JPEG XL carry
  the tags of the table, with no ICC profile, and pass the check for their
  class (**Exact**, **12 bit**, **10 bit**; lossy AVIF and JPEG XL at the
  test qualities: **Lossy**).
- **AC-FMT-005.2** The same references written as SDR with sRGB, Display P3
  and BT.2020 primaries in every format carry the tags of the table and pass
  the **8 bit** check when lossless (PNG, AVIF, JPEG XL, WebP) and the
  **Lossy** check otherwise. In particular, the P3 red patch in a lossless
  WebP with Display P3 primaries passes **8 bit** (it was off by 8.0 with
  libvips' `p3`, LV-7).
- **AC-FMT-005.3** S6 written with its primaries kept, in every format,
  carries S6's "Adobe RGB (1998)" profile and no `cICP` or `nclx`, and passes
  the **ICC** check (8 bit) when lossless and **Lossy** otherwise. A lossy
  JPEG XL carries the same encoding as a structured colour encoding
  instead, which libjxl makes from a profile it can describe, and which
  libvips loads as an equivalent profile (the same colorants and curves).
- **AC-FMT-005.4** S11 written as a lossless AVIF and a JPEG XL with its
  primaries kept carries `nclx` 12/13 and an enum Display P3 encoding
  respectively, and neither carries S11's "Display P3" profile (LV-13).
- **AC-FMT-005.5** Every JPEG XL result with HDR is 16 bit; an HDR JPEG XL
  output never uses 10 or 12 bit, whatever its settings say (LV-1).
- **AC-FMT-005.6** Every SDR JPEG result of an HDR source loads with
  `jpegload` as a plain JPEG, with no gain map (LV-20).
- **AC-FMT-005.7** A 16384×16 image written as WebP is an error that names
  the 16383-pixel limit, and no file is left behind.
- **AC-FMT-005.8** S10 written as JPEG, WebP and PNG with **sRGB profile**
  off has no ICC profile (and the PNG still has `cICP` 1/13/0/1), is smaller
  than with the setting on, and has the same pixels. S11 written with the
  setting off still carries the core's Display P3 profile.

## REQ-FMT-006: Colour primaries

The **colour primaries** of a result are an output setting:

- **Keep** (the default): the source's primaries;
- **sRGB**, **Display P3** or **BT.2020**: the result is converted to them.

Adobe RGB and custom primaries are only ever kept, in an ICC profile, never
chosen as a target (MVP area 1). Rules _(from the MVP)_:

- HDR results can only use Display P3 or BT.2020, because CICP has no code
  for other primaries. An HDR result of a source with other primaries (for
  example S12's DaVinci Wide Gamut, or sRGB) is converted to BT.2020. This
  covers HDR JPEG XL with custom primaries, which libvips can't write
  (D-2.8). _(My call, from the MVP.)_
- A gain map JPEG's base image is always Display P3 (D-2.6); the setting
  doesn't apply to it (REQ-HDR).
- Colours outside the result's gamut are clipped (D-2.5); there is no gamut
  mapping.

**Acceptance criteria**

- **AC-FMT-006.1** The `patches` reference written with sRGB, Display P3 and
  BT.2020 primaries as lossless 16-bit PNG passes the **Exact** check against
  the reference clipped to each gamut: the patches outside the gamut are
  clipped as expected, the ones inside are unchanged.
- **AC-FMT-006.2** S11 (Display P3) written with sRGB primaries as a PNG
  carries `cICP` 1/13/0/1 and the core's sRGB profile; S6 (Adobe RGB) written
  with Display P3 primaries carries `cICP` 12/13/0/1 and the core's Display
  P3 profile.
- **AC-FMT-006.3** S12 `davinci-wg-pq.jxl` written as HDR AVIF and JPEG XL with
    its primaries kept is BT.2020 (`nclx` 9/…, enum Rec.2100 primaries) and
  matches S4 written the same way within the **12 bit** limit (AVIF 12 bit)
  and AC-FMT-003.3's limit (JPEG XL), because both come from the same
  picture. (Part 1 measured the JPEG XL at 0.04 / 0.019, the decodes' own
  difference, which is above the **Exact** mean.)
- **AC-FMT-006.4** An HDR source with sRGB primaries (the `ramp` reference
  saved as a float JPEG XL by libvips, which loads as CICP 1/8, linear
  BT.709) written as an HDR AVIF with its primaries kept is BT.2020
  (`nclx` 9/…), not sRGB, and passes the **12 bit** check.
- **AC-FMT-006.5** S12 `prophoto-sdr.jxl` written with its primaries kept, in
  every format, carries its ProPhoto profile (lossy JPEG XL: an equivalent
  one, as in AC-FMT-005.3); written with sRGB primaries it
  carries `cICP` 1/13 (PNG) or the core's sRGB profile (JPEG).

## REQ-FMT-007: Transparency

Transparency is kept in PNG, AVIF, JPEG XL and WebP results. A JPEG result
flattens it onto the output's **background colour** (D-3.4), because
`jpegsave` would otherwise flatten it onto black without a word (LV-15). The
background colour is an output setting, an sRGB colour such as `#ffffff`;
the default is white _(my call, from the MVP)_. Flattening is done in linear
light, in the working colour space. _(My call.)_ The background colour also
applies to a gain map JPEG result (REQ-HDR), where white is SDR white.

**Acceptance criteria**

- **AC-FMT-007.1** S14 (RGBA) written as lossless PNG, AVIF, JPEG XL and WebP
  keeps its alpha band exactly; written as lossy AVIF, JPEG XL and WebP at
  the test qualities, its alpha is within 5/255 of the source's.
- **AC-FMT-007.2** S14 written as a JPEG with the default background is a
  black icon on white: a corner pixel is (255, 255, 255) within one step,
  and the icon's pixels stay black.
- **AC-FMT-007.3** S14 written as a JPEG with the background `#ff0000` has
  a red corner pixel (255, 0, 0) within 10 steps: in a 24×24 icon every 8×8
  block touches the icon, and JPEG rings next to its edges (part 1 measured
  (255, 7, 2)). _(My call.)_

## REQ-FMT-008: Encoding settings

An output has these encoding settings, per format. A setting that doesn't
apply to the output's format, or to its HDR handling, is ignored. A value
outside its range is an error that names the setting and the range.
_(My call.)_

| Setting | Formats | Values | Default |
| --- | --- | --- | --- |
| **Quality** | JPEG, gain map JPEG (the base image and the gain map together), AVIF, JPEG XL, WebP, when lossy | 1–100 | JPEG 90, gain map JPEG 90, AVIF 60, JPEG XL 90, WebP 90 |
| **sRGB profile** | SDR results with sRGB primaries in PNG, JPEG and WebP (REQ-FMT-005) | on, off | on |
| **Lossless** | AVIF, JPEG XL, WebP (PNG is always lossless, JPEG never) | on, off | off |
| **Bit depth** | AVIF: 10 or 12 for HDR, 8, 10 or 12 for SDR. PNG: 8 or 16 for SDR, always 16 for HDR. JPEG XL: 8 or 16 for SDR, always 16 for HDR (LV-1). JPEG and WebP: 8 only | Auto, or one of the depths the format allows | Auto |
| **Effort** | AVIF 0–9, JPEG XL 1–9, WebP 0–6, PNG 0–9 (higher: smaller files, slower) | the encoder's own scale | AVIF 4, JPEG XL 7, WebP 4, PNG 6 |

- **Quality defaults** are the qualities the feasibility check used, whose
  results the owner checked in the browser (Tasks 3–5). _(My call.)_
- **Bit depth "Auto"** is 8 bit for SDR results, except that an SDR source
  with more than 8 bits per channel (such as S12 `prophoto-sdr.jxl`) gives
  16 bit in PNG and JPEG XL and 10 bit in AVIF, so that it doesn't band. An
  HDR AVIF is 10 bit. PNG and JPEG XL HDR results are always 16 bit.
  _(My call.)_
- **Effort** uses each encoder's own scale and default rather than one
  common scale, so that it maps to the encoder without a conversion. JPEG XL
  stops at 9: libjxl's effort 10 is far slower for little gain.
  _(My call.)_

**Acceptance criteria**

- **AC-FMT-008.1** An output with no encoding settings is written with the
  defaults of the table: a JPEG of S10 and one written with quality 90 are
  identical, and so for every format.
- **AC-FMT-008.2** For each lossy format, a result of S7 at quality 30 is
  smaller than one at quality 90, and the quality-90 one has the lower
  ΔE ITP mean.
- **AC-FMT-008.3** Lossless on: lossless AVIF, JPEG XL and WebP results of
  S14 pass the **Exact** check and those of S11 the **8 bit** check;
  quality makes no difference to them.
- **AC-FMT-008.4** Bit depth Auto: S12 `prophoto-sdr.jxl` written as SDR PNG,
  JPEG XL and AVIF is 16, 16 and 10 bit; S10 written the same way is 8, 8
  and 8 bit; S7 written as HDR AVIF is 10 bit.
- **AC-FMT-008.5** A bit depth the format doesn't allow for the result (12
  for a PNG, 10 for a JPEG XL, 16 for an HDR AVIF) is an error that names the
  allowed depths.
- **AC-FMT-008.6** For AVIF, JPEG XL, WebP and PNG, the result of S7 at the
  lowest effort is at least as large as at the highest, and it is written
  faster. JPEG XL is lossless here: lossy libjxl spends a higher effort on
  quality at the same distance, and its file can grow (part 1: 11.7 KB at
  effort 1, 12.1 KB at 9).
- **AC-FMT-008.7** Quality 0 or 101, effort 10 for JPEG XL and effort 7 for
  WebP are each an error that names the setting and its range.

## REQ-FMT-009: How the settings map to the encoders

Each format is written by one libvips saver, with these options. Options not
listed keep libvips' defaults. _(My call for the fixed options.)_

| Format | Saver | From the settings | Fixed by the core |
| --- | --- | --- | --- |
| PNG | `pngsave` | `bitdepth` 8 or 16; `compression` = effort | `filter` all (libpng's adaptive filtering), `interlace` off, `palette` off |
| JPEG | `jpegsave` | `Q` = quality | `optimize_coding` on, `interlace` off, `subsample_mode` auto (4:4:4 from Q 90, 4:2:0 below) |
| Gain map JPEG | `uhdrsave` (REQ-HDR) | `Q` = quality, for both the base image and the gain map (`uhdrsave` has one) | `keep` always includes `Gainmap` (LV-21, D-3.3) |
| AVIF | `heifsave` | `Q` = quality; `lossless`; `bitdepth`; `effort` | `compression` av1, `encoder` aom (D-1.5), `subsample_mode` auto; matrix coefficients 0 (RGB) when lossless, otherwise 9 for BT.2020 primaries and 1 for the others, set as `cicp-matrix-coefficients` (LV-8) |
| JPEG XL | `jxlsave` | `Q` = quality; `lossless`; `bitdepth` 8 or 16 (LV-1); `effort` | `distance` from `Q` (not set), `tier` 0, `interlace` and `progressive` off |
| WebP | `webpsave` | `Q` = quality; `lossless`; `effort` | `smart_subsample` on (sharper saturated edges in 4:2:0), `alpha_q` 100, `exact` off, `near_lossless` off, `preset` default |

`keep` is set from the metadata setting ([REQ-META](metadata.md)) for every
saver.

**PNG `filter`.** Measured in part 1 (2026-12-16, effort 6) against
libvips' default, no filter: all filters (libpng's adaptive filtering) made
S10 29% smaller (17.3 against 24.2 MB), S1 16% and S11 21% smaller, and S7
33% larger (15.4 against 11.6 MB); no single filter was best on every
sample. Writing took about twice as long (S10: 0.83 against 0.48 s), which
is small next to the rest of the pipeline. `filter` all stays.

**Acceptance criteria**

- **AC-FMT-009.1** Each saver is called with the options of the table: the
  core's encoder settings for each format, as the tests read them back from
  the core, equal the table for the defaults and for a non-default value of
  each setting.
- **AC-FMT-009.2** A lossy AVIF result of S7 has `nclx` matrix 9, a lossy
  AVIF result of S10 has matrix 1, and a lossless AVIF result of either has
  matrix 0.
- **AC-FMT-009.3** A JPEG result at quality 95 is 4:4:4 and one at quality 85
  is 4:2:0 (read back as `jpeg-chroma-subsample`).

## Open questions

- **Known limitation:** a lossy JPEG XL source with a real ICC profile (from
  other software) loads in libvips as clipped, banded 8-bit linear sRGB
  (LV-23); the core can't fix that without its own JPEG XL decoding. No
  sample has one. It is noted here and not covered by a criterion.
  _(My call.)_
