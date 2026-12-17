# Metadata

> Status: **Approved** (owner, 2026-12-15)

This file covers which metadata a result carries: the **metadata** setting
and its three presets, orientation, **DPI**, embedded thumbnails and other
stale metadata, and XMP in gain map JPEGs. It is MVP area 4,
[Metadata](../product/mvp.md#4-metadata-req-meta). A result's colour metadata
(ICC profile, CICP) is not part of this setting: [REQ-FMT-005](formats.md)
sets it for every result, whatever the setting says.

It cites D-3 in the [architecture decisions](../architecture/decisions.md)
and the LV issues in [libvips-issues.md](../prototype/libvips-issues.md).
Checks read the files back with the core's own readers and libvips; the
owner's manual checks use exiftool. Points marked _(My call.)_ come from the
MVP with that mark or were decided while writing this file.

## How the core controls metadata

The core changes metadata by removing single fields from a fresh copy of the
image before saving (D-3.2, D-1.6): libvips rebuilds EXIF from the
`exif-ifdN-*` fields, so removing `exif-ifd3-*` strips GPS while the rest of
EXIF stays. libvips' `keep` then picks the kinds of metadata the saver
writes. Where a kind needs changing inside (XMP), the core edits it itself
with a small XMP editor of its own (REQ-META-007; owner decision,
2026-12-15).

## REQ-META-001: Metadata setting

**Metadata** is an output setting with three presets (owner decision, MVP
area 4):

| Kind | **Keep all** | **Keep all but GPS** | **Remove all** |
| --- | --- | --- | --- |
| EXIF | kept, without its thumbnail | kept, without GPS and its thumbnail | only the resolution, when the result has a DPI and isn't a PNG (REQ-META-006), with orientation 1 and the technical tags libvips adds (REQ-META-004) |
| XMP | kept, cleaned (REQ-META-007) | kept, cleaned, without GPS | none (REQ-META-008) |
| IPTC | kept in JPEG results; other formats can't hold it (D-3.2) | the same | none |
| Colour metadata (ICC profile, CICP) | the result's own (REQ-FMT-005), never the source's | the same | the same |
| DPI | as REQ-META-006 | the same | the same |
| Anything else: PNG text chunks, Photoshop resources other than IPTC, JPEG comments | not kept | not kept | not kept |

The default is **Keep all but GPS**, so that photos published on the web
don't give away where they were taken unless the user asks. (Owner
decision, 2026-12-15.) Other choices per kind or per tag are deferred (MVP, out of
scope). PNG text chunks aren't kept because libvips doesn't write them back
(Task 8). _(My call: not worth a workaround.)_

**Acceptance criteria**

- **AC-META-001.1** An output with no metadata setting behaves as **Keep all
  but GPS**: S10 written as a JPEG has EXIF without GPS.
- **AC-META-001.2** For every preset and every format, S10 rotated, S6 with
  IPTC added by the test, and S7 give results whose metadata kinds are the
  ones in the table (checked per kind: EXIF, GPS, XMP, IPTC, ICC, PNG text).

## REQ-META-002: Keep all

With **Keep all**, a result keeps the source's EXIF, XMP and IPTC, as far as
its format can hold them: IPTC only in JPEG (D-3.2). A JPEG result's
Photoshop APP13 block keeps only its IPTC-NAA resource; every other
Photoshop resource, such as a stale resolution that contradicts the result's
DPI or a Photoshop thumbnail, is dropped (D-3.2, LV-22). _(My call: filter
the block rather than drop it, so that IPTC survives.)_

**Acceptance criteria**

- **AC-META-002.1** S10 rotated written with **Keep all** in every format
  keeps its EXIF, including the 10 GPS tags, its camera make and model and
  its capture date, and its XMP.
- **AC-META-002.2** S6 with IPTC keywords and a by-line added by the test,
  written as a JPEG with **Keep all**, has the same IPTC keywords and
  by-line, and its APP13 block has no Photoshop resolution or thumbnail
  resource. Written as PNG, AVIF, JPEG XL and WebP, it has no IPTC.
- **AC-META-002.3** S6 written as a JPEG with **Keep all** and DPI 300 reads
  back as 300 DPI with every reader the test uses (libvips, the core's own
  EXIF reader); no 240 DPI is left anywhere in the file.

## REQ-META-003: Keep all but GPS

**Keep all but GPS** is **Keep all** without location: the core removes the
GPS IFD (`exif-ifd3-*`, D-3.2) and, in XMP, every GPS property of the EXIF
schema (`exif:GPS…`), wherever it is: also inside structures such as the
IPTC Extension's `Iptc4xmpExt:LocationShown` and `LocationCreated`. (Owner
decision, 2026-12-15, for XMP; 2026-12-17, for nested properties.)

**Acceptance criteria**

- **AC-META-003.1** S8 and S10 written with **Keep all but GPS** in every
  format have no GPS tag (none of `exif-ifd3-*` on reloading, and no GPS IFD
  in the file), and keep their camera make, model and capture date.
- **AC-META-003.2** A copy of S10 whose XMP the test gives `exif:GPSLatitude`
  and `exif:GPSLongitude` written with **Keep all but GPS** has XMP without
  any `exif:GPS…` property, and with its other properties.
- **AC-META-003.3** A copy of S10 whose XMP the test gives an
  `Iptc4xmpExt:LocationShown` location with `exif:GPSLatitude`,
  `exif:GPSLongitude` and `Iptc4xmpExt:City` written with **Keep all but
  GPS** has the location's city and no `exif:GPS…` property at any depth.

## REQ-META-004: Remove all

**Remove all** removes all metadata except what the result needs: its colour
metadata (REQ-FMT-005), its DPI (REQ-META-006) and, in a gain map JPEG, the
gain map's own metadata (ISO 21496-1, written by libultrahdr; REQ-META-008).
For DPI in formats other than PNG,
EXIF is cut down to the resolution alone (D-3.2, LV-22); libvips adds the
orientation, which is 1 (REQ-META-005), and the tags its EXIF writer
always adds, which describe the image's encoding and carry nothing
personal: `YCbCrPositioning`, `ExifVersion`, `ComponentsConfiguration`,
`FlashpixVersion`, `ColorSpace` (REQ-META-007), `PixelXDimension` and
`PixelYDimension`. (Owner decision, 2026-12-16: allowed rather than removed
from the finished file.)

**Acceptance criteria**

- **AC-META-004.1** S10 rotated written with **Remove all** in every format
  has no GPS, no XMP, no IPTC, and no camera make, model or capture date.
- **AC-META-004.2** S6 (240 DPI) written with **Remove all** as JPEG, AVIF,
  JPEG XL and WebP has EXIF with only `XResolution`, `YResolution`,
  `ResolutionUnit`, `Orientation` 1 and the technical tags listed above,
  and reads back as 240 DPI; written as
  PNG it has no EXIF and a `pHYs` chunk for 240 DPI.
- **AC-META-004.3** S14 (no DPI, no metadata) written with **Remove all** as
  JPEG, AVIF, JPEG XL and WebP has no EXIF at all.
- **AC-META-004.4** Every **Remove all** result still has the colour
  metadata of REQ-FMT-005: S11 written as a JPEG has the core's Display P3
  profile.

## REQ-META-005: Orientation

The core applies a source's EXIF orientation when it loads it (`autorot`),
before any fit, and writes every result upright with orientation 1
(D-3.1): JPEG XL ignores EXIF orientation (LV-14), and every other format
comes out sideways once EXIF is dropped. If kept XMP has a `tiff:Orientation`
property, it is set to 1 too (owner decision, 2026-12-15). An AVIF
result has no rotation (`irot`) box.

**Acceptance criteria**

- **AC-META-005.1** S10 rotated (orientation 6) written in every format with
  every preset loads in libvips as 4080×3072 (landscape), with orientation 1
  or none, and its pixels match S10 turned 90° clockwise within the
  **Lossy** limit (or **Exact** for lossless results).
- **AC-META-005.2** Those results have EXIF orientation 1 wherever they have
  EXIF, a JPEG XL codestream orientation of 1, and no AVIF `irot` box.
- **AC-META-005.3** A fit applies to the upright size: S10 rotated with a box
  of 1000×1000 is 1000×753 (REQ-SIZE-002).

## REQ-META-006: DPI

**DPI** is an output setting: a whole number from 1 to 9999, or empty, which
means "keep the source's" (MVP area 4). DPI is print resolution in the
result's metadata; it never changes the pixels (glossary). _(My call for
the range.)_

**The source's DPI** is read from a PNG's `pHYs` chunk (when its unit is the
metre), a JPEG's EXIF resolution or JFIF density (when it has a unit), and
the EXIF resolution of WebP, AVIF and JPEG XL files, which the core reads
itself where libvips doesn't (LV-22). A source with none of these has no
DPI.

**Writing it:** a PNG result gets a `pHYs` chunk (in pixels per metre,
rounded); the other formats get the EXIF resolution in inches, even with
**Remove all** (D-3.2, LV-22). A result with no DPI (the setting is empty
and the source has none) has no EXIF resolution when it has no EXIF; a PNG
result gets 72 DPI, because libvips always writes `pHYs` and would otherwise
write its default of 25.4 DPI. _(My call.)_ A result that keeps the source's
EXIF gets 72 DPI too, because libvips always writes the EXIF resolution.
(Owner decision, 2026-12-16.)

**Acceptance criteria**

- **AC-META-006.1** S6 (240 DPI) with the DPI setting empty gives results
  with 240 DPI in every format and with every preset.
- **AC-META-006.2** S6 with DPI 300 gives results with 300 DPI in every
  format and with every preset (PNG within 0.1 DPI of 300, from 11811 pixels
  per metre), and the same pixels as with DPI 72.
- **AC-META-006.3** S14 and S3 (no DPI) with the setting empty give a PNG
  with 72 DPI; their JPEG, AVIF, JPEG XL and WebP results have no EXIF
  resolution when they have no EXIF (S14 with every preset, S3 with
  **Remove all**) and 72 DPI when they keep S3's EXIF.
- **AC-META-006.4** A WebP and an AVIF written by the core at 300 DPI, read
  back as sources, have 300 DPI (the core reads the EXIF resolution that
  libvips' loaders ignore).
- **AC-META-006.5** DPI 0 and DPI 10000 are each an error that names the
  setting and its range.

## REQ-META-007: Thumbnails and stale metadata

A result never carries metadata that describes the source rather than the
result (_my calls_, except where noted):

- **Embedded thumbnails** are always dropped: the EXIF thumbnail
  (`jpeg-thumbnail-data`, IFD1; MVP area 4) and the Photoshop thumbnail
  (REQ-META-002).
- **EXIF sizes and colour space:** `PixelXDimension` and `PixelYDimension`
  are the result's size (libvips updates them), and `ColorSpace` is 1 (sRGB)
  for a result with sRGB primaries and 65535 (uncalibrated) for any other.
- **XMP** (owner decision, 2026-12-15, to edit it): the core removes the source's gain map
  description (the `hdrgm` and Google `GContainer` schemas), Adobe's HDR
  description (the `hdr` schema), and `xmpNote:HasExtendedXMP`, since
  libvips doesn't copy extended XMP, and the source's size and resolution
  (`tiff:ImageWidth`, `tiff:ImageLength`, `tiff:XResolution`,
  `tiff:YResolution`, `tiff:ResolutionUnit`, `exif:PixelXDimension`,
  `exif:PixelYDimension`), which EXIF states for the result (owner
  decision, 2026-12-17); it sets `tiff:Orientation` to 1
  (REQ-META-005) and removes GPS for **Keep all but GPS** (REQ-META-003).
  A gain map JPEG result's gain map is described by its ISO 21496-1
  metadata, not by XMP (REQ-META-008).

**Acceptance criteria**

- **AC-META-007.1** No result of any sample, with any preset, has an EXIF
  thumbnail (IFD1) or a Photoshop thumbnail.
- **AC-META-007.2** S10 written with a box of 1000×1000 and **Keep all** has
  EXIF `PixelXDimension` 1000 and `PixelYDimension` 753.
- **AC-META-007.3** S10 written with its primaries kept has EXIF
  `ColorSpace` 1; written with Display P3 primaries, 65535.
- **AC-META-007.4** S8 written as a PNG and an AVIF with **Keep all** has XMP
  without `hdrgm` or `GContainer` properties; S3 written as an SDR JPEG with
  **Keep all** has XMP without `hdr` properties; S10 written with **Keep
  all** has XMP without `xmpNote:HasExtendedXMP`.
- **AC-META-007.5** A copy of S10 whose XMP the test gives the size and
  resolution properties listed above written with **Keep all** in every
  format has XMP without any of them, and with its other properties.

## REQ-META-008: XMP in gain map JPEGs

A gain map JPEG result keeps its XMP (D-3.3). libvips loses it twice:
`uhdrload` doesn't read it (LV-9), and `uhdrsave` with libultrahdr 2.0.2
doesn't write it (LV-21). So the core reads a source's XMP itself (with
`jpegload` or its own parser) when the source is a gain map JPEG, applies
the preset and the cleaning of REQ-META-007, and inserts the result into
the finished file as one XMP segment in the base image, replacing any XMP
segment there. libultrahdr 2.0.2 writes no XMP of its own: the gain map is
described only by its ISO 21496-1 metadata, so the result's XMP is the kept
XMP alone, and with **Remove all** a gain map JPEG has no XMP. (Owner
decision, 2026-12-17: the core writes no `hdrgm` XMP.) A JPEG segment
holds at most 65504 bytes of XMP; a JPEG or gain map JPEG result whose kept
XMP is larger gets no XMP, and the core logs a warning with its size,
rather than failing the result or cutting the packet. Other formats keep
it whole. (Owner decision, 2026-12-17; Extended XMP is not written.)
`uhdrsave` is always
called with `keep` including `Gainmap`, since it fails otherwise (LV-21).

**Acceptance criteria**

- **AC-META-008.1** S5 written as a gain map JPEG with **Keep all** has one
  XMP packet with S5's `xmpMM:DocumentID` and without `hdrgm` properties,
  and it loads with its gain map.
- **AC-META-008.2** S5 converted to an AVIF with **Keep all** has S5's
  `xmpMM:DocumentID` in its XMP (read with `jpegload` from the source, not
  lost by `uhdrload`).
- **AC-META-008.3** S7 (XMP with `xmp:CreatorTool` HDRFrame) written as a gain
  map JPEG with **Keep all** has XMP with `xmp:CreatorTool`; with **Remove
  all**, it has no XMP. Both load with their gain maps.
- **AC-META-008.4** The XMP of AC-META-008.1 survives on both runners: it is
  written by the core, not by libultrahdr, whose behaviour differs between
  versions (LV-21).
- **AC-META-008.5** A source whose cleaned XMP is over 64 KB, written with
  **Keep all**, gives a JPEG and a gain map JPEG without XMP but with their
  other metadata, and a PNG with the whole packet.
- **AC-META-008.6** The MPF data of a gain map JPEG result whose XMP the
  core inserted or removed (S5 and S7 with **Keep all** and **Remove all**)
  gives the base image's real size and the gain map's real offset.

## Open questions

None at the moment.
