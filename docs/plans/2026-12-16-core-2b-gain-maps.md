# Core, part 2b: Gain Map JPEGs

> Status: **Done** (#9)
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

- Task 1 ran in a worktree made from `master`; the orchestrator brought its
  two files onto the branch. `apply` works in the base image's own colour
  primaries (linear, 1.0 = SDR white); the caller converts. _(My call.)_
- Task 2: `Resolved` has a `gain_map` flag; a gain map JPEG's target is SDR
  Display P3 with the knee. The base image is tone-mapped then flattened,
  the HDR side flattened, so the background's gain is 0. _(My calls.)_
- Task 2, measured (ΔE ITP max / p99 / mean; peak kept). **Gain map**
  check: `ramp` 3.34 / 1.71 / 0.31, `patches` 3.19 / 3.19 / 0.79,
  `highlights` 1.88 / 0.71 / 0.08; S1 mean 3.36, peak 1.00; S2 3.84, 0.99;
  S3 2.28, 0.98; S4 2.12, 0.99; S7 1.41, 1.01; S13 2.26, 0.95. Base images,
  **Lossy**: p99 5.6–17.0, mean 1.4–3.8.
- S13 → gain map JPEG, release CLI on Windows: 1.40 s end to end (decode,
  peak, both passes and `uhdrsave` at Q 90), peak working set 1219 MB,
  7.3 MB file; the spike's 0.7 s and 1.2 GB were for the half-resolution
  gain map step alone.
- `formats::ac_fmt_008_6_lower_effort_is_larger_and_faster` (a timing test)
  failed once under a loaded machine and passed on its own.
- Task 3 also changed `encode::resolve` (a gain map JPEG's SDR result is its
  base image, not tone-mapped) and `process.rs` (PQ and HLG results come
  from the rendition, made once per source; `PeakCache` became
  `SourceCache`). _(My calls.)_ AC-HDR-005.2's test changed after red: the
  peak is the largest luminance, as the spike measured 709 and 1018 nits.
- Task 3's implementer left a stray `python -` process running, which held
  back its final report for about 25 minutes; the orchestrator stopped it
  and checked the work itself. Its measurements weren't reported; the tests
  check the limits.
- Bug found by running the tests on one thread: decoding a gain map JPEG's
  pixels rewrites `vips-loader` to `jpegload_buffer` on the image libvips
  caches for the file name, so the file failed to open a second time.
  `Source::open` now takes the loader from its class; a test failed first.
- `tests/cli.rs`'s "waits for part 2" sample (AC-CLI-003.1) was updated with
  Task 3, since S8 now converts (moved from Task 5).
- Task 4, measured (ΔE ITP mean, pixels of at least 1 nit; all pixels in
  brackets): **Gain map kept** S5 2.54 (2.70), S8 0.50 (0.54), limit 4.0;
  AC-SIZE-006.2 S5 3.79 (4.20), S8 3.65 (4.08); AC-SIZE-006.3 S5 left 3.53,
  centre 3.41, right 3.10; limit 6.5, which the first measurement confirms.
- AC-HDR-006.2 changed (owner decision, 2026-12-16): S8's gain map is
  505×505 for 2272×2274, about 1/4.5, not a quarter; the result's gain map
  is the size of the source's, and the test asserts that. Changed after red.
- `thumbnail_image` applies the orientation itself, but S5 and S8 have
  orientation 1, so no test shows it.
- Task 5: `check` has 195 results, all passing (Windows, release, 111 s).
  New classes **Gain map**, **Gain map kept** and **Gain map resized**
  (mean 6.5). A gain map JPEG made from a gain map JPEG keeps the source's
  own base-image profile, so its tag check looks at the profile's primaries
  only (REQ-HDR-006). Two existing row-count assertions in `tests/cli.rs`
  changed for the new JPEG rows of **SDR sources, HDR outputs**.
- Gain map JPEG sources in the check (ΔE ITP mean): PQ JPEG XL S5 2.74,
  S8 1.88; HLG AVIF S5 3.88, S8 2.67 (both **Lossy**, default settings);
  SDR PNG 0.00 against the base image.
- The owner's browser check of the gain map sections passed (2026-12-16).
- Test times (2026-12-16), whole workspace: Windows 166 s (the check test
  125 s), Fedora (WSL) 157 s (the check test 109 s).
