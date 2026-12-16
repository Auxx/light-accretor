# Core, part 3: Metadata

> Steps use checkbox (`- [ ]`) syntax for tracking. MVP step 2, last of
> three pull requests ([formats, sizing and the CLI](2026-12-15-core-1-formats-sizing-cli.md),
> [HDR](2026-12-16-core-2a-hdr-results-tone-mapping.md) (now parts 2a and [2b](2026-12-16-core-2b-gain-maps.md)), this one). Starts when part 2b is merged,
> since REQ-META-008 needs gain map JPEGs.

**Goal:** Results carry the metadata of [REQ-META](../requirements/metadata.md):
the three presets, upright orientation everywhere, DPI read and written in
every format, no stale thumbnails or descriptions, and XMP kept in gain map
JPEGs. With this pull request, MVP step 2 is done: exit criteria 2 and 3
can be met from the CLI.

**Approach:** Start from the spike's `metadata.rs`: metadata is changed by
removing single fields on a fresh copy (D-3.2, D-1.6) and choosing `keep`.
Where libvips can't do it, the core edits the bytes itself: the Photoshop
APP13 block, XMP (owner decision: a small XMP editor), EXIF resolution of
WebP and AVIF sources, and XMP inserted into finished gain map JPEGs.

**Tech stack:** as part 1, plus an XML crate for XMP (`quick-xml`, to be
confirmed while building: small, no unsafe surprises, round-trips unknown
content).

## Layout

| Path | What |
| --- | --- |
| `src/metadata/mod.rs` | The presets and `keep` (REQ-META-001 to 004), orientation (REQ-META-005) |
| `src/metadata/dpi.rs` | Reading the source's DPI (pHYs, EXIF, JFIF) and writing it (REQ-META-006) |
| `src/metadata/exif.rs` | A minimal EXIF (TIFF) reader for the resolution of WebP, AVIF and JPEG XL sources, and for the tests |
| `src/metadata/app13.rs` | Filtering the Photoshop block down to IPTC-NAA |
| `src/metadata/xmp.rs` | The XMP editor: remove properties by schema or name, set `tiff:Orientation`, merge two packets |
| `src/metadata/jpeg.rs` | Reading XMP from a JPEG (LV-9) and inserting an XMP APP1 segment into a finished JPEG (LV-21) |
| `tests/metadata.rs` | AC-META-001.x to 008.x |

## Tasks

### Task 1: Presets (REQ-META-001 to 004)

- [ ] The metadata setting, its default (Keep all but GPS) and `keep` per
  preset and format; IPTC in JPEG only.
- [ ] GPS IFD removal; EXIF cut down to the resolution for Remove all.
- [ ] The APP13 filter.
- [ ] Tests: AC-META-001.x to 004.x. Test fixtures with IPTC and with GPS
  in XMP are made by the tests (exiftool isn't on the runners: the core's
  own writers or libvips fields make them).

### Task 2: Orientation and DPI (REQ-META-005, 006)

- [ ] `tiff:Orientation` in XMP; no `irot` in AVIF; orientation 1 in every
  format.
- [ ] Source DPI from pHYs, EXIF (with the core's reader where libvips
  ignores it, LV-22) and JFIF; the DPI setting; 72 DPI for PNG results
  without one.
- [ ] Tests: AC-META-005.x, 006.x.

### Task 3: Stale metadata and the XMP editor (REQ-META-003, 007)

- [ ] The XMP editor: parse, remove `exif:GPS…`, the `hdrgm`,
  `GContainer` and `hdr` schemas and `xmpNote:HasExtendedXMP`, set
  `tiff:Orientation`, serialise; unknown content round-trips unchanged.
- [ ] EXIF thumbnails dropped; `ColorSpace` from the result's primaries;
  pixel dimensions checked.
- [ ] Tests: AC-META-003.2, AC-META-007.x, and unit tests of the editor on
  the samples' XMP packets.

### Task 4: XMP in gain map JPEGs (REQ-META-008)

- [ ] Read the source's XMP with `jpegload` for gain map JPEG sources.
- [ ] After `uhdrsave`, merge the kept XMP with libultrahdr's `hdrgm` XMP
  (if it wrote one) and insert one APP1 XMP segment into the file; handle
  packets over the 64 KB segment limit by dropping what doesn't fit, with
  a warning. _(To confirm while building.)_
- [ ] Tests: AC-META-008.x on both runners.

### Task 5: Wrap-up

- [ ] The metadata rows of `check`'s test profile.
- [ ] `cargo fmt`, Clippy, tests on Windows and Fedora.
- [ ] Run `check` on the whole test profile on both platforms; the owner's
  browser check of the whole page (MVP exit criteria 2 and 3 from the CLI).
- [ ] MVP implementation status: area 4, and step 2 marked done.
- [ ] Pull request: "Results keep, strip or fix their metadata as the
  output says".
