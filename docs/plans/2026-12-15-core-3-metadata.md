# Core, part 3: Metadata

> Status: **In progress** (tasks 6 of 6); approved (owner, 2026-12-16)
> Roadmap: [MVP](2026-12-16-mvp-roadmap.md), part C, after [part 2b](2026-12-16-core-2b-gain-maps.md).
> Starts when part 2b is merged (REQ-META-008 needs gain map JPEGs).

**Goal:** Results carry the metadata the output's **metadata** and **DPI**
settings ask for: the three presets, upright orientation everywhere, DPI
read and written in every supported format, no stale thumbnails or
descriptions, and XMP kept in gain map JPEGs. With this, MVP step 2 is done:
exit criteria 2 and 3 can be met from the CLI. **Pull request:** "Results
keep, strip or fix their metadata as the output says"

**Spec:** [REQ-META-001 to 008](../requirements/metadata.md), all of them;
REQ-CLI-005's **Metadata** section. Nothing is deferred.

**Approach:** Start from the spike's `metadata.rs`: metadata changes by
removing single fields from a fresh copy (D-3.2, D-1.6), then choosing
`keep`. The settings `metadata` and `dpi` and their validation exist
already (`src/settings.rs`). Today every result is encoded from the working
image and saved with `keep: icc` (`encode::KEEP`), so no source metadata
reaches it. The new step copies the kept fields from the source image onto
the encoded image before saving (`exif-*`, `xmp-data`, `iptc-data`,
`xres`/`yres`, `orientation` 1), and sets `keep` from the preset and the
format. Where libvips can't do it, the core edits the data itself: the
Photoshop APP13 block (filtered to IPTC-NAA), XMP (a small XMP editor, owner
decision), the EXIF resolution of WebP and AVIF sources (LV-22), and the XMP
segment of a finished gain map JPEG (LV-21).

**Dependency:** `quick-xml` for the XMP editor (the older plan's choice).
The orchestrator adds it at the start; Task 1 confirms that it
round-trips unknown content and reports if it doesn't.

**Start (orchestrator):** `src/metadata/mod.rs` with the module list
(`xmp`, `exif`, `app13`, `dpi`, `jpeg`) and empty modules; `pub mod
metadata` in `src/lib.rs`; `quick-xml` in `Cargo.toml`; an empty
`tests/metadata.rs`.

## Interfaces

Between Tasks 1 and 2 (wave 1) and the tasks that use them:

```rust
// src/metadata/xmp.rs
pub struct Xmp { /* parsed packet */ }
impl Xmp {
    pub fn parse(packet: &[u8]) -> Result<Xmp>;
    /// Removes every property of a schema (by namespace URI).
    pub fn remove_schema(&mut self, namespace: &str);
    /// Removes the properties whose name starts with `prefix` in a schema.
    pub fn remove_properties(&mut self, namespace: &str, prefix: &str);
    /// A simple property's value, if the packet has it.
    pub fn get_property(&self, namespace: &str, name: &str) -> Option<String>;
    pub fn set_property(&mut self, namespace: &str, name: &str, value: &str);
    /// Adds every property of `other` (other's win on a clash).
    pub fn merge(&mut self, other: &Xmp);
    pub fn is_empty(&self) -> bool;
    pub fn serialise(&self) -> Vec<u8>;
}

// src/metadata/exif.rs: a TIFF/EXIF reader, for sources and for tests
pub struct Exif { /* IFD0, EXIF, GPS and IFD1 entries */ }
impl Exif {
    /// From a libvips `exif-data` blob (with or without the `Exif\0\0` header).
    pub fn parse(data: &[u8]) -> Result<Exif>;
    /// DPI from XResolution, YResolution and ResolutionUnit (inch or cm).
    pub fn dpi(&self) -> Option<f64>;
    pub fn orientation(&self) -> Option<u16>;
    pub fn has_gps(&self) -> bool;
    pub fn has_thumbnail(&self) -> bool;
    /// Tag numbers in IFD0 and the EXIF IFD, for the tests' "only these".
    pub fn tags(&self) -> Vec<u16>;
}

// src/metadata/app13.rs
/// The Photoshop APP13 block cut down to its IPTC-NAA resource; `None`
/// when it has none.
pub fn iptc_only(block: &[u8]) -> Option<Vec<u8>>;
/// The IPTC records of a block, as (record, dataset, value), for the tests.
pub fn iptc_records(block: &[u8]) -> Vec<(u8, u8, Vec<u8>)>;
```

## Tasks

### Task 1: The XMP editor

- **Covers:** no criterion directly; the editing that AC-META-003.2,
  005.2, 007.4 and 008.x need. Checked by unit tests on the samples' XMP
  packets (S5, S7, S8, S10 and S3, read with `jpegload` or the loader)
- **Files:** owns `src/metadata/xmp.rs`
- **Depends on:** none
- **Tests:** written first by this task, in the module
- **Model:** sonnet
- **Done when:** the unit tests pass: each operation of **Interfaces**,
  attributes and elements both (`rdf:Description` properties can be
  either), and a packet with nothing removed serialises to the same
  properties and values as the source (unknown content round-trips)

### Task 2: EXIF and APP13 readers

- **Covers:** no criterion directly; the reading that REQ-META-002, 006
  and 007 need. Checked by unit tests on S6, S10 and S8's EXIF and S6's
  APP13
- **Files:** owns `src/metadata/exif.rs`, `src/metadata/app13.rs`
- **Depends on:** none
- **Tests:** written first by this task, in the modules
- **Model:** sonnet
- **Done when:** the unit tests pass: S6 reads 240 DPI, S10 rotated
  orientation 6 and GPS, S10 a thumbnail; S6's APP13 filtered has no
  resolution (1005) or thumbnail (1033, 1036) resource; both endiannesses

### Task 3: The presets and stale metadata

- **Covers:** AC-META-001.1, 001.2, 002.1, 002.2, 003.1, 003.2, 004.1,
  004.3, 004.4, 007.1 to 007.4
- **Files:** owns `src/metadata/mod.rs`, `src/encode.rs`, `src/process.rs`,
  `tests/metadata.rs`
- **Depends on:** Tasks 1, 2
- **Tests:** written first by this task
- **Model:** sonnet
- **Done when:** the tests pass in every format and with every preset

`metadata::for_result(source, output, resolved, size)` decides the fields
and `keep`; the result is applied to the encoded image before `save`. GPS:
the `exif-ifd3-*` fields and `exif:GPS…` in XMP. Thumbnails:
`jpeg-thumbnail-data` and the APP13 filter. `ColorSpace` from the result's
primaries. Fixtures (S6 with IPTC, S10 with GPS in its XMP) are made by the
tests with libvips fields (exiftool isn't on the runners).

### Task 4: Orientation and DPI

- **Covers:** AC-META-002.3, 004.2, 005.1 to 005.3, 006.1 to 006.5
- **Files:** owns `src/metadata/mod.rs`, `src/metadata/dpi.rs`,
  `src/source.rs`, `src/encode.rs`, `src/process.rs`, `tests/metadata.rs`
- **Depends on:** Task 3
- **Tests:** written first by this task; 005.3 and 006.5 may be already
  green (part 1)
- **Model:** sonnet
- **Done when:** the tests pass in every format and with every preset

Source DPI: `pHYs` (metre unit), JPEG EXIF or JFIF, and the core's EXIF
reader for WebP and AVIF (LV-22). **Remove all** keeps an EXIF with the
resolution only. PNG without a DPI gets 72. `tiff:Orientation` in kept XMP
set to 1; no AVIF `irot` (the check's `tags.rs` reads it); JPEG XL
codestream orientation 1.

### Task 5: XMP in gain map JPEGs

- **Covers:** AC-META-008.1 to 008.4
- **Files:** owns `src/metadata/jpeg.rs`, `src/metadata/mod.rs`,
  `src/process.rs`, `src/source.rs`, `tests/metadata.rs`
- **Depends on:** Task 4
- **Tests:** written first by this task
- **Model:** sonnet
- **Done when:** the tests pass on Windows (libultrahdr 2.0.2) and on
  Fedora (1.4.0)

The source's XMP read with `jpegload` for gain map JPEG sources (LV-9),
for every result. After `uhdrsave`, the kept XMP is merged with any `hdrgm`
XMP already in the file and written as one APP1 XMP segment, replacing
the ones there: libultrahdr 1.4.0 keeps an attached XMP, 2.0.2 doesn't
(LV-21), and AC-META-008.1 wants one packet. A packet over the 64 KB
segment limit: stop and bring it to the owner. _(The older plan's "drop
what doesn't fit" isn't in the spec.)_

### Task 6: The check's Metadata section

- **Covers:** REQ-CLI-005's **Metadata** rows (S6 with IPTC, S8, S10
  rotated, S7; each preset in each format; DPI empty and 300), checked
  automatically
- **Files:** owns `src/check/`, `tests/cli.rs`
- **Depends on:** Task 5
- **Tests:** written first by this task
- **Model:** sonnet
- **Done when:** `check` passes with every section of the test profile

## Waves

| Wave | Tasks | Notes |
| --- | --- | --- |
| 1 | 1, 2 | parallel: no shared files |
| 2 | 3 | |
| 3 | 4 | |
| 4 | 5 | |
| 5 | 6 | |

## Checked another way

- AC-META-008.4 on both runners: the focused tests on Fedora (WSL), as
  well as CI.
- The owner's browser check of the whole `check` page (MVP exit criteria 2
  and 3 from the CLI); the Metadata section itself has nothing to look at.
- The owner's spot check with exiftool of a few results (optional).

## Wrap-up

Full checks on Windows and Fedora; `check` on the whole test profile on
both; MVP status for area 4 and step 2 marked done; the report.

## Notes

- Rewritten from the 2026-12-15 plan in the current format (owner's
  request, 2026-12-16), with the same scope. Changes: the XMP editor and
  the EXIF and APP13 readers come first (wave 1), so the tasks don't edit
  the same XMP and GPS code; inserting XMP into gain map JPEGs moved from
  the readers to Task 5; the check's rows are a task of their own. The
  file keeps its name so that the links to it stay. _(My calls.)_
- Wave 1 ran in two worktrees; Task 2's was made from `master`, Task 1's
  fast-forwarded itself to the branch. The orchestrator brought back only
  the task's own files.
- Interfaces: `Xmp::get_property` added (the tests and Tasks 3 to 5 read
  properties); `Exif::value` added for `ColorSpace` and the pixel
  dimensions (AC-META-007.2, 007.3). _(My calls.)_
- Task 1: `quick-xml` round-trips unknown content (S3, S5, S7, S8, S10 and
  a handwritten packet with both property forms, `rdf:Seq` and a
  `parseType="Resource"` struct). `serialise` drops the source's padding,
  comments and unused `xmlns:` declarations. Adobe's HDR schema is
  `http://ns.adobe.com/hdr-metadata/1.0/` (prefix `hdr_metadata`, in S3).
  No sample has `exif:GPS…` or `tiff:Orientation` in its XMP; the tests add
  them. S10's XMP is only `xmpNote:HasExtendedXMP`, so cleaned it is empty;
  S10 rotated's (rewritten by exiftool) also has `GCamera:shot_log_data`,
  which a cleaned packet keeps.
- Task 2: S6's `iptc-data` starts with `Photoshop 3.0\0` and holds
  resources 1005 and 1036, no IPTC-NAA; S10 has an EXIF thumbnail (IFD1);
  every sample's EXIF is little-endian.
- Task 3: libvips re-reads the `exif-ifdN-*` fields when `exif-data` is
  set and writes back only the tags that still have a field, so the core
  sets the source's blob (with IFD0's link to IFD1 cut) and then removes
  `exif-ifd1-*`, `jpeg-thumbnail-data` and, for Keep all but GPS,
  `exif-ifd3-*`. libvips updates `PixelXDimension` and `PixelYDimension`
  itself. An unreadable source XMP packet is dropped with a warning rather
  than failing the result. _(My call.)_
- Task 3 also sets EXIF `Orientation` 1 where a result has EXIF (part of
  REQ-META-005, Task 4's): without it the `check` test's S10 rotated
  results came back sideways. Two of its tests changed after red, on a
  wrong premise about the samples (S10 and S10 rotated have different
  XMP), not to fit the code.
- Test times after Task 3 (Windows, dev profile): `metadata` 9 s; the
  `check` test 160 s (136 s before); whole workspace 217 s.
- Task 4 found two limits of libvips' EXIF writer; the owner decided both
  (2026-12-16) and REQ-META-004, 006, AC-META-004.2 and 006.3 changed:
  whenever libvips writes EXIF it adds `YCbCrPositioning`, `ExifVersion`,
  `ComponentsConfiguration`, `FlashpixVersion`, `ColorSpace` and the pixel
  dimensions, which **Remove all** now allows; and it always writes the
  EXIF resolution, so a result without a DPI that keeps the source's EXIF
  (S3) says 72 DPI, like a PNG. Three tests changed after red for it.
- Task 4: libvips can't tell a PNG's `pHYs` unit (a PNG without `pHYs`
  loads as 72 DPI too), so the core reads the chunk itself; JFIF density is
  read from APP0 (libvips' `jpegsave` writes no JFIF). Setting `exif-data`
  overwrites `xres`, so the DPI is set last. A non-PNG result with a DPI
  and no source EXIF (a PNG source with `pHYs`) gets a fresh EXIF for it.
  AC-META-005.1 runs at full size (each format's pixels compared once, the
  other presets checked identical); 005.1, 005.3 and 006.5 were already
  green, and the first two fail without `autorot`.
- Test times after Task 4: `metadata` 26 s; the `check` test 160 s; whole
  workspace 238 s.
- Task 5: `uhdrsave` (libultrahdr 2.0.2) writes no XMP at all; the gain
  map's parameters are only in the gain map image's ISO 21496-1 APP2. The
  pinned Linux libvips is built with 2.0.2 too (1.4.0 is only Fedora's
  system package), so the plan's "Fedora (1.4.0)" was wrong. Owner
  decision (2026-12-17): the core writes no `hdrgm` XMP; a gain map JPEG's
  XMP is the kept XMP alone, none with Remove all (REQ-META-008, AC-META-008.1
  and 008.3 changed before red). The core inserts it as one APP1 in the
  base image after APP0 and EXIF, before MPF, replacing any there. A packet
  over 65504 bytes is an `Error::NotSupported` for now; no sample comes
  close. _(My call, until the owner decides.)_
- Task 5: AC-META-008.2 first passed by accident (the HDR rendition left
  `xmp-data` on libvips' cached image of S5); a case that writes an SDR
  result first from a fresh copy of S5 failed first and now passes. The
  orchestrator replaced two raw NUL bytes in `jpeg.rs`'s source with `\0`.
  `ac_fmt_008_6` (timing) failed once under the full suite again and passed
  on its own.
- Task 5 on Fedora 45 (WSL, pinned libvips): the `metadata` unit tests (44)
  and `tests/metadata.rs` (30, 26 s) pass (AC-META-008.4).
- Task 6, the Metadata rows _(my calls)_: S6 with IPTC, S8, S10 rotated and
  S7, each with every preset in every format and DPI empty, and every
  format at DPI 300 with the default preset (80 rows), all with a long edge
  of 1000 to keep the check's time. The check makes S6 with IPTC in
  `<out>/sources/`. A Metadata row runs the usual evaluation plus
  `check::metadata::check`, which reads the result back and checks it
  against REQ-META's table on its own; `index.html` shows its report line
  without pictures. The check has 275 results, all passing (release, 136 s).
- `inspect` printed libvips' resolution as the DPI (25 for S3, 72 for a PNG
  without `pHYs`); it now prints the core's reading of the source's DPI, or
  "none" (orchestrator, REQ-CLI-004, REQ-META-006).
- Wrap-up (2026-12-17): fmt, Clippy and `cargo test --workspace` pass on
  Windows (221 s, the check test 154 s) and Fedora 45 in WSL (203 s, the
  check test 132 s); the release `check` writes 275 results, none failing,
  on Windows (138 s) and Fedora (122 s). The owner's browser check of the
  whole page passed (2026-12-17; MVP exit criteria 2 and 3 from the CLI).
- XMP over 64 KB (owner decision, 2026-12-17, after the wrap-up): a JPEG or
  gain map JPEG result whose kept XMP doesn't fit one segment gets none,
  with a warning, instead of failing (REQ-META-008, new AC-META-008.5; the
  orchestrator wrote the test, which failed first on the gain map JPEG,
  and the fix). libvips' `jpegsave` already skips such a packet silently,
  so plain JPEGs had no XMP before too; now the core decides it and warns.
  PNG keeps the whole packet.
- Code review of the branch (2026-12-17), fixed by the orchestrator, tests
  first: `exif:GPS…` nested in structs (IPTC Extension locations) survived
  Keep all but GPS (new AC-META-003.3); a gain map JPEG's MPF data kept the
  base image's old size after the XMP was inserted (584 bytes off on S7;
  new AC-META-008.6; segments after MPF are now never touched); a source
  with a gain map from a loader other than `uhdrload` lost its XMP; an EXIF
  resolution of 0 gave 0 DPI; a broken GPS, EXIF or thumbnail IFD lost
  IFD0's resolution; the check expected XMP in JPEGs whose XMP was too big.
  Owner decision: XMP drops the source's size and resolution properties
  (REQ-META-007, new AC-META-007.5). The review's claim that JPEG results
  state a JFIF density was wrong (no result has APP0; LV-22).
- The implementer rule now forbids wait loops and anything left running
  (`.claude/agents/implementer.md`): Task 6's implementer left a `pgrep`
  wait loop that never ended.
- After the review fixes: all tests pass on Windows and Fedora (run at the
  same time, so slower: 348 s and 340 s; `ac_fmt_008_6` failed once on
  Windows under that load and passed alone); the release `check` writes 275
  results, none failing, on both.
