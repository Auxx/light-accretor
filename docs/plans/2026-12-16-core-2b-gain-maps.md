# Core, part 2b: Gain Map JPEGs

> Status: **Approved** (owner, 2026-12-16)
> Roadmap: [MVP](2026-12-16-mvp-roadmap.md), part C, after [part 2a](2026-12-16-core-2a-hdr-results-tone-mapping.md),
> before [part 3](2026-12-15-core-3-metadata.md). Starts when part 2a is
> merged.

**Goal:** The core makes gain map JPEGs from HDR sources, and converts gain
map JPEG sources to PQ, HLG, SDR and gain map JPEG results, resized with
their gain maps. **Pull request:** "Gain map JPEGs are made from HDR images
and convert to every other result"

**Spec:** [REQ-HDR-004 to 007](../requirements/hdr.md), AC-HDR-001.1's
JPEG case, [REQ-SIZE-006](../requirements/sizing.md). XMP in gain map JPEGs
(REQ-META-008) is part 3.

**Approach:** Start from the spike: `gainmap.rs` (`Meta`, `apply_gain`,
`weight`, `own_gainmap`) and `gmres.rs`/`perf.rs` (the full-resolution gain
map in one multithreaded pass over an `f32`/`u8` buffer). The base image
uses part 2a's knee curve. `UHDR2scRGB` is used only by the tests, as the
reference for the core's own gain map application (D-2.7).

**Start (orchestrator):** empty `gainmap` and `make_gainmap` modules in
`src/hdr/mod.rs`; empty `gain_map_sources` and `making_gain_maps` modules in
`tests/hdr/main.rs`.

## Interfaces

Between Task 1 (tests) and Task 3 (code):

```rust
// src/hdr/gainmap.rs
/// A gain map's metadata (ISO 21496-1), per channel where it has three.
pub struct GainMapMeta {
    pub min_content_boost: [f64; 3],
    pub max_content_boost: [f64; 3],
    pub gamma: [f64; 3],
    pub offset_sdr: [f64; 3],
    pub offset_hdr: [f64; 3],
    pub hdr_capacity_min: f64,
    pub hdr_capacity_max: f64,
    pub use_base_colour_space: bool,
}
impl GainMapMeta {
    /// Reads the `gainmap-*` fields of a `uhdrload`ed image.
    pub fn read(image: &VipsImage) -> Result<GainMapMeta>;
}
/// The ISO 21496-1 weight for a display headroom (× SDR white).
pub fn weight(meta: &GainMapMeta, headroom: f64) -> f64;
/// Applies a gain map (1 or 3 bands, any size, upsampled bilinearly) to
/// the base image's linear RGB pixels, at a weight.
pub fn apply(base: &[f32], width: usize, height: usize,
             map: &[u8], map_width: usize, map_height: usize, bands: usize,
             meta: &GainMapMeta, weight: f64) -> Vec<f32>;
```

## Tasks

### Task 1: Tests for gain map application

- **Covers:** AC-HDR-005.1; `weight` at headrooms 1, the full boost and
  halfway
- **Files:** owns `tests/hdr/gain_map_sources.rs`; stubs in
  `src/hdr/gainmap.rs`
- **Depends on:** none
- **Tests:** this task is the tests
- **Model:** sonnet
- **Done when:** the tests compile against the stubs of **Interfaces** and
  fail on `todo!()`

The expected weights come from the ISO 21496-1 formula, worked out in the
test; 005.1 compares with `UHDR2scRGB` at the **Gain map applied** limit.

### Task 2: Making gain map JPEGs

- **Covers:** AC-HDR-004.1 to 004.5, AC-HDR-001.1 (JPEG)
- **Files:** owns `src/hdr/make_gainmap.rs`, `src/encode.rs`,
  `tests/hdr/making_gain_maps.rs`
- **Depends on:** none
- **Tests:** written first by this task
- **Model:** sonnet
- **Done when:** the tests pass; S13's time and peak memory are in the
  notes, against the spike's half-resolution 0.7 s and 1.2 GB

The base image (knee → Display P3, 8 bit, the core's P3 profile) and the
3-band full-resolution gain map in one pass, as in `gmres.rs`; the
metadata of REQ-HDR-004; `uhdrsave` with `keep` including `Gainmap`;
transparency flattened onto the background.

### Task 3: Gain map JPEG sources to PQ, HLG and SDR

- **Covers:** AC-HDR-005.1 to 005.4, 007.1, 007.2; AC-SIZE-006.4
- **Files:** owns `src/hdr/gainmap.rs`, `src/source.rs`,
  `tests/hdr/gain_map_sources.rs`, `tests/sizing.rs`
- **Depends on:** Tasks 1, 2
- **Tests:** 005.1 by Task 1; the rest written first by this task
- **Model:** sonnet
- **Done when:** the tests pass, and the `NotImplemented` error for gain
  map JPEG sources is gone for these results

PQ and HLG results come from the core's own application at weight 1 (full
boost); SDR results from the base image, without the gain map fields
(LV-20).

### Task 4: Gain map JPEG to gain map JPEG

- **Covers:** AC-HDR-006.1, 006.2, AC-SIZE-006.1 to 006.3
- **Files:** owns `src/sizing.rs`, `src/process.rs`, `src/encode.rs`,
  `tests/hdr/gain_map_sources.rs`, `tests/sizing.rs`
- **Depends on:** Task 3
- **Tests:** written first by this task
- **Model:** sonnet
- **Done when:** the tests pass. Confirm the mean 6.5 limit of AC-SIZE-006.2
  and 006.3 with the first measurement; if it disagrees, stop and bring it
  to the owner

`thumbnail_image` with `linear` on, the fill's anchor mapped to `low`,
`centre` or `high`; bands, scale factor and metadata kept.

### Task 5: The CLI's gain map sections

- **Covers:** REQ-CLI-005's sections **Making gain map JPEGs**, **Gain map
  JPEG sources**, **Gain map resizing**, and the JPEG rows of **SDR
  sources, HDR outputs**; REQ-CLI-004's gain map size, bands and headroom
  in `inspect`
- **Files:** owns `src/check/`, `src/bin/light-accretor-cli.rs`,
  `tests/cli.rs`
- **Depends on:** Task 4
- **Tests:** written first by this task; `inspect`'s gain map line has no
  criterion, so its test checks S5 and S8 against AC-HDR-006.2's numbers
- **Model:** sonnet
- **Done when:** `check` passes with every section of the test profile
  except **Metadata**, and the sample waiting for part 2 (`tests/cli.rs`,
  "waits for part 2") runs

## Waves

| Wave | Tasks | Notes |
| --- | --- | --- |
| 1 | 1, 2 | parallel |
| 2 | 3 | |
| 3 | 4 | |
| 4 | 5 | |

## Checked another way

- The owner's browser check of the gain map sections, on an HDR and an SDR
  display (MVP exit criterion 3).
- S13's time and memory (Task 2), and the test times on Windows and Fedora.

## Wrap-up

Full checks on Windows and Fedora; MVP status for areas 2 and 3; the
report.

## Notes

None yet.
