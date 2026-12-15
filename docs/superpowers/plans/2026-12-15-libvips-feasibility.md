# libvips Feasibility Check Plan

> Steps use checkbox (`- [ ]`) syntax for tracking. Each **Checkpoint** is a
> stop for the owner to review the results before the next task starts.

**Goal:** Find out, before any requirements for the Rust core are written,
what libvips 8.19.0 through rs-vips 0.8.0 does for Light Accretor's
conversions, and what we have to write ourselves. Settle the **[verify]**
items in [the brief](../../PROJECT_BRIEF.md) sections 2 and 3 (libvips),
record the answers as decisions, and leave a set of reference images and a
round-trip checker that the core's tests can reuse.

**Approach:** A throwaway Rust command-line program, `spikes/libvips-check`,
with one subcommand per question. It is not the core: no architecture, no
error handling beyond `anyhow`, no UI. Every result it produces is checked
in two ways:

1. **Numerically:** synthetic images with known pixel values are written,
   read back and compared in linear light (scRGB float), so that a wrong tag
   or a clipped highlight shows up as a number.
2. **Visually:** the owner opens a generated HTML page in Chrome on an HDR
   display, which is how a browser (the product's real target) shows the
   files.

**Tech stack:** Rust 1.100.1 (MSVC) on Windows 11, rs-vips 0.8.0, libvips
8.19.0 (official Windows build), `anyhow`, `clap`. Then Fedora 45 in WSL with
the same program.

**Output:**

- `docs/prototype/libvips-feasibility-report.md`: answers to every question
  below, with the evidence.
- `docs/architecture/decisions.md`: decisions D-1.x (image library) and
  D-2.x (HDR handling) that come out of the report.
- `docs/PROJECT_BRIEF.md`: **[verify]** marks replaced by the findings.
- `samples/README.md`: the sample manifest (see Task 0).
- `spikes/libvips-check/`: kept in the repository as a reference until the
  core replaces it.
- `docs/prototype/libvips-issues.md`: libvips (and rs-vips) problems found
  on the way, with repro commands, to analyse and report upstream after the
  plan.

## What we already know (from the rs-vips 0.8.0 source, 2026-12-15)

- rs-vips 0.8.0 is generated from libvips **8.19.0**. Its build script links
  through **vcpkg** on Windows (MSVC), and falls back to a plain
  `libvips` import library (`libvips.lib`) when vcpkg doesn't have it. On
  Linux it uses `pkg-config`.
- Operations that exist: `uhdrload`/`uhdrsave` (gain map JPEG, through
  libultrahdr) with `gainmap_scale_factor` and `max_content_boost`,
  `UHDR2scRGB`, `CICP2scRGB`/`scRGB2CICP` (H.273 primaries, transfer and
  matrix), `sRGB2scRGB`/`scRGB2sRGB`, `VipsImage::get_gainmap()`, and
  `thumbnail` with `linear`, `crop` (`Interesting`) and `size` (down only).
- The PNG, HEIF/AVIF and JPEG XL savers accept CICP-tagged images. The
  JPEG XL saver also accepts scRGB directly.
- Metadata can be kept per kind: `ForeignKeep` has `Exif`, `Xmp`, `Iptc`,
  `Icc`, `Other` and **`Gainmap`**.
- **There is no tone mapping operation.** (`tonelut` is a Lab tone curve,
  not HDR → SDR.)
- **Adobe RGB has no CICP code** (it isn't in H.273), so Adobe RGB images
  are tagged with an ICC profile only. The same goes for JPEG XL's custom
  primaries unless JPEG XL's own colour encoding carries them.
- AVIF goes through libheif with AV1 only (verified by the owner).

## Global constraints

- libvips for Windows: the official `vips-dev-x64-all-8.19.0` build, unpacked
  into `third_party/libvips/windows-x86_64/`. The folder is git-ignored. A
  script, `scripts/fetch-libvips.ps1`, downloads it by a pinned URL and
  SHA-256, so that anyone can reproduce the set-up.
- The spike is its own Cargo package outside the main crate
  (`spikes/libvips-check/Cargo.toml`), so that its dependencies don't leak
  into the product. The root `Cargo.toml` excludes `spikes/`.
- All comparisons happen in **scRGB float** (linear light, BT.709 primaries,
  1.0 = SDR white = 80 nits on Windows' scale), whatever the format.
- PQ is decoded with 203 nits as SDR white (ITU-R BT.2408) and HLG with a
  1000-nit nominal peak, unless a test says otherwise. The report says which
  values were used for each result.
- Generated files go to `spikes/libvips-check/out/`, which is git-ignored.
- Shell snippets in docs must be PowerShell or POSIX `sh`. No Bash-only
  syntax. (The owner uses Fish on Linux.)
- Commit messages follow `CLAUDE.md`: plain sentences, no type prefixes. End
  each commit message with the attribution lines from the session.

---

## Task 0: Sample manifest (owner, in parallel)

The owner is putting real sample images into `samples/`. The synthetic images
from Task 3 cover the numeric checks; the real samples catch what real
applications get wrong.

- [x] Add `samples/README.md` with one row per file:

  | Column | Example |
  | --- | --- |
  | File | `resolve/still-pq-p3.png` |
  | Made by | DaVinci Resolve 20.2, Export Still |
  | Format | PNG, 16-bit |
  | Dynamic range | HDR |
  | Transfer function | PQ |
  | Primaries | Display P3 |
  | Expected look | "Sun highlights well above SDR white" |
  | Notes | Known non-compliant: … |

- [x] Wanted samples. All exist except **S9** (no iPhone; S5 and S8 carry
  ISO 21496-1 metadata, but next to `hdrgm` XMP, so an ISO-only file isn't
  covered). **S12** is generated from S4 and S6 by
  `samples/tools/make_custom_primaries.py`, and a copy of S10 with
  orientation 6 is in `samples/generated/`. (2026-12-15)

  | # | Sample | Tasks |
  | --- | --- | --- |
  | S1 | DaVinci Resolve HDR PNG, PQ (the non-compliant kind) | 2, 7 |
  | S2 | DaVinci Resolve HDR PNG, HLG, if it can make one | 2, 7 |
  | S3 | Lightroom HDR export: AVIF (PQ or HLG) | 2, 4 |
  | S4 | Lightroom HDR export: JPEG XL | 2, 4 |
  | S5 | Lightroom HDR export: gain map JPEG | 2, 5 |
  | S6 | Lightroom SDR export in Adobe RGB (JPEG) | 2, 4, 8 |
  | S7 | HDR game screenshot, PNG (and which tool took it) | 2, 4 |
  | S8 | Phone photo, gain map JPEG (Android Ultra HDR) | 2, 5 |
  | S9 | Phone photo, gain map JPEG or AVIF from an iPhone (ISO 21496-1) | 2, 5 |
  | S10 | SDR sRGB JPEG with full EXIF (camera, GPS, orientation ≠ 1) | 2, 8 |
  | S11 | SDR Display P3 PNG or JPEG | 2, 4 |
  | S12 | JPEG XL with custom primaries, if any tool makes one | 2, 4 |
  | S13 | A large HDR image, 24 MP or more | 9 |
  | S14 | An image with transparency (PNG or WebP) | 4 |

- [x] `samples/` goes into Git directly, not Git LFS, and the samples may be
  published with the repository. (Owner decision, 2026-12-15.)

Tasks 1 and 3 don't need the samples, so they can start right away.

---

## Task 1: libvips on Windows, spike scaffold

- [x] `scripts/fetch-libvips.ps1`: download `vips-dev-x64-all-8.19.0.zip`
  from the libvips GitHub releases, check its SHA-256, unpack into
  `third_party/libvips/windows-x86_64/`. Add the folder to `.gitignore`.
- [x] Check whether the zip ships an MSVC import library (`lib/libvips.lib`).
  If it doesn't, generate one from the DLL's exports (`dumpbin /exports` →
  `.def` → `lib /def`), as Kinoteka did for `mpv.lib`. Record which way
  worked. (It ships one; nothing to generate.)
- [x] `spikes/libvips-check`: Cargo package with `rs-vips = "=0.8.0"`,
  `clap`, `anyhow`. Its `build.rs` adds
  `third_party/libvips/windows-x86_64/lib` to the link search path. A
  `scripts/spike.ps1` puts `bin/` on `PATH` and runs the program.
- [x] Subcommand `probe`: print the libvips version, `VIPS_CONFIG`, and
  whether each loader and saver we need is present: `pngload`/`pngsave`
  (and whether it's libspng or libpng), `jpegload`/`jpegsave`,
  `uhdrload`/`uhdrsave`, `jxlload`/`jxlsave`, `heifload`/`heifsave` with
  which AV1 encoders (`aom`, `rav1e`, `svt`) and decoders, and
  `webpload`/`webpsave`.
- [x] Confirm that loading an HEVC HEIF fails cleanly (an error, not a crash).

**Checkpoint 1:** the spike builds and runs on Windows; `probe` output is in
the report. Answers: does rs-vips 0.8.0 build and link against the official
Windows build of 8.19.0, and which codecs does that build have?

---

## Task 2: Inspect the samples

- [x] Subcommand `inspect <file|folder>`: for each file print the loader
  used, size, bands, band format (`uchar`/`ushort`/`float`),
  interpretation, every metadata field libvips sets (CICP fields, ICC
  profile description, gain map and its metadata, EXIF, XMP, IPTC,
  orientation, `xres`/`yres`), and whether `get_gainmap()` returns an image.
- [x] Run it on every sample from Task 0 and put the table in the report.
- [x] Note, for each HDR sample, how libvips identifies it as HDR: CICP,
  an ICC profile, a gain map, or nothing (a sign of a non-compliant file).

Can start without all samples and be re-run as they arrive.

---

## Task 3: Reference images and round trips (PQ, HLG, primaries)

The heart of the check: can every supported format carry every transfer
function and set of primaries we need, losslessly enough?

- [x] Subcommand `make-refs`: generate synthetic scRGB float images with
  known values:
  - a grey ramp from 0 to 10× SDR white (to see clipping and the transfer
    function's shape);
  - colour patches at the edges of Display P3 and BT.2020 (outside sRGB),
    at SDR white and at 4× SDR white;
  - a fine detail pattern (for the resize tests in Task 6).
- [x] Subcommand `roundtrip`: for each combination below, convert the
  reference with `scRGB2CICP` (or an ICC profile where CICP can't express
  it), save, load the file again, convert back to scRGB and report the
  largest error, in linear values and in ΔE ITP (ITU-R BT.2124), plus
  whether any value got clipped:

  | Format | Bit depth | Transfer | Primaries |
  | --- | --- | --- | --- |
  | PNG | 16 | PQ, HLG | BT.2020, Display P3 |
  | PNG | 8, 16 | sRGB | sRGB, Display P3, BT.2020, Adobe RGB (ICC) |
  | AVIF | 10, 12 | PQ, HLG | BT.2020, Display P3 |
  | AVIF | 8, 10 | sRGB | sRGB, Display P3, BT.2020, Adobe RGB (ICC) |
  | JPEG XL | 10, 16, float | PQ, HLG | BT.2020, Display P3, custom |
  | JPEG XL | 8 | sRGB | sRGB, Display P3, Adobe RGB, custom |
  | JPEG | 8 | sRGB | sRGB, Display P3, Adobe RGB (ICC) |
  | WebP | 8 | sRGB | sRGB, Display P3 (ICC) |

  Lossless where the format allows it (so that errors come from tagging,
  not compression), then once at a typical lossy quality.
- [x] Check with an independent tool that the tags in the files are what a
  browser reads: `cICP` chunk in PNG, `nclx` in AVIF, the colour encoding
  in JPEG XL (`jxlinfo`), and ICC profiles (`exiftool`). Note which tools
  were used.
  (exiftool 13.54 for PNG, AVIF, JPEG and WebP; `jxlinfo` from the owner's
  libjxl 0.12.0 tools in `C:\soft\libjxl\bin` for JPEG XL.)
- [x] Subcommand `html`: write `out/index.html` that shows every result next
  to the reference, for viewing in Chrome.

**Checkpoint 2:** the owner opens `out/index.html` in Chrome on an HDR
display (Windows), and checks that every HDR result looks like its reference
and every SDR result looks normal. Answers: which format × transfer ×
primaries combinations libvips gets right, and which need help from us. (Owner's check, 2026-12-15: looks right.)

---

## Task 4: Real samples through the round trip

- [x] Run the same round trip on the real samples (S3, S4, S6, S7, S11, S12,
  S14): load, convert to scRGB, save to every supported format with the
  same transfer function and primaries, load again, compare.
- [x] Check that transparency survives (S14), and that orientation is
  handled (applied or kept, S10).
- [x] Add the results to `out/index.html`.

---

## Task 5: Gain map JPEGs

- [x] **Read:** load S5, S8, S9 with `uhdrload`; get the HDR rendition with
  `UHDR2scRGB`. At what headroom? Find which option sets it, and what the
  default is. Does the ISO 21496-1 file (S9) load as well as the Android
  one (S8)?
- [x] **Resize, keeping the gain map:** shrink a gain map JPEG with
  `thumbnail` and with `resize`, save with `uhdrsave`
  (`keep` including `Gainmap`), and check that the result still has a gain
  map of the right size, and the same look.
- [x] **Create from PQ/HLG:** save a PQ and an HLG reference (and S3, S4)
  with `uhdrsave`. Find out how libultrahdr makes the SDR base image (its
  own tone mapping?), whether we can supply our own base image, and what
  `max_content_boost` and `gainmap_scale_factor` change.
- [x] **Gain map JPEG → PQ/HLG:** convert S5/S8 to AVIF and JPEG XL in PQ and
  HLG; note which headroom was used.
- [x] Add all results to `out/index.html`.

**Checkpoint 3:** the owner checks the gain map results in Chrome on an HDR
display and on an SDR display (or with HDR off), since a gain map JPEG must
look right on both. (Owner's check, 2026-12-15: looks right.)

---

## Task 6: Resizing HDR images

- [x] Resize the HDR references in scRGB float with each libvips kernel
  (`nearest`, `linear`, `cubic`, `mitchell`, `lanczos2`, `lanczos3`,
  `mks2013`, `mks2021`). Check that values above 1.0 survive, that the
  detail pattern doesn't shift in brightness (the gamma-space resize bug),
  and note ringing around bright highlights per kernel.
- [x] Compare `thumbnail` (with `linear: true`) against `resize` on an image
  already in scRGB: same result? Does `thumbnail` handle CICP-tagged and
  gain map input correctly, or does it assume sRGB?
- [x] Try each fit the vision names: fit inside a box, long edge,
  percentage, fill an exact size and crop (`crop` with `centre` and
  `attention`). Confirm that `size: down` never enlarges.

---

## Task 7: Tone mapping (HDR → SDR)

- [x] Confirm that libvips has no HDR → SDR tone mapping, beyond clipping
  in `scRGB2sRGB`.
- [x] Find what the gain map saver uses internally (libultrahdr's tone
  mapper) and whether we can call it for SDR outputs too, so that the SDR
  results and the base images of gain map JPEGs match.
- [x] Prototype one tone mapping curve in Rust (the ITU-R BT.2390 EETF on
  the maximum of R, G and B, as a starting point) applied with libvips
  arithmetic or over a memory buffer. Measure its speed on S13 and compare
  its look with libultrahdr's base image.
- [x] Note which inputs a tone mapping option will need (the source's peak
  brightness: from metadata such as `cLLi`/MaxCLL, or measured from the
  pixels).
- [x] Add the results to `out/index.html`.

**Checkpoint 4:** the owner compares the tone-mapped SDR results with the
HDR sources and libultrahdr's base images, and picks a direction.

---

## Task 8: Metadata and DPI

- [x] For each output format, save with `keep` set to each of: none, EXIF
  only, XMP only, ICC only, all. Check with `exiftool` what actually ends up
  in the file.
- [x] Set `xres`/`yres` (DPI) and check what each format writes: PNG
  `pHYs`, JPEG JFIF/EXIF, WebP, AVIF and JPEG XL (EXIF only?).
- [x] Check that stripping EXIF also handles orientation (the image must be
  rotated first, or it will show sideways).
- [x] Check that a GPS location can be removed while other EXIF is kept, or
  record that libvips can't do it.

---

## Task 9: Speed and memory

- [x] On S13 (or a synthetic 24 MP HDR image): load once, produce three
  outputs (thumbnail AVIF, full-size JPEG XL, gain map JPEG). Measure time
  and peak memory, and how both change with `Vips::concurrency_set`.
- [x] Note the numbers in the report as input for the non-functional
  requirements.

---

## Task 10: Fedora 45 (WSL)

- [x] In the `FedoraLinux-45` WSL distribution: check `dnf info vips` and
  the codec subpackages (`vips-heif`, `vips-jxl`, …). Is it 8.19.0, and
  does it have libultrahdr? If not, build libvips 8.19.0 from source with
  Meson into a local prefix, and record the dependencies. (8.18.3; built
  from source by `scripts/build-libvips-linux.sh`, which lists the
  packages.)
- [x] Build the spike with `pkg-config`, run `probe`, `roundtrip` and the
  gain map tasks, and compare the numbers with Windows. Any difference
  (codec versions, missing features) goes into the report.

**Checkpoint 5:** both platforms give the same results, or the report
says why not. (Owner's check, 2026-12-15: the page looks the same in Chrome
on Linux as on Windows.)

---

## Task 11: Report, decisions, brief

- [x] Write `docs/prototype/libvips-feasibility-report.md`: one section per
  question, with the answer, the evidence (tables from the program), and
  what the core has to do itself.
- [x] Add decisions to `docs/architecture/decisions.md` (create it from
  Kinoteka's layout): D-1.x for the image library (versions, where it comes
  from on each platform, what we use rs-vips for and what we wrote
  ourselves), D-2.x for HDR handling (working colour space, PQ and HLG
  reference levels, tone mapping direction, gain map creation).
- [x] Update `docs/PROJECT_BRIEF.md`: replace each settled **[verify]** with
  the finding, and list what's still open.

---

## Open questions for the owner

None at the moment.
