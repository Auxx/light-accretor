# HDR conversions

> Status: **Approved** (owner, 2026-12-15)

This file covers what happens to the dynamic range of a source image: the
**HDR handling** setting, PQ ↔ HLG, **tone mapping** (HDR → SDR), making a
**gain map JPEG** from a PQ or HLG source, and converting a gain map JPEG to
PQ, HLG, SDR or another gain map JPEG. It is MVP area 2,
[HDR conversions](../product/mvp.md#2-hdr-conversions-req-hdr). How a source
is recognised and decoded, and how results are tagged, are
[REQ-FMT](formats.md); resizing a gain map JPEG is
[REQ-SIZE-006](sizing.md#req-size-006-gain-map-jpeg-sources); XMP in gain map
JPEGs is [REQ-META-008](metadata.md#req-meta-008-xmp-in-gain-map-jpegs).
Checks use the method and the ΔE ITP limits in
[REQ-FMT](formats.md#how-conversions-are-checked), plus the classes below.

It cites D-2 in the [architecture decisions](../architecture/decisions.md)
and the LV issues in [libvips-issues.md](../prototype/libvips-issues.md).
Points marked _(My call.)_ come from the MVP with that mark or were decided
while writing this file.

## How HDR conversions are checked

The classes of REQ-FMT apply to every result. HDR conversions add these
_(my calls, from the measurements cited)_:

| Class | Results | Measured (max / p99 / mean) | Limit |
| --- | --- | --- | --- |
| **Tone mapped** | SDR results of HDR sources, and the base images of gain map JPEGs | – | the source tone-mapped by the test's own reference curve (REQ-HDR-003) and clipped to the result's gamut is the expected image; the result's encoding class of REQ-FMT applies (**8 bit, converted** when lossless 8 bit, since tone mapping moves every value off the source's grid; **Lossy** otherwise) (owner decision, 2026-12-16) |
| **Gain map** | The HDR rendition of a gain map JPEG the core made, against the source clipped to Display P3 | full-resolution map, Q 90 (`gainmap-res`, 2026-12-15): references 3.2 / 4.9 / 0.76; samples S1–S13 mean 1.4–4.4, peak kept 0.94–1.00 | references: max 5, mean 1.0; samples: mean 5.5, and the rendition's brightest value at least 0.9 of the source's |
| **Gain map applied** | The core's own gain map application at full boost, against `UHDR2scRGB` | 0.28 / – / 0.05 (S5, S8; Task 5) | max 0.5, mean 0.1 |
| **Gain map kept** | A gain map JPEG re-encoded from a gain map JPEG at the same size, HDR rendition against the source's | mean 2.6 (S5), 0.5 (S8) (Task 5) | mean 4.0 |

## REQ-HDR-001: HDR handling

**HDR handling** is an output setting. Which choices it offers depends on
the output's format (MVP area 2):

| Output format | Choices for an HDR source | Default |
| --- | --- | --- |
| PNG, AVIF, JPEG XL | **HDR, HLG**; **HDR, PQ**; **SDR** (tone mapping) | HDR, HLG (vision goal 2) |
| JPEG | **Gain map JPEG**; **SDR** (tone mapping) | Gain map JPEG _(my call, from the MVP)_ |
| WebP | SDR only (tone mapping) | – |

A choice the format doesn't offer (PQ for a JPEG, a gain map for a PNG,
HDR for a WebP) is an error that names the allowed choices. _(My call.)_

What each choice does, by kind of source:

| Source | HDR (HLG or PQ) | Gain map JPEG | SDR |
| --- | --- | --- | --- |
| HDR, PQ or HLG | written with the chosen transfer function (REQ-HDR-002) | made by the core (REQ-HDR-004) | tone-mapped (REQ-HDR-003) |
| Gain map JPEG | its HDR rendition at the file's full boost (REQ-HDR-005) | its own base image and gain map, resized, not made again (REQ-HDR-006) | its own base image, resized, not tone-mapped (REQ-HDR-007) |
| SDR | SDR, in the output's format (no inverse tone mapping) | a plain JPEG, without a gain map | SDR |

The SDR rows are owner decisions (MVP area 2, 2026-12-15): an SDR source
stays SDR, and a gain map JPEG's SDR result is its own base image. A source
counts as HDR as REQ-FMT-002 says.

**Acceptance criteria**

- **AC-HDR-001.1** With no HDR handling set, S3 gives an HLG result as PNG,
  AVIF and JPEG XL, a gain map JPEG as JPEG, and an SDR result as WebP.
- **AC-HDR-001.2** S10 (SDR) with each format's default HDR handling gives
  SDR results: the AVIF has `nclx` 1/13, the PNG `cICP` 1/13, and the JPEG
  loads with `jpegload` and has no gain map.
- **AC-HDR-001.3** HDR handling "PQ" for a JPEG, "gain map" for a PNG and
  "HDR" for a WebP are each an error that names the allowed choices, and no
  result is written.

## REQ-HDR-002: HDR results, PQ and HLG

An HDR source is written as HDR with the output's transfer function, HLG
or PQ, whatever its own: an HDR source in one transfer function can be
written in the other (MVP area 2). The working colour space and the
reference levels are those of D-2.1 and D-2.2: PQ with SDR white at 203
nits, HLG with the BT.2100 OOTF for a 1000-nit display, so an HLG result
clips above 1000 nits. Colour primaries and bit depth follow REQ-FMT-006 and
REQ-FMT-008, and the tags REQ-FMT-005.

**Light levels** (D-2.8). The source's `clli-*` fields are never copied.
An HDR PNG or AVIF result gets its own content light level, computed by
the core from the result's pixels after any clipping, in the result's
primaries: MaxCLL is the largest max(R,G,B) in nits, MaxFALL the average of
max(R,G,B) in nits. An HDR JPEG
XL result gets an intensity target (`stonits`, LV-11): MaxCLL, but at least
203 nits, for PQ, and 1000 nits for HLG. SDR results have neither.
_(My call: recomputed always, rather than kept when unchanged, since
resizing changes MaxCLL too.)_

**Acceptance criteria**

- **AC-HDR-002.1** S3 (PQ) written as a lossless 16-bit JPEG XL and PNG with
  HLG has the HLG tags (enum and `cICP` 9/18) and passes the **Exact** check
  against S3 clipped at 1000 nits (as HLG expects).
- **AC-HDR-002.2** S2 (HLG) written as a lossless 16-bit PNG with PQ has
  `cICP` 9/16 and passes the **Exact** check against S2's decode.
- **AC-HDR-002.3** The `ramp` reference (0 to 10× SDR white) written as HLG
  has every value above 1000 nits at 1000 nits and every value below
  unchanged (**Exact**, lossless 16-bit PNG); written as PQ, nothing is
  clipped.
- **AC-HDR-002.4** S3 written as an HDR PNG and a lossless AVIF with PQ has
  a content light level whose MaxCLL is within 2% of the largest max(R,G,B)
  of the decoded result in nits (S3's file says 704 nits); with HLG, MaxCLL
  is at most 1000 nits. S3 written as SDR has no content light level. (Lossless,
  because MaxCLL describes the signal the core encodes; a lossy AV1 decode
  overshoots the brightest pixel, by 8.5% for S3. Owner decision,
  2026-12-16.)
- **AC-HDR-002.5** S3 written as a PQ JPEG XL has an intensity target equal
  to its MaxCLL; written as HLG, 1000 nits (read with the core's own JPEG XL
  header reader, REQ-HDR-003).

## REQ-HDR-003: Tone mapping

An HDR source with an SDR result is **tone-mapped**, and so is the base
image of a gain map JPEG the core makes (D-2.5, D-2.6). The tone curve is
the core's own, written in Rust over the pixel buffer:

- It works on max(R,G,B) of each pixel, in the result's colour primaries,
  and scales R, G and B by the same factor, so hue and saturation are kept.
  Colours outside the result's gamut are then clipped (D-2.5).
  _(My call for "in the result's primaries".)_
- **The knee curve** (D-2.5): the identity up to the knee, then an extended
  Reinhard roll-off with slope 1 at the knee that maps the source's peak to
  SDR white. With the knee k and the peak p (both × SDR white), a value
  y > k becomes k + (1 − k)·t·(1 + t/tp²)/(1 + t), with t = (y − k)/(1 − k)
  and tp = (p − k)/(1 − k). When the peak is at most SDR white, values above
  SDR white clip.
- **The knee** is an output setting, from 0.25 to 0.95 × SDR white in steps
  of 0.05; the default is **0.75** (owner decision, D-2.5). It applies to
  SDR results of HDR sources and to the base image of a gain map JPEG.
  _(My call for the range and the step.)_
- **The source's peak**, in order (owner decision, D-2.5): the MaxCLL of
  `clli-*` (PNG `cLLI`, AVIF `clli`); the JPEG XL intensity target, which the
  core reads from the file's header itself (LV-11); a gain map's
  `hdr-capacity-max` × SDR white; otherwise the 99.9th percentile of
  max(R,G,B) in BT.2020, measured on the full-size decoded image, before
  resizing, over the pixels that aren't fully transparent (owner decision,
  2026-12-16).
  A peak below SDR white counts as SDR white. _(My call for the last
  sentence.)_

**Acceptance criteria**

- **AC-HDR-003.1** The curve with the knee 0.75 and the peak 10× maps 0.5,
  1, 2, 4 and 8× SDR white to 0.50, 0.88, 0.96, 0.98 and 1.00 (within
  0.005; the feasibility check's table, Task 7); it is the identity below
  the knee, has slope 1 at the knee (within 0.001), maps the peak to 1.0
  exactly, and rises monotonically.
- **AC-HDR-003.2** A tone-mapped pixel keeps its ratios R:G:B (within
  0.1%) when it is inside the result's gamut.
- **AC-HDR-003.3** The core finds these peaks: S3, 704 nits (MaxCLL); S7,
  562 nits (MaxCLL); S4, 704 nits and S13, 604 nits (the JPEG XL intensity
  target); S1 and S2, the 99.9th percentile of max(R,G,B) of their decoded
  pixels in BT.2020, as the test computes it independently (within 1%); the
  `ramp` reference, 9.96×.
- **AC-HDR-003.4** S3, S4, S7 and S1 written as lossless 8-bit SDR PNGs pass
  the **Tone mapped** check: they match the source tone-mapped by the test's
  own reference implementation of the curve (written from the formula
  above, not from the core's code) within the **8 bit, converted** limit.
  (Not **8 bit**: rounding a smooth HDR source onto the 8-bit BT.2020 grid
  alone gives max 3.1–3.6, mean 0.54–0.79, while the same results at 16 bit
  match within mean 0.003. Owner decision, 2026-12-16.)
- **AC-HDR-003.5** Tone mapping doesn't darken the picture: the mean
  luminance of S3's and S7's SDR results is within 10% of the same source
  simply clipped at SDR white (the feasibility check measured 0.26 against
  0.27, and 0.24 against 0.24).
- **AC-HDR-003.6** S3 with the knee at 0.5 gives a darker SDR result than
  with 0.95 in the highlights (pixels between 1× and 3× SDR white in the
  source), and the same result below 0.5× SDR white.
- **AC-HDR-003.7** A knee of 0.2, 1.0 or 0.77 is an error that names the
  setting, its range and its step.

## REQ-HDR-004: PQ or HLG → gain map JPEG

The core makes a gain map JPEG's base image and gain map itself, and
`uhdrsave` only packages them (D-2.6); libultrahdr's own path is never used,
because its base image is dark, its gain map always spans 49× and it is
BT.709 only (LV-16).

- **Base image:** the source tone-mapped with the output's knee
  (REQ-HDR-003) into **Display P3, 8 bit**, with the sRGB transfer function
  and the core's Display P3 profile (D-2.6, REQ-FMT-005). The colour
  primaries setting doesn't apply (REQ-FMT-006).
- **Gain map:** **3 bands** (D-2.6), at the **full resolution** of the base
  image, with no filtering. Each band is log2((HDR + 1/64) / (SDR + 1/64))
  for its channel in Display P3, where HDR is the source clipped to Display
  P3 and SDR the base image as it decodes. Each band is stored in 8 bits,
  linearly between its smallest and largest gain, with gamma 1. (Owner
  decision, 2026-12-15, after the measurement below.)
- **Metadata:** `min_content_boost` and `max_content_boost` per channel are
  the smallest and largest gain in that band, so the gain map spans the
  content's real range; `offset_sdr` and `offset_hdr` are 1/64;
  `hdr_capacity_min` is 1 and `hdr_capacity_max` the largest
  `max_content_boost`; `use_base_colour_space` is on. D-2.6's "set from the
  source's peak" is met this way: the largest gain is where the source is
  brightest relative to its base.
- **Encoding:** `uhdrsave` with the output's quality for both images
  (REQ-FMT-009) and `keep` including `Gainmap`; XMP as REQ-META-008;
  transparency flattened onto the background colour (REQ-FMT-007).
- A source with nothing above SDR white still gives a gain map JPEG, whose
  gain map is close to 1×. _(My call.)_

**Why full resolution.** The `gainmap-res` check in the spike
(`spikes/libvips-check`, 2026-12-15) made each HDR sample into a gain map
JPEG with the gain map at full, half and quarter resolution, reduced with
four filters (point, box, max, box+max), and compared the HDR rendition that
viewers show (`UHDR2scRGB`, bilinear upsampling) with the source:

| Gain map | Brightest value kept (S1, S2, S3, S4, S7, S13) | Halo: pixels above SDR white and > 10% too bright | File size against full |
| --- | --- | --- | --- |
| Full resolution | 0.94–1.00 | 0% | 100% |
| Half, point (Task 9's prototype) | 0.67–0.97 | ≤ 0.15% | 72–87% |
| Half, box | 0.68–0.95 | ≤ 0.05% | 72–87% |
| Half, box+max | 0.89–1.00 | ≤ 0.38% | 72–87% |
| Quarter, box+max | 0.90–0.99 | ≤ 3.5% | 66–84% |

The mean ΔE ITP was within 0.1–0.4 of each other for every option, but at a
sharp HDR edge (the `ramp` and `patches` references) every reduced gain map
was off by ΔE ITP 42–71, against 3 at full resolution. Lightroom also writes
full-resolution gain maps (S5).

**Acceptance criteria**

- **AC-HDR-004.1** S1, S2, S3, S4, S7 and S13 written as gain map JPEGs load
  with `uhdrload` and a gain map of 3 bands at the image's size; the base
  image carries the core's Display P3 profile; `hdr-capacity-max` is the
  largest `max-content-boost` and is not 49.26 (S3: between 3 and 4.5).
- **AC-HDR-004.2** Their HDR renditions pass the **Gain map** check for
  samples; the `ramp`, `patches` and `highlights` references pass it for
  references.
- **AC-HDR-004.3** Their base images, decoded as plain JPEGs, pass the
  **Tone mapped** check (**Lossy**) against the source tone-mapped into
  Display P3 with the knee 0.75.
- **AC-HDR-004.4** S3 written with the colour primaries setting at sRGB still
  has a Display P3 base image.
- **AC-HDR-004.5** S14 made into an HDR source by the test (scaled to 4×
  SDR white, alpha kept) written as a gain map JPEG is flattened onto white:
  its base image's corner pixel is (255, 255, 255) within one step.

## REQ-HDR-005: Gain map JPEG → PQ or HLG

A gain map JPEG source with an HDR result is converted at the **file's full
boost** (its `hdr-capacity-max`): that is the rendition its author made
(D-2.7). The core applies the gain map itself, with the ISO 21496-1 weight
(here 1), so that the preview and a later headroom setting use the same
code (D-2.7). The result is then written as REQ-HDR-002 says.

_Limited:_ there is no headroom setting (MVP area 2).

**Acceptance criteria**

- **AC-HDR-005.1** The core's gain map application on S5 and S8 at full
  boost passes the **Gain map applied** check against `UHDR2scRGB`.
- **AC-HDR-005.2** S5 and S8 written as lossless 16-bit PQ JPEG XL pass the
  **Exact** check against the core's own HDR rendition of the source, and
  peak at 709 and 1018 nits (within 2%).
- **AC-HDR-005.3** S8 written as a lossless 12-bit HLG AVIF passes the
  **12 bit** check against the core's own HDR rendition clipped at 1000
  nits.
- **AC-HDR-005.4** No PQ or HLG result of S5 or S8 carries `gainmap-*`
  fields or a gain map.

## REQ-HDR-006: Gain map JPEG → gain map JPEG

A gain map JPEG source with a gain map JPEG result keeps its own base image
and gain map: they are resized and cropped together (REQ-SIZE-006) and
re-encoded at the output's quality, not made again from the HDR rendition
(MVP area 2, _my call_). The gain map keeps its bands, its scale factor and
its metadata, and the base image keeps its own colour primaries; the knee
and the colour primaries settings don't apply.

**Acceptance criteria**

- **AC-HDR-006.1** S5 and S8 written as gain map JPEGs at their own size pass
  the **Gain map kept** check.
- **AC-HDR-006.2** S8's result has a 1-band gain map the size of the
  source's (505×505, about a quarter of the image's), and S5's a 3-band one
  at full size, with the same `max-content-boost` and `hdr-capacity-max` as
  the source. (Owner decision, 2026-12-16: S8's gain map is 1/4.5 of the
  image, not a quarter.)

## REQ-HDR-007: Gain map JPEG → SDR

A gain map JPEG source with an SDR result gives its own **base image**,
resized: it isn't tone-mapped from the HDR rendition (owner decision, MVP
area 2). The base image is decoded and resized like any SDR source
(REQ-FMT-003, REQ-SIZE-004), and its colour primaries follow the setting.

**Acceptance criteria**

- **AC-HDR-007.1** S5 and S8 written as lossless 8-bit SDR PNGs with their
  primaries kept match their base images decoded as SDR (Display P3) within
  the **8 bit** limit.
- **AC-HDR-007.2** S5 written as an SDR JPEG has no gain map and no `hdrgm`
  XMP (REQ-META-007).

## Open questions

None at the moment.
