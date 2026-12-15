# Core, part 1: Formats, Sizing and the CLI

> Steps use checkbox (`- [ ]`) syntax for tracking. MVP step 2, first of
> three pull requests (this one, [HDR](2026-12-15-core-2-hdr.md),
> [metadata](2026-12-15-core-3-metadata.md)).

**Goal:** The core reads every supported format, recognises and decodes its
colour, resizes it, and writes every format with the right tags and encoding
settings, as [REQ-FMT](../../requirements/formats.md) and
[REQ-SIZE](../../requirements/sizing.md) say. The CLI of
[REQ-CLI](../../requirements/cli.md) drives it, and the conversion tests run
in the PR checks on both runners (AC-REL-001.4).

**Approach:** Start from the spike's code (`spikes/libvips-check/src`), not
a rewrite: `colour.rs`, `icc.rs`, `refs.rs` and the decode, compare and
encode parts of `roundtrip.rs` move into the core and gain tests and error
handling. The pipeline follows "Consequences for the architecture" in
[decisions.md](../../architecture/decisions.md): load, identify, decode to
scRGB, `autorot`, resize and crop, per output set the colour encoding,
encode.

**Out of this pull request:** tone mapping, gain map creation and gain map
JPEG sources beyond loading (part 2), metadata presets, DPI and XMP (part
3). Until part 2, an HDR source with an SDR result, or a gain map JPEG
output, is an error saying "not implemented yet"; until part 3, results are
written with `keep` none plus their colour metadata, and orientation is
applied (REQ-META-005 is needed for fits).

**Tech stack:** Rust (pinned in `rust-toolchain.toml`), rs-vips 0.8.0,
libvips 8.19.0 from `third_party/libvips.toml`, `anyhow`/`thiserror`,
`clap`, `serde` + `toml`, `png` (the check's own PQ PNG writer).

## Layout

The `light-accretor` package becomes a library (the core) with two binaries;
the app's `main.rs` stays a stub until step 5. _(Proposal; module names can
change while building.)_

| Path | What |
| --- | --- |
| `src/lib.rs` | The core's public API: `Source::open`, `Output` settings, `process(source, outputs) -> results` |
| `src/colour/` | From the spike's `colour.rs`: primaries, matrices, PQ, HLG, sRGB, ΔE ITP; `icc.rs` (parse, `cicp` tag, colorants) and the core's own ICC profile writer (sRGB, Display P3, BT.2020) |
| `src/source.rs` | Loader whitelist (`vips_operation_block_set`), signature sniffing for the "not supported" reason, `fail_on`, first frame, recognising the encoding (REQ-FMT-002), decoding to scRGB (REQ-FMT-003) |
| `src/settings.rs` | `Output` and its settings, defaults, ranges and validation errors (REQ-FMT-008, REQ-SIZE-001, REQ-CLI-002) |
| `src/sizing.rs` | Scale and crop maths (REQ-SIZE-002, 003), premultiplied resize (REQ-SIZE-004, 005) |
| `src/encode.rs` | Colour encoding and tags (REQ-FMT-005, 006, 007), saver options (REQ-FMT-009) |
| `src/check/` | References, expected images, ΔE ITP statistics, classes and limits, tag readers for PNG chunks and AVIF boxes, HTML page; used by the tests and by `check` |
| `src/bin/light-accretor-cli.rs` | `inspect`, `convert`, `check` |
| `tests/` | One file per requirement file: `formats.rs`, `sizing.rs`, `cli.rs`; tests named after their AC (`ac_fmt_002_1_...`) |

## Tasks

### Task 1: Core crate and libvips set-up

- [ ] Move rs-vips to `[dependencies]`; keep `build.rs` (D-1.3) as it is.
- [ ] `src/lib.rs` with one `init()` (libvips init, glib log routing to the
  core's log so that per-tile warnings don't reach stderr, LV-12), the
  loader whitelist, and a `Vips::shutdown` guard.
- [ ] Move `colour.rs` and `icc.rs` from the spike with their tests; add
  ICC colorant reading (rXYZ/gXYZ/bXYZ, `chad`, TRC) for REQ-FMT-002's
  standard-profile match and for HDR custom primaries.
- [ ] Opt-level for tests: the check's per-pixel maths on 4K and 36 MP
  images is too slow unoptimised, so `[profile.test]` (and `dev` for this
  crate) get `opt-level = 2`. Measure the effect on build time.

### Task 2: Reading (REQ-FMT-001 to 004)

- [ ] `Source::open`: content-based acceptance, the six loaders, HEVC check
  (`heif-compression`), signature sniffing for the reason, `fail_on`
  truncated, page 0, greyscale and CMYK to RGB.
- [ ] Recognition in the order of D-2.3, with the standard-profile match.
- [ ] Decoding: CICP on a fresh copy (LV-3, D-1.6), 16-bit quantisation of
  float PQ/HLG (LV-2), ICC via `icc_import`, HDR custom primaries with the
  core's own matrix and PQ/HLG, Resolve PNGs from the `cicp` tag.
- [ ] `autorot` on load (REQ-META-005's first half).
- [ ] Tests: AC-FMT-001.x to 004.x. Test fixtures (truncated S10, a TIFF and
  GIF header, an animated WebP, a greyscale PNG, a CMYK JPEG) are made by
  the tests in a temporary folder, not committed.

### Task 3: Writing (REQ-FMT-005 to 009)

- [ ] The core's ICC profile writer: matrix-and-curve v4 profiles for
  sRGB, Display P3 and BT.2020 with the sRGB transfer function; check them
  against lcms (`icc_import` of a ramp through each) in a test.
- [ ] Encoding from scRGB: remove the source's ICC and CICP on a fresh
  copy, set all four CICP fields (LV-13), `scRGB2CICP` or `icc_export` for
  kept profiles, bit depth "Auto", the sRGB profile setting, flattening for
  JPEG in linear light, AVIF matrix (LV-8), JPEG XL at 8 or 16 bit (LV-1).
- [ ] Savers with the options of REQ-FMT-009; format size limits.
- [ ] Measure PNG `filter` all against libvips' default (size, time) on
  S7, S10, S14; keep it or drop it and update REQ-FMT-009.
- [ ] Tests: AC-FMT-005.x to 009.x, using the classes of "How conversions
  are checked". Confirm the S12 DaVinci Wide Gamut limit of AC-FMT-003.3
  with the first measurement; change the requirement if it disagrees.

### Task 4: Sizing (REQ-SIZE-001 to 005)

- [ ] Scale and crop maths as pure functions, unit-tested against the
  table of AC-SIZE-002.1.
- [ ] `resize` with mitchell and separate scales, `extract_area`,
  premultiplied alpha, no resampling at scale 1.
- [ ] Move the spike's `highlights` and `detail` references into
  `src/check/`.
- [ ] Tests: AC-SIZE-001.x to 005.x. REQ-SIZE-006 (gain map JPEGs) waits for
  part 2.

### Task 5: The CLI (REQ-CLI-001 to 005)

- [ ] `inspect`, `convert` (settings file and `--set`, folders, naming,
  per-result line, exit codes), `check` (the rows of the test profile that
  this pull request can run, `report.md`, `index.html`).
- [ ] Tests: AC-CLI-001.x to 005.x that don't need parts 2 and 3; the rest
  are marked in the test file and added there.

### Task 6: PR checks and memory

- [ ] The conversion tests run in `cargo test --workspace` on both runners
  (AC-REL-001.4), none skipped. Keep the run time in check: S13 at full
  size only where a criterion needs it; note the Linux and Windows test
  times in the pull request.
- [ ] Measure the malloc arena limit again (D-1.7) on Linux with the core:
  S13 through the test profile's outputs with and without
  `MALLOC_ARENA_MAX=2` (peak RSS and time); record the result in D-1.7 and
  say how the core sets it (environment at start, `mallopt`, or another
  allocator).

### Task 7: Wrap-up

- [ ] `cargo fmt`, Clippy with `-D warnings`, tests on Windows and Fedora.
- [ ] Owner's browser check of the `check` page for this pull request's
  sections (formats, colour primaries, repaired HDR PNGs, custom primaries,
  transparency, orientation, fits, resizing HDR).
- [ ] MVP implementation status: areas 1 and 3 (and the CLI) updated.
- [ ] Pull request: "The core reads and writes every supported format and
  resizes images, with a test CLI".
