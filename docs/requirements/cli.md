# CLI

> Status: **Approved** (owner, 2026-12-15); the changes for profiles and
> batches (REQ-CLI-001, 002, 003, 006 and 007, step 4) approved 2026-12-17

This file covers the command-line tool that runs the core without a UI. It
is a **test tool, not a product** (vision, "not now"; MVP, target users): it
isn't packaged, has no stability promise, and is English only. It exists so
that the owner can run the core on any file, and so that MVP exit criteria 2
and 3 can be met before the UI exists (MVP, order of work, step 2): the
`check` command writes the test profile's results and a page for the
browser. Step 4 drives profiles and batches from it too (REQ-PROF,
REQ-BATCH). Points marked _(My call.)_ were decided while writing this
file; the whole file is the builder's proposal, since the MVP says only that
the CLI stays a test tool.

The settings it takes are those of [REQ-FMT](formats.md),
[REQ-SIZE](sizing.md), [REQ-META](metadata.md) and [REQ-HDR](hdr.md), with
the same defaults, ranges and errors; this file only names them.

## REQ-CLI-001: The tool

The CLI is a binary, `light-accretor-cli`, built from the workspace with
`cargo build` and run from the repository on Windows and Linux, with the
libvips of REQ-REL-003 and REQ-REL-004. It has five commands, `inspect`,
`convert`, `check`, `profile` and `run`, plus `--help` and `--version` (the app's version and
libvips'). Errors go to stderr; the exit code is 0 when everything
succeeded, 1 when any source image or check failed, and 2 for a usage error,
which includes an unknown setting or a value outside its range
(REQ-CLI-002). _(My call.)_

**Acceptance criteria**

- **AC-CLI-001.1** `light-accretor-cli --version` prints the version in
  `Cargo.toml` and libvips 8.19.0, on both runners.
- **AC-CLI-001.2** An unknown command or option prints the usage to stderr
  and exits with 2.
- **AC-CLI-001.3** No package of REQ-PKG contains the CLI.

## REQ-CLI-002: Output settings

`convert` takes the outputs' settings from a TOML file (`--settings
<file>`), with one `[[output]]` table per output, and from `--set
<key>=<value>` options, which apply to every output and win over the file.
Without a file, the `--set` options describe one output, named `out`. A
setting that isn't given has its default. An unknown key, a value outside
its range, or a setting missing where it's required (for example a fill
without a height) is an error that names the output and the key, and
nothing is written. _(My call: one syntax for both, so that a test profile
is a file and a one-off check is a command line.)_

| Key | Values | Requirement |
| --- | --- | --- |
| `name` | text; part of the result's file name | REQ-PROF-002 |
| `format` | `png`, `jpeg`, `jxl`, `avif`, `webp` | REQ-FMT-005 |
| `primaries` | `keep`, `srgb`, `display-p3`, `bt2020` | REQ-FMT-006 |
| `srgb-profile` | `true`, `false` | REQ-FMT-005 |
| `background` | `#rrggbb` | REQ-FMT-007 |
| `quality` | 1–100 | REQ-FMT-008 |
| `lossless` | `true`, `false` | REQ-FMT-008 |
| `bit-depth` | `auto`, `8`, `10`, `12`, `16` | REQ-FMT-008 |
| `effort` | the encoder's scale | REQ-FMT-008 |
| `fit` | `none`, `box`, `long-edge`, `percent`, `fill` | REQ-SIZE-001 |
| `width`, `height` | 1–65535, for `box` and `fill` | REQ-SIZE-001 |
| `long-edge` | 1–65535 | REQ-SIZE-001 |
| `percent` | 1–100 | REQ-SIZE-001 |
| `anchor` | `centre`, `top-left`, `top`, `top-right`, `left`, `right`, `bottom-left`, `bottom`, `bottom-right` | REQ-SIZE-003 |
| `metadata` | `keep-all`, `keep-all-but-gps`, `remove-all` | REQ-META-001 |
| `dpi` | 1–9999 | REQ-META-006 |
| `hdr` | `hlg`, `pq` (PNG, AVIF, JPEG XL), `gain-map` (JPEG), `sdr`; the default depends on the format | REQ-HDR-001 |
| `knee` | 0.25–0.95, in steps of 0.05 | REQ-HDR-003 |
| `pattern` | the result's file name without extension, with tokens | REQ-BATCH-002 |
| `folder` | a folder, relative to the source image's or absolute | REQ-BATCH-003 |

An example, as a file and as a command line (PowerShell):

```toml
[[output]]
name = "thumb"
format = "avif"
fit = "long-edge"
long-edge = 1024

[[output]]
name = "print"
format = "jpeg"
hdr = "sdr"
dpi = 300
metadata = "remove-all"
```

```powershell
light-accretor-cli convert samples/fh.png --out out --set format=webp --set fit=box --set width=1000
```

**Acceptance criteria**

- **AC-CLI-002.1** The example file run on S7 writes `fh-thumb.avif` and
  `fh-print.jpg`, with the settings the file gives and the defaults for the
  rest.
- **AC-CLI-002.2** `--set quality=50` with the example file applies quality
  50 to both outputs.
- **AC-CLI-002.3** A file with `qualty = 50`, one with `quality = 0` and one
  with `fit = "fill"` and no `height` are each rejected with an error that
  names the output and the key, and no result is written.

## REQ-CLI-003: `convert`

`light-accretor-cli convert <path>... --out <folder> [--settings <file>]
[--set <key>=<value>]...` processes each source image with each output and
writes the result to `<folder>/<file name without extension>-<output
name>.<extension>`, creating the folder; an output's `pattern`
(REQ-BATCH-002) replaces that file name, and its `folder` is ignored, since
`--out` gives the folder. A path that is a folder adds the
supported files directly inside it, not those in its subfolders, and skips
the others without an error (the MVP's rule for batches). An existing
result is
overwritten without asking: this is a test tool. A source image that fails
(not supported, damaged, an encoder error) is reported with its reason and
the others carry on. For each result it prints the path, size in pixels,
file size, SDR or HDR, transfer function and colour primaries, and the time
taken. _(My call.)_

**Acceptance criteria**

- **AC-CLI-003.1** `convert samples --out <folder> --set format=png` writes
  four PNGs (`android`, `android2`, `fh`, `settings`), none for the files in
  `samples`' subfolders or for `README.md`, prints one line per result, and
  exits with 0.
- **AC-CLI-003.2** With a text file named `bad.jpg` among the sources, the
  other results are written, `bad.jpg` is reported as not supported, and
  the exit code is 1.
- **AC-CLI-003.3** Running the same command twice overwrites the results.

## REQ-CLI-004: `inspect`

`light-accretor-cli inspect <path>...` prints, for each file, what the core
recognises in it: the format and loader, size, bands, bit depth and alpha;
SDR or HDR, the transfer function and colour primaries, and the step of
REQ-FMT-002 they came from; for HDR, the peak brightness and where it came
from (REQ-HDR); for a gain map JPEG, the gain map's size, bands and
headroom; orientation; DPI; and which metadata it has (EXIF, GPS, XMP,
IPTC, ICC, and the PNG chunks `cICP` and `iCCP`). For a file that isn't
supported, it prints the reason. _(My call.)_

**Acceptance criteria**

- **AC-CLI-004.1** `inspect samples` prints, for each sample, the SDR or HDR,
  transfer function, colour primaries and step of AC-FMT-002.1.
- **AC-CLI-004.2** `inspect` on S10 rotated prints orientation 6 and the
  upright size 4080×3072; on S6, 240 DPI; on S8, GPS present.

## REQ-CLI-005: `check`

`light-accretor-cli check [--samples <folder>] --out <folder>` runs the
**test profile** on the samples S1–S14 (from `samples`, by default) and on
the synthetic references of [REQ-FMT](formats.md#how-conversions-are-checked),
and writes into the folder:

- every result;
- `report.md`: for each result, its class and ΔE ITP (max, p99, mean)
  against its reference, the tags read back from the file, and whether it
  passes its limit and its tag check;
- `index.html`: every result shown above its reference, in sections, with
  the report's line under it, for the owner's browser check (MVP exit
  criterion 3). A reference is the source file itself where the browser
  shows it correctly, and otherwise a 16-bit PQ BT.2020 PNG written by the
  check's own code, not by libvips (as in the feasibility check).

The exit code is 1 when any result fails. The automated tests
(`cargo test`) run the same checks with the same code on both runners
(AC-REL-001.4), so `check` is the same thing with files to look at.
_(My call.)_

**The test profile** has outputs for every format and every HDR handling
(MVP exit criterion 2):

| Section | Sources | Outputs |
| --- | --- | --- |
| Formats | S6, S10, S11, S12 `prophoto-sdr.jxl`, S14 | Each format, default settings, primaries kept; lossless AVIF, JPEG XL and WebP |
| Colour primaries | S6, S11, `patches` | PNG and JPEG with sRGB, Display P3 and BT.2020 primaries |
| Repaired HDR PNGs | S1, S2 | HDR PNG with the source's own transfer function |
| Custom primaries | S12 `davinci-wg-pq.jxl`, with S4 beside it | HDR AVIF and JPEG XL (to BT.2020) |
| Transparency | S14 | Each format; JPEG on white and on `#ff0000` |
| Orientation | S10 rotated | Each format, box 1000×1000 |
| Fits | S7, S10 rotated | Box, long edge, percentage, fill with the anchors left, centre and right |
| Resizing HDR | `highlights`, `detail`, S7 | PQ PNG at 0.5 and 0.3, long edge 1000 |
| Gain map resizing | S5, S8 | Gain map JPEG, box 400×400; fill 300×300 with left, centre and right |
| PQ ↔ HLG | S1, S2, S3, S4, S7, S13 | PNG, AVIF and JPEG XL with HLG and with PQ; S13 with a long edge of 2000 |
| Tone mapping | S1, S2, S3, S4, S7, S13, `ramp`, `patches` | SDR PNG, JPEG and WebP, knee 0.75; S3 also with knee 0.5 and 0.95; S13 with a long edge of 2000; `patches` as lossless WebP (lossy WebP's 4:2:0 chroma misses the Lossy limit at the patches' saturated edges) |
| Making gain map JPEGs | S1, S2, S3, S4, S7, S13, `ramp`, `patches`, `highlights` | Gain map JPEG, default settings |
| Gain map JPEG sources | S5, S8 | PQ JPEG XL, HLG AVIF, gain map JPEG at its own size, SDR PNG and JPEG |
| SDR sources, HDR outputs | S10, S14 | The default HDR handling of each format |
| Metadata | S6 with IPTC, S8, S10 rotated, S7 | Each preset in each format; DPI empty and 300 |

**Browser check** (MVP exit criterion 3). The owner opens `index.html` in a
current Chrome on an HDR display (Windows with HDR on) and on an SDR display
(or with HDR off), and checks that:

| Section | Both displays | HDR display only |
| --- | --- | --- |
| Formats | each result looks like its source ("expected look" in the samples README) | – |
| Colour primaries | a result looks like its source, except that colours outside a smaller gamut are flatter (S11, S6 to sRGB; the outer `patches`) | – |
| Repaired HDR PNGs | – | S1's sun and S2's clouds are well above SDR white, while the sources themselves look flat in Chrome |
| Custom primaries | the results look the same as S4 | the sun is well above SDR white, as in S4 |
| Transparency | the icon has a transparent background on the page's checkerboard; the JPEGs are on white and red | – |
| Orientation | every result is landscape and upright | – |
| Fits | each crop shows the part of the picture its anchor names | – |
| Resizing HDR | no dark rings around the highlights | the highlights stay above SDR white |
| Gain map resizing | the base images look like normal SDR pictures | the results look like their sources, and the crops line up with the bright areas |
| PQ ↔ HLG | – | the HLG and PQ results look like their sources ("expected look") |
| Tone mapping | the SDR results look like normal SDR images: midtones as bright as the source, highlights rolled off rather than clipped flat; knee 0.5 is flatter in the highlights than 0.95 | – |
| Making gain map JPEGs | the base images look like the tone-mapped SDR results, not darker | each result looks like its source, highlights well above SDR white, with no halos around small bright spots |
| Gain map JPEG sources | the SDR results look like the source's base image | the PQ, HLG and gain map results look like the source in Chrome |
| SDR sources, HDR outputs | the results look like their sources | nothing is brighter than SDR white |

The metadata section has nothing to look at; its checks are automated.

**Acceptance criteria**

- **AC-CLI-005.1** `check` on the repository's samples passes on the Windows
  and the Linux runner and on the owner's machines, and writes one result
  per row of the test profile, `report.md` and `index.html`.
- **AC-CLI-005.2** A result outside its limit, or with a wrong tag, is marked
  as failed in `report.md` and makes `check` exit with 1 (shown with a
  deliberately wrong reference in the test).
- **AC-CLI-005.3** `index.html` opens from the output folder without a web
  server, and shows each result above its reference with the report's line.
- **AC-CLI-005.4** The owner's browser check passes on Windows (exit
  criterion 3). _(Checked by the owner, not by a test.)_

## REQ-CLI-006: `profile`

`light-accretor-cli profile` manages the profiles of REQ-PROF in the app's
configuration folder (REQ-PROF-004), or in the folder given by
`--profiles <folder>`, which every subcommand takes:

| Command | Does |
| --- | --- |
| `profile list` | lists the profiles by name, with their outputs, and reports the files that can't be read |
| `profile show <name>` | prints the profile as its TOML file holds it, and the problems of invalid outputs |
| `profile save <name> --settings <file>` | creates the profile, or replaces all its outputs, with the outputs of a settings file (REQ-CLI-002) |
| `profile rename <name> <new name>` | renames it |
| `profile duplicate <name>` | duplicates it (REQ-PROF-003) |
| `profile delete <name>` | deletes it, without asking: this is a test tool |

Names are matched ignoring letter case. Editing single outputs is left to
the UI; the core's tests cover it directly. _(My call.)_

**Acceptance criteria**

- **AC-CLI-006.1** `profile save Blog --settings <file>` with the example
  file of REQ-CLI-002, then `profile show blog`, prints a profile named
  `Blog` with the outputs `thumb` and `print` and only the keys the file
  sets.
- **AC-CLI-006.2** `profile duplicate Blog`, then `profile list`, lists
  `Blog` and `Blog copy`; `profile delete "Blog copy"` leaves `Blog`.
- **AC-CLI-006.3** `profile save` with a settings file whose output is
  named `a/b` exits with 2 and creates no profile.

## REQ-CLI-007: `run`

`light-accretor-cli run --profile <name> <path>... [--profiles <folder>]
[--existing overwrite|skip]` runs a profile on a batch (REQ-BATCH): the
paths are added as REQ-BATCH-001 says, the checks of REQ-BATCH-004 run,
and the results are written to the places the outputs' folders and patterns
give. It prints a line per result as it is written, with the progress counts
of REQ-BATCH-005, and the summary of REQ-BATCH-007.

When results already exist and `--existing` isn't given, it lists them and
exits with 1 without writing anything; that is the **Cancel** answer.
Ctrl+C cancels the run as REQ-BATCH-006 says. A second Ctrl+C stops the CLI
at once, with exit code 130 and no summary; the result being written may
leave its `.part` file, as a crash does (REQ-BATCH-005). _(Owner decision,
2026-12-18.)_ The exit code is 0 when every result was written or skipped, 1
when the checks stopped the run or any result failed or wasn't run. A path
that can't be added is reported but doesn't change the exit code. _(My call;
the owner confirmed the exit code on 2026-12-18.)_

**Acceptance criteria**

- **AC-CLI-007.1** `run --profile Web samples/android2.jpg samples/fh.png`,
  with the profile of AC-BATCH-005.1 copied with its samples to a temporary
  folder, writes the four results next to them, prints four result lines
  and a summary of 4 written, and exits with 0.
- **AC-CLI-007.2** Running it again exits with 1, lists the four existing
  results and changes nothing; with `--existing skip` the summary counts 4
  skipped and the exit code is 0; with `--existing overwrite`, 4 written.
- **AC-CLI-007.3** A profile with a collision (AC-BATCH-004.2) exits with 1,
  prints the collision and writes nothing.
