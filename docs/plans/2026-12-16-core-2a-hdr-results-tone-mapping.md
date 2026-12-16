# Core, part 2a: HDR Results and Tone Mapping

> Status: **Done** (#8)
> Roadmap: [MVP](2026-12-16-mvp-roadmap.md), part C, after [part 1](2026-12-15-core-1-formats-sizing-cli.md),
> before [part 2b](2026-12-16-core-2b-gain-maps.md) and
> [part 3](2026-12-15-core-3-metadata.md). Starts when part 1 is merged.

**Goal:** HDR sources are written as PQ or HLG with their own light levels,
and as SDR results through tone mapping with the knee curve. **Pull
request:** "HDR images convert to PQ, HLG and tone-mapped SDR results"

**Spec:** [REQ-HDR-001 to 003](../requirements/hdr.md) and AC-FMT-005.6.
Not here: gain map JPEGs, as results or sources (REQ-HDR-004 to 007,
REQ-SIZE-006, and AC-HDR-001.1's JPEG case), which are
[part 2b](2026-12-16-core-2b-gain-maps.md).

**Approach:** Part 1 already has the HDR handling setting with its
choices and errors, the knee setting with its range, and PQ ↔ HLG through
scRGB (`encode::resolve`); their tests may be **already green**. The knee
curve starts from the spike's `tonemap.rs` (`Curve::Knee`, `Mapper`), and
runs over the pixel buffer with `source::parallel_pixels` (D-1.7). The
source's peak is measured once per source, on the full-size decoded image,
before resizing.

**Start (orchestrator):** `src/hdr/mod.rs` with empty `tonemap`, `light`
and `peak` modules, an empty `src/jxl.rs`, both added to `src/lib.rs`; the
test target `tests/hdr/main.rs` with empty `reference`, `results` and
`tone_mapping` modules.

## Interfaces

Between Task 2 (tests) and Task 3 (code):

```rust
// src/hdr/tonemap.rs
/// The knee curve of REQ-HDR-003; values are × SDR white.
pub struct KneeCurve { pub knee: f64, pub peak: f64 }
impl KneeCurve {
    /// A peak below 1.0 counts as 1.0.
    pub fn new(knee: f64, peak: f64) -> KneeCurve;
    /// Maps one max(R,G,B) value.
    pub fn map(&self, y: f64) -> f64;
}
/// Tone-maps linear RGB pixels (3 floats each, × SDR white, in the
/// result's primaries) in place, scaling each pixel by map(max)/max.
/// Doesn't clip.
pub fn tone_map(rgb: &mut [f32], curve: &KneeCurve);
```

## Tasks

### Task 1: The JPEG XL header reader

- **Covers:** the intensity target needed by AC-HDR-002.5 and 003.3
- **Files:** owns `src/jxl.rs`; reads S4, S13
- **Depends on:** none
- **Tests:** written first by this task, as unit tests in `src/jxl.rs`
- **Model:** sonnet
- **Done when:** S4 reads 704 nits, S13 604 nits, a file written with
  `stonits` reads that value, and a JPEG XL without tone mapping fields
  reads none

Parse the codestream, bare or in `jxlc`/`jxlp` boxes, up to the tone
mapping fields of the image metadata (LV-11). A malformed header is an
error, not a panic.

### Task 2: Tests for the knee curve

- **Covers:** AC-HDR-003.1, 003.2; the reference curve for 003.4
- **Files:** owns `tests/hdr/reference.rs`, `tests/hdr/tone_mapping.rs`;
  stubs in `src/hdr/tonemap.rs`
- **Depends on:** none
- **Tests:** this task is the tests
- **Model:** sonnet
- **Done when:** the tests compile against the stubs of **Interfaces** and
  fail on `todo!()`

The reference curve is written from the formula in REQ-HDR-003, not from
the spike or the core.

### Task 3: The knee curve

- **Covers:** AC-HDR-003.1, 003.2
- **Files:** owns `src/hdr/tonemap.rs`
- **Depends on:** Task 2
- **Tests:** by Task 2
- **Model:** sonnet
- **Done when:** Task 2's tests pass

Move `Curve::Knee` and `Mapper` from the spike, without the other curves.

### Task 4: HDR results and their light levels

- **Covers:** AC-HDR-001.1 (PNG, AVIF, JPEG XL, WebP), 001.2, 001.3,
  002.1 to 002.5
- **Files:** owns `src/hdr/light.rs`, `src/encode.rs`,
  `tests/hdr/results.rs`
- **Depends on:** Task 1
- **Tests:** written first by this task
- **Model:** sonnet
- **Done when:** the tests pass; tests already green are listed

MaxCLL and MaxFALL from the result's pixels after clipping, in its
primaries (D-2.8); `clli-*` for HDR PNG and AVIF, `stonits` for HDR
JPEG XL; the source's `clli-*` never copied.

### Task 5: Tone mapping SDR results

- **Covers:** AC-HDR-003.3 to 003.7, AC-FMT-005.6
- **Files:** owns `src/hdr/peak.rs`, `src/encode.rs`, `src/process.rs`,
  `tests/hdr/tone_mapping.rs`, `tests/formats.rs`
- **Depends on:** Tasks 1, 3, 4
- **Tests:** written first by this task; 003.4 compares with Task 2's
  reference
- **Model:** sonnet
- **Done when:** the tests pass, and the `NotImplemented` error for SDR
  results of HDR sources is gone

The source's peak in the order of D-2.5, with where it came from (for
`inspect`). Tone mapping works in the result's primaries, then clips to
its gamut.

### Task 6: The CLI's HDR sections

- **Covers:** REQ-CLI-005's sections **PQ ↔ HLG**, **Tone mapping**, and
  **SDR sources, HDR outputs** except its JPEG rows; REQ-CLI-004's peak and
  its origin in `inspect`
- **Files:** owns `src/check/`, `src/bin/light-accretor-cli.rs`,
  `tests/cli.rs`
- **Depends on:** Task 5
- **Tests:** written first by this task; `inspect`'s peak has no criterion,
  so its test checks S3 (704 nits, content light level) and S1 (measured)
- **Model:** sonnet
- **Done when:** `check` passes with the new sections, and the print
  waiting for tone mapping (`tests/cli.rs`, "needs tone mapping") runs

## Waves

| Wave | Tasks | Notes |
| --- | --- | --- |
| 1 | 1, 2 | parallel |
| 2 | 3, 4 | parallel: Task 3 owns only `tonemap.rs` |
| 3 | 5 | |
| 4 | 6 | |

## Checked another way

- The owner's browser check of the sections **PQ ↔ HLG**, **Tone mapping**
  and **SDR sources, HDR outputs**, on an HDR and an SDR display (MVP exit
  criterion 3).
- Test times on Windows and Fedora, against part 1's (about a minute on
  Windows).

## Wrap-up

Full checks on Windows and Fedora; MVP status for area 2; the report.

## Notes

- Task 1: the orchestrator fixed three fields of the colour encoding after
  green (the rendering intent only without an ICC profile, no transfer
  function for XYB, spot colour is type 2) and added tests on S12's two
  files.
- Task 3 was done by the orchestrator: a few lines.
- AC-HDR-001.1's WebP case moved from Task 4 to Task 5: an SDR WebP of an
  HDR source needs tone mapping. _(My call.)_
- AC-HDR-002.4 now says "a lossless AVIF": a lossy AV1 decode overshoots
  S3's brightest pixel by 8.5% (756 nits in the file, 820 decoded). Owner
  decision, 2026-12-16; the test changed after red for it.
- The **Tone mapped** class uses **8 bit, converted** for lossless 8-bit
  results (AC-HDR-003.4 changed): rounding onto the 8-bit BT.2020 grid alone
  gives max 3.1–3.6, mean 0.54–0.79; at 16 bit the core matches the
  reference within mean 0.003. Owner decision, 2026-12-16; the test changed
  after red for it.
- Task 5 also covers AC-HDR-002.4's sentence on S3's SDR result, and changed
  `src/check/mod.rs` mechanically (one peak per source in `run_rows`). A
  JPEG XL header the reader can't parse measures the peak instead of failing
  the conversion. _(My call.)_ The orchestrator moved tone mapping before
  JPEG's flattening, so that the background keeps its colour.
- libvips caches loads by file name: tests that decode two results must give
  them different names.
- REQ-CLI-005's Tone mapping row changed (owner decision, 2026-12-16): S13
  with a long edge of 2000 (the check test took 140 s with S13 at full
  size), and `patches` as lossless WebP (lossy WebP's 4:2:0 chroma gave
  p99 35.7 at the patches' saturated edges, against the Lossy limit of 35;
  quality 100 gave the same). Lossless 16-bit PNG rows of HDR sources pass
  **Exact**.
- Fixes after the code review (2026-12-16), each with a test that failed
  first: an SDR result of an HDR source keeps the source's sRGB or Display
  P3 primaries (`Encoding::kept` holds the HDR rule; Adobe RGB and custom
  HDR primaries fall back to BT.2020, _my call_); the measured peak leaves
  out fully transparent pixels (owner decision, REQ-HDR-003 changed); the
  JPEG XL reader ignores a box cut off at the end of the file. `inspect`
  decodes only to measure the peak (its test was already green: the decode
  is lazy). "SDR exports" became "SDR images" (glossary).
- The owner's browser check of **PQ ↔ HLG**, **Tone mapping** and **SDR
  sources, HDR outputs** passed (2026-12-16).
- Test times (2026-12-16), whole workspace: Windows 2 min 8 s (the check
  test 107 s, `hdr` 5 s), Fedora (WSL) 2 min 7 s with the test build (the
  check test 91 s, `hdr` 5 s). Part 1: about 1 min on Windows (the check
  test 45 s).
- HDR results are computed twice: once to measure their light levels, once
  by the saver.
