# HDR PNG prototype

> Status: **In progress** (tasks 1 of 4)
> Roadmap: [MVP roadmap](2026-12-16-mvp-roadmap.md). Can start at once,
> beside the Windows preview prototype.

**Goal:** Find out which applications besides DaVinci Resolve write
**non-compliant HDR PNGs**, what they get wrong, and whether the core's
Resolve repair (the `cicp` tag of the ICC profile, D-2.3 step 2) already
reads them right. Files the same repair covers are in the MVP; any other
repair is deferred ([MVP area 1](../product/mvp.md#1-formats-and-colour-req-fmt),
_limited_). **Pull request:** "HDR PNGs from more applications are checked"

**Spec:** none: a prototype ([specs.md](../process/specs.md#prototypes)),
started by the owner's approval of this plan; brief §5, step 3. It may lead
to a change to REQ-FMT-002 or D-2.3, which the owner approves separately.

**Approach:**

- The core already reads, recognises and converts PNGs; the CLI's
  `inspect` prints what it recognised and `check` builds the browser page.
  The prototype adds only what they don't show: every chunk of a PNG and
  the tags of its ICC profile.
- A small crate, `spikes/png-chunks/`, with no dependency but the core (by
  path, for `colour::icc`).
- Samples go in `samples/`, as S15 onwards, with the owner's rows in
  `samples/README.md`, like S1–S14.

## Questions

- **P1 Which applications.** Candidates: Photoshop, Lightroom (if it
  exports HDR PNG), Krita, GIMP 3, Affinity Photo 2, Steam and the NVIDIA
  app (HDR game screenshots), Special K, ffmpeg, ImageMagick, and Windows'
  own screenshot tools. The owner gathers what is installed or easy to get.
- **P2 What each file carries:** `cICP`, `iCCP` (version, transfer curves,
  a `cicp` tag), `sRGB`, `gAMA` and `cHRM`, `cLLI`, `mDCv`, bit depth; and
  which of them disagree.
- **P3 How it is read today:** what the core recognises (`inspect`), what
  it writes (`convert` to an HDR PNG and an SDR JPEG), and how Chrome and
  Firefox show the source and the result.
- **P4 For each non-compliant kind:** is the Resolve repair enough? If not,
  what would repair it, and is that in the MVP (owner's call)?

## Tasks

### Task 1: Samples

- **Covers:** P1
- **Files:** the owner adds files to `samples/` and rows to
  `samples/README.md`
- **Depends on:** none
- **Model:** the owner
- **Done when:** each candidate application has a sample, or a note on why
  not (not available, no HDR PNG export).

### Task 2: The chunk inspector

- **Covers:** P2
- **Files:** owns `spikes/png-chunks/`
- **Depends on:** none (runs beside Task 1)
- **Model:** sonnet
- **Done when:** `png-chunks <file>…` prints each file's chunks with their
  decoded values, and for `iCCP` the profile's version, colour space,
  transfer curves (named or sampled) and `cicp` tag; S1, S2 and S7 print as
  `samples/README.md` describes them.

### Task 3: Reading and showing each sample

- **Covers:** P2, P3
- **Files:** owns the report's tables
- **Depends on:** Tasks 1 and 2
- **Model:** sonnet
- **Done when:** each new sample has a row: what it carries, what the core
  recognised, and the results it writes; and the `check` page for them is
  built for the owner.

### Task 4: The owner's check and the verdict

- **Covers:** P3, P4
- **Files:** owns the report's conclusions
- **Depends on:** Task 3
- **Model:** the orchestrator, with the owner
- **Done when:** the owner has compared each source and its results in the
  browser on the HDR display, and each non-compliant kind has a verdict.

## Waves

| Wave | Tasks | Notes |
| --- | --- | --- |
| 1 | 1, 2 | parallel: the owner and a subagent |
| 2 | 3, then 4 | 4 needs the owner |

## Checked another way

The owner's browser check (Task 4), as for exit criterion 3: Chrome and
Firefox on the HDR display, each sample against its "expected look".

## Wrap-up

- `docs/prototype/hdr-png-report.md`: the samples, what each gets wrong,
  and the verdicts.
- Repairs the Resolve repair doesn't cover: a proposed change to
  REQ-FMT-002 and D-2.3 for the owner, or a row in the MVP's out-of-scope
  table.
- Problems in libvips or libpng: `docs/prototype/libvips-issues.md`.
- Brief §2's paragraph on non-compliant HDR PNGs updated; the roadmap row
  set to **Done**.

## Notes

### Wave 1, Task 2, 2026-12-20: done (Task 1, the owner's samples, still to do)

- **The inspector:** `cd spikes/png-chunks && cargo run -q -- <file>…` prints
  each file's chunks in file order, flags (bad CRC, duplicates, colour
  chunks after `IDAT`, truncation, wrong case) and the claims that disagree.
  Its only dependency is the core; the inflated `iCCP` profile comes from
  `check::tags::read`. On Windows libvips' `bin` folder must be on `PATH`.
- **Chunk names:** the PNG specification's are `cLLI` and `mDCV`. `cLLi` and
  `mDCv` (as in P2) are the names of earlier drafts: the inspector decodes
  them and flags the case.
- **S1, S2, S7 and S14** print as `samples/README.md` describes them. Beyond
  it:
  - S1's ICC curves are PQ tables (1.0 = 10 000 nits).
  - S2's are scene-linear HLG tables scaled by 0.01199, so a reader that
    ignores the `cicp` tag would probably show it very dark (not tried).
  - S7 has no curves but lookup tables (`A2B0`, `B2A0`), and a `gAMA` chunk
    of 1.0, which disagrees with its `cICP` (PQ). `cICP` takes precedence,
    so this matters only to readers that don't know it.
- **Not seen in a real file yet:** `mDCV` and `sRGB` were checked on a
  synthetic PNG only.
- **Task 1 so far:** S15 (ffmpeg) and S16 (ImageMagick), made from S3 and
  S4 at the owner's request. ffmpeg's is compliant. ImageMagick's isn't: it
  has no `cICP`, only the source's ICC profile with its `cicp` tag, and a
  `cHRM` with sRGB's primaries; `inspect` reads it as PQ, BT.2020 by step 2
  of D-2.3, the Resolve repair. The owner gathers the other applications.
- **Next:** the rest of Task 1; then wave 2, Task 3, in a fresh session.
