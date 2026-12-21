# MVP

> Status: **Approved** by the owner 2026-12-15; implementation in progress
> (step 2, the core with the CLI, done with core part 3)

This document defines the **minimum viable product (MVP)**: the smallest
release of Light Accretor that delivers the core promise of the
[vision](vision.md) end to end. It decides what is built first. It does not
change the vision: everything left out here is deferred, not dropped.

The [requirements](../requirements/) are the source of truth for
behaviour. This document names the requirement files the MVP needs and the
points each must cover; the [implementation status](#implementation-status)
says which are written. It cites the
[architecture decisions](../architecture/decisions.md) (D-x.y) instead of
repeating them.

Points marked _(My call.)_ were proposed while writing and not explicitly
confirmed by the owner; they can be revisited cheaply. Everything else comes
from the vision, the [project brief](../PROJECT_BRIEF.md), the decisions, or
the owner's answers during the MVP discussion (2026-12-15).

## Purpose

The [libvips feasibility check](../prototype/libvips-feasibility-report.md)
showed that libvips 8.19.0, with the core's own colour code, reads and
writes every supported format correctly, in SDR and HDR, and settled how
the core resizes, tone-maps, makes gain maps and handles metadata (D-1 to
D-3). It's a spike with a command line; there is no product yet.

The MVP turns it into an app that both kinds of user can install and use
for real work, and proves that:

- HDR survives resizing and conversion, and every result is tagged so that
  browsers show it as intended (vision goals 1 and 5);
- every conversion between HDR and SDR the vision lists works (goal 2);
- a saved profile turns a batch into all its results in one step (goal 3);
- the preview shows the source and the result correctly on SDR and HDR
  displays (goal 4);
- Windows and Linux get the same app, from real packages (goal 6).

## Target users

Both users from the [vision](vision.md#users): the HDR photographer and the
HDR gamer. They need the same features; the gamer mostly uses the defaults,
the photographer the settings. _(My call: no separate MVP for one of
them.)_

Consequences:

- Windows 11 and Linux on Wayland with `wp_color_management_v1`, checked on
  KDE Plasma (6.3 or later). Other compositors may work; X11 and macOS are
  not supported (vision, "not now").
- English UI only. Strings still go through `qsTr`. _(My call.)_
- x86-64 only. _(My call.)_
- The CLI stays a test tool, not a shipped product (vision, "not now").

## Goal of the MVP

> "I install Light Accretor on Windows or Linux, set up a profile with a
> thumbnail, a full-size HDR image and an SDR copy, drop a folder of HDR
> photos or screenshots on it, check one in the preview, and run it: every
> result is written with HDR intact where the format allows, tone-mapped
> where it doesn't, and looks right in the browser."

### Exit criteria

1. Every in-scope item below works from the **installed packages**: the NSIS
   installer and the MSIX package on Windows 11, the AppImage and the
   Flatpak on Fedora with KDE Plasma (Wayland). _(My call.)_
2. A test profile with outputs for every format and HDR handling, run on the
   [samples](../../samples/README.md) S1–S14, writes results that pass the
   core's automated checks: colour within the ΔE ITP limits of the
   feasibility check against the reference, and the tags each format needs
   (D-2.8, D-3). _(My call.)_
3. The owner opens those results in a current browser on an HDR display and
   an SDR display and they look as the sample's "expected look" says.
   _(My call.)_
4. The owner compares the preview with the same results in Chrome on
   Windows and in mpv on Linux, on an HDR and an SDR display, and they
   match. (mpv on Linux: owner decision, 2026-12-21, D-4.10.)
5. A release is cut with the release tool, as in Kinoteka, and the PR checks
   pass on `master`. _(My call.)_

## Vision goals in the MVP

| Vision goal | In the MVP | Limited | Deferred |
| --- | --- | --- | --- |
| 1. HDR survives resizing and conversion | Linear-light resizing (D-2.4), HDR results tagged with CICP (D-2.8) | One kernel, mitchell | Kernel choice |
| 2. Every conversion between HDR and SDR | Tone mapping, PQ/HLG → gain map JPEG, gain map JPEG → PQ/HLG, PQ ↔ HLG | Gain map JPEG → PQ/HLG at the file's full boost only (D-2.7) | Headroom setting; SDR → HDR (inverse tone mapping) |
| 3. Profiles | Profiles and outputs: create, edit, duplicate, delete, run | – | Import/export, built-in example profiles |
| 4. Preview on SDR and HDR displays | Source and result, correct on both kinds of display, both platforms | Fit to window only | Zoom, pan, headroom simulation |
| 5. Files that follow the specifications | All five formats, read and written; DaVinci Resolve HDR PNGs repaired | Other non-compliant HDR PNGs only where the same repair covers them | HDR JPEG XL with custom primaries (D-2.8) |
| 6. The same app on both platforms | Same UI, profiles and results; four packages | – | macOS, X11, ARM |

## In scope

Each area below names its requirement file, linked once it is written, and
lists the points that file must cover. Writing that file is the first task
of the area's step in the [order of work](#order-of-work); its IDs follow
the pattern REQ-<AREA>-NNN / AC-<AREA>-NNN.N, as in Kinoteka. The
requirements folder gets its `README.md`, listing the files and their IDs,
with the first file. All points listed here are in the MVP in full unless
marked _limited_.

### 1. Formats and colour ([REQ-FMT](../requirements/formats.md))

**Reading.**

- All five supported formats, SDR and HDR, through libvips (D-1.1, D-1.2).
- The colour encoding of a source image is recognised in the order of D-2.3,
  including the `cicp` tag in the ICC profile of non-compliant HDR PNGs and
  custom primaries in JPEG XL (the core's own maths, D-1.4).
- **Non-compliant HDR PNGs** from DaVinci Resolve (samples S1, S2) are read
  as HDR and written as compliant results. _Limited:_ files from other
  applications that the HDR PNG prototype (brief §5, step 3) finds are in
  the MVP when the same repair covers them; any other repair is deferred.
- HEIF and other files that aren't in a supported format are reported as
  not supported, with the reason, and skipped (vision non-goals).
  _(My call.)_
- Orientation is applied on loading (D-3.1).

**Writing.**

- All five supported formats, each following its specification, with the
  colour metadata of D-2.8 and the libvips workarounds of D-1.5.
- Transparency is kept in PNG, AVIF, JPEG XL and WebP. A JPEG output
  flattens it onto the output's background colour (D-3.4); the default is
  white. _(My call for the default.)_

**Colour primaries** (per output):

- **Keep** the source's primaries (the default), or convert to **sRGB**,
  **Display P3** or **BT.2020**.
- Adobe RGB and custom primaries are only ever kept (in an ICC profile,
  brief §2), never chosen as a target.
- HDR results can only use Display P3 or BT.2020 (CICP has no code for
  others), so an HDR result of a source with other primaries is converted
  to BT.2020. This covers HDR JPEG XL with custom primaries, which libvips
  can't write (D-2.8). _(My call.)_
- A gain map JPEG's base image is always Display P3 (D-2.6); the setting
  doesn't apply to it.
- Colours outside the target's gamut are clipped (D-2.5).

**Encoding settings** (per output, per format):

- **Quality** for lossy encoding (JPEG, AVIF, JPEG XL, WebP, and the base
  image and gain map of a gain map JPEG).
- **Lossless** switch for AVIF, JPEG XL and WebP. PNG is always lossless.
- **Bit depth** where the format and D-1.5/D-2.8 allow a choice:
  - AVIF: 10 or 12 bit for HDR; 8, 10 or 12 bit for SDR.
  - PNG: 8 or 16 bit for SDR; always 16 bit for HDR.
  - JPEG XL: 8 or 16 bit for SDR; always 16 bit for HDR (LV-1).
  - JPEG and WebP: 8 bit only.
- **Encoder effort / speed** for AVIF, JPEG XL, WebP and PNG compression.
- Defaults, ranges and how each setting maps to the encoder are for
  REQ-FMT.

### 2. HDR conversions ([REQ-HDR](../requirements/hdr.md))

**HDR handling** is an output setting. Which choices it offers depends on
the output's format:

| Output format | Choices for an HDR source | Default |
| --- | --- | --- |
| PNG, AVIF, JPEG XL | **HDR** with HLG or PQ; **SDR** (tone mapping) | HDR, HLG (vision goal 2) |
| JPEG | **Gain map JPEG**; **SDR** (tone mapping) | Gain map JPEG _(My call.)_ |
| WebP | SDR only (tone mapping) | – |

- **Working colour space and reference levels:** D-2.1, D-2.2.
- **PQ ↔ HLG:** an HDR source in one transfer function can be written in
  the other. HLG results clip above 1000 nits (D-2.2).
- **Tone mapping** (HDR → SDR): the core's knee curve, with the source's
  peak found as in D-2.5. The knee (0.75 × SDR white by default) is an
  output setting.
- **PQ/HLG → gain map JPEG:** the core makes the base image and a 3-band
  gain map and libvips packages them (D-2.6). The base image is
  tone-mapped with the output's knee. The gain map's resolution and
  filtering are settled in REQ-HDR (still open in D-2.6).
- **Gain map JPEG → PQ/HLG:** at the file's full boost (D-2.7). _Limited:_
  no headroom setting.
- **Gain map JPEG → gain map JPEG** (resizing or re-encoding): the gain map
  is resized with the image (D-1.4, `thumbnail_image`), not made again.
  _(My call.)_
- **Gain map JPEG → SDR:** the result is the file's own **base image**,
  resized; it isn't tone-mapped from the HDR rendition. (Owner decision,
  2026-12-15.)
- **SDR source, HDR output:** the result stays SDR, in the output's format.
  There is no inverse tone mapping. (Owner decision, 2026-12-15.)
- The `clli-*` fields of a result are removed or recomputed when its
  brightness changed (D-2.8).

### 3. Sizing ([REQ-SIZE](../requirements/sizing.md))

- **Fits** (per output, glossary "Fit"):
  - **Fit inside a box** W×H. Leaving one side empty limits only the other.
    _(My call.)_
  - **Long edge** N pixels.
  - **Percentage.**
  - **Fill an exact size** W×H **and crop**, with the crop anchored at the
    **centre or one of the eight edges and corners**. (Owner decision,
    2026-12-15.)
  - No size at all: the result keeps the source's size (format conversion
    only). _(My call.)_
- **Never enlarges.** An image smaller than the target keeps its size; one
  smaller than a "fill" target is left unchanged, not cropped to the
  target's shape (D-2.4).
- Resizing happens in linear light on the scRGB image after `autorot`, with
  **mitchell** (D-2.4). _Limited:_ there is no kernel setting.
- Gain map JPEG sources are resized with `thumbnail_image`, so the gain map
  follows the image (D-1.4).

### 4. Metadata ([REQ-META](../requirements/metadata.md))

- **Metadata** is an output setting with three presets (owner decision,
  2026-12-15):
  - **Keep all**;
  - **Keep all but GPS** (D-3.2);
  - **Remove all**, except what the result needs: its colour metadata
    (D-2.8) and its DPI.
- **DPI** is an output setting; empty means "keep the source's". It is
  written even with "Remove all", by cutting EXIF down to the resolution
  where the format needs it (D-3.2, LV-22).
- The embedded EXIF thumbnail is always dropped, since it no longer matches
  the result. _(My call.)_
- Format limits stay as D-3.2 lists them (IPTC only in JPEG).
- Results are upright with orientation 1 (D-3.1).
- Gain map JPEG results keep their XMP (D-3.3).

### 5. Profiles ([REQ-PROF](../requirements/profiles.md))

- A **profile** is a named, saved set of **outputs** (vision goal 3). Each
  output has a name, and the settings from areas 1–4 plus naming (area 6).
- The user can create, rename, edit, **duplicate** and delete profiles,
  and add, edit, duplicate, reorder and remove outputs. (Owner decision for
  duplicate, 2026-12-15; _my call_ for reordering.)
- Changes are saved as they are made; there is no separate "save" step.
  _(My call.)_
- Profiles are stored in the platform's per-user configuration folder for
  the app, in a format the builder chooses, and survive restarts and
  upgrades. _(My call.)_
- On first start there are no profiles; the main window leads the user to
  create one. _(My call.)_
- There are no special kinds of profile (vision goal 3).

### 6. Batches and results ([REQ-BATCH](../requirements/batches.md))

**Adding source images.**

- Files and folders, from a file dialog or by drag and drop. A folder adds
  the supported files directly inside it, not in its subfolders.
  _(My call.)_
- Duplicates are ignored; images can be removed from the batch.
  _(My call.)_

**Naming and folders** (per output):

- A **file name pattern** with tokens, at least `{name}` (the source's file
  name without extension), `{output}` (the output's name), `{width}` and
  `{height}` (the result's size). The extension comes from the format.
- A **folder**: relative to the source image's folder (for example
  `web/thumbs`), or an absolute folder. Missing folders are created.
- Two results that would get the same path in one run are an error shown
  before the run starts. _(My call.)_

**Running.**

- Running a profile on the batch writes every output for every source image
  (vision goal 3), one image at a time with all threads (D-1.7).
- **Existing files:** before the run, if any result already exists, the
  user confirms: overwrite them, skip them, or cancel (brief §6, owner
  decision for confirming; _my call_ for the three choices).
- Progress shows the current image and the overall count.
- **Cancel** stops after the current result. A result is written to a
  temporary file and renamed when complete, so no partial files are left.
  _(My call.)_
- A source image that fails is reported with the reason and the batch
  carries on. At the end a summary lists the results written, skipped and
  failed. _(My call.)_
- Source images are never changed (glossary "Source image").

### 7. Preview ([REQ-PREV](../requirements/preview.md))

- The preview shows the selected **source image** and its **result** for the
  selected output, both visible at once. The layout is decided when the UI
  work starts (vision, open questions).
- The result is computed on demand by the same core code that writes it,
  without writing a file. _(My call.)_
- Correct colours and brightness on SDR and HDR displays, on Windows 11 and
  on Linux (Wayland, KDE Plasma), on its own native surface (glossary
  "Preview"; brief §3). The platform approach is chosen by the rendering
  prototypes (brief §5, step 2).
- The **SDR white level** and the display's peak are read from the system,
  never hard-coded (brief §3).
- Gain map JPEGs are shown at the display's headroom, with the core's own
  gain map code (D-2.7).
- _Limited:_ **fit to window only**. No zoom, no pan, no headroom
  simulation. (Owner decision, 2026-12-15.)
- Next to each image: its format, size, SDR or HDR, transfer function and
  colour primaries; for the result also its file size. _(My call.)_
- HDR brighter than the display can show is left to the display and the
  compositor; the preview does no tone mapping to the display's peak of its
  own. _(My call.)_

### 8. Main window ([REQ-UI](../requirements/main-window.md))

- Qt Quick Controls in the platform style (FluentWinUI3 on Windows,
  `org.kde.desktop` on KDE), as in Kinoteka (brief §4).
- The window holds the batch, the profiles and their outputs, the preview,
  and the run controls with progress. Its layout is decided at the start of
  this step (vision, open questions).
- Popups and menus that overlap the preview are their own windows
  (`Popup.Window`), because Qt can't draw over the native surface (brief
  §3).
- **Help → About Light Accretor**: the app version and the libvips version.
  _(My call.)_
- Window size and position, the selected profile and the last used folders
  are remembered. _(My call.)_

### 9. Packages ([REQ-PKG](../requirements/packages.md))

Four packages, as Kinoteka ships (owner decision, 2026-12-15), all built by
CI (area 10), x86-64 only:

- **Windows, NSIS installer**: unsigned, per-machine, bundling Qt, the MSVC
  runtime and the official libvips build pinned by SHA-256, keeping its
  JPEG XL module folder (D-1.2).
- **Windows, MSIX**: unsigned, for manual upload to the Microsoft Store,
  which signs it. Needs the owner's Partner Center reservation of the name.
- **Linux, AppImage** and **Linux, Flatpak** (a `.flatpak` bundle on the
  GitHub release): both bundle Qt and libvips with its codec libraries,
  built from pinned sources (D-1.2, libheif with AV1 only).
  - The Flatpak needs read access to source images and write access to the
    result folders, which may be next to them, so it gets access to the
    user's files, not only portals. _(My call.)_
  - Flathub publishing is out of scope.
- The app ID is **`org.hexmode.LightAccretor`**, fixed before the first
  release. _(My call, following Kinoteka's `org.hexmode.Kinoteka`.)_
- Each package carries the version from `Cargo.toml`.

### 10. CI and releases ([REQ-REL](../requirements/releases.md))

The same flow as Kinoteka's REQ-REL: _(My call.)_

- **PR checks** on a Windows and a Linux runner: `cargo fmt --check`,
  `cargo clippy --all-targets -- -D warnings`, `cargo test` (including the
  core's conversion tests on the samples, built on the spike's reference
  images and ΔE ITP comparison), and the version check.
- **Release tool** (prepare a release pull request), **tagging on merge**,
  and the **release build** that attaches the four packages to a GitHub
  release.
- The README describes installing each package and how to cut a release.

## Out of scope (deferred)

| Item | Where it comes from |
| --- | --- |
| HEIF (HEIC) input and output | Vision, non-goals |
| Enlarging images; image editing | Vision, non-goals |
| macOS, X11, ARM builds | Vision, "not now"; MVP discussion |
| Shipping the CLI as a product | Vision, "not now" |
| Preview zoom, pan and headroom simulation | MVP discussion (owner) |
| Headroom setting for gain map JPEG → PQ/HLG | MVP discussion (owner); D-2.7 |
| Choosing a resizing kernel | MVP discussion (owner); D-2.4 |
| Attention-based (smart) crop | MVP discussion (owner) |
| Per-kind or per-tag metadata choices | MVP discussion (owner) |
| Profile import/export, built-in example profiles | MVP discussion (owner) |
| Adobe RGB as a target for colour primaries | MVP discussion (owner) |
| HDR JPEG XL with custom primaries | D-2.8 (LV-5) |
| Inverse tone mapping (SDR → HDR) | MVP discussion (owner) |
| Gamut mapping | D-2.5 |
| Repairing non-compliant HDR PNGs beyond the Resolve repair | MVP discussion |
| Subfolders when adding a folder | MVP discussion |
| Translations, code signing, Store and Flathub automation | MVP discussion |

## Order of work

Each step starts by writing its area's requirement file; the owner reviews
it before that area is built. Steps 1–4 follow the brief's work order (§5).
_(My call for the split.)_

1. **PR checks** on both runners, with libvips fetched (Windows) or built
   from the pinned sources (Linux), which the packages reuse later, and the
   version check they run (REQ-REL-001 to REQ-REL-005).
2. **Core with the CLI:** areas 1–4 (formats and colour, HDR conversions,
   sizing, metadata), starting from the spike's colour code and its
   reference tests (decisions, "Consequences for the architecture").
   Delivers: exit criteria 2 and 3 from the CLI.
3. **Rendering prototypes** for the preview on Windows and Linux (brief §5,
   step 2), and the **HDR PNG prototype** (step 3).
4. **Profiles and batches** in the core (areas 5, 6), driven from the CLI.
5. **Main window and preview** (areas 7, 8). Delivers: the whole MVP in
   development builds; the owner checks the preview on both platforms.
6. **Packages** (area 9) and the release build.
7. **Release tool**: preparing and tagging a release (rest of area 10;
   the version check moved to step 1).
8. **Exit check** on the four installed packages.

## Implementation status

| Area | Status | Notes |
| --- | --- | --- |
| 1. Formats and colour | In progress | Core part 1 done: the core reads every supported format, recognises and decodes its colour, and writes every format with its tags, the colour primaries setting, transparency and the encoding settings (REQ-FMT-001 to 009), checked by `tests/formats.rs` and the CLI's `check`. Core part 2a: SDR results of HDR sources are tone-mapped (AC-FMT-005.6). Core part 2b: gain map JPEG sources are read and convert to every result. Workarounds in D-1.5. The CLI ([REQ-CLI](../requirements/cli.md)) has `inspect`, `convert` and `check`, with this part's sections of the test profile |
| 2. HDR conversions | In progress | Core part 2a done: the HDR handling setting, PQ ↔ HLG, HDR PNG, AVIF and JPEG XL results with their own light levels (`clli`, the JPEG XL intensity target, read back with the core's own header reader), and tone mapping with the knee curve and the source's peak (REQ-HDR-001 to 003), checked by `tests/hdr/` and the `check` sections **PQ ↔ HLG**, **Tone mapping** and **SDR sources, HDR outputs**; `inspect` prints the peak and where it came from. Core part 2b done: gain map JPEGs made from HDR sources (a tone-mapped Display P3 base image and a full-resolution 3-band gain map), and gain map JPEG sources converted to PQ and HLG with the core's own gain map application at full boost, to SDR as their base image, and to gain map JPEGs keeping their own gain map (REQ-HDR-004 to 007), checked by `tests/hdr/` and the `check` sections **Making gain map JPEGs** and **Gain map JPEG sources**; `inspect` prints the gain map's size, bands and headroom. The owner's browser check of the gain map sections passed. Not in the MVP: a headroom setting |
| 3. Sizing | In progress | Core part 1 done: fits, crop anchors, resizing in linear light with premultiplied alpha (REQ-SIZE-001 to 005), checked by `tests/sizing.rs`. Core part 2b done: gain map JPEGs resized and cropped with their gain maps by `thumbnail_image` (REQ-SIZE-006), checked by `tests/sizing.rs` and the `check` section **Gain map resizing** |
| 4. Metadata | In progress | Core part 3 done: the **metadata** presets (Keep all, Keep all but GPS, Remove all) in every format, with IPTC in JPEG only and the Photoshop block cut down to IPTC; no EXIF or Photoshop thumbnails, no stale gain map, container or HDR descriptions in XMP, EXIF `ColorSpace` from the result's primaries; every result upright; the **DPI** setting and the source's DPI read from `pHYs`, EXIF or JFIF in every format; XMP kept in gain map JPEGs and read from gain map JPEG sources (REQ-META-001 to 008), with the core's own XMP editor and EXIF, Photoshop and JPEG segment readers. Checked by `tests/metadata.rs` and the `check` section **Metadata**; `inspect` prints the DPI the core reads. Owner decisions on 2026-12-16 and 17 adapted REQ-META-004, 006 and 008 to what libvips and libultrahdr write. The owner's check of the metadata results passed (2026-12-17). The settings reach the UI with profiles (steps 4 and 5) |
| 5. Profiles | In progress | The core and the CLI done ([Profiles](../plans/2026-12-17-profiles.md)): profiles with their outputs created, changed, duplicated and deleted, each output keeping only the settings the user set, every problem of a profile listed (REQ-PROF-001 to 005); profiles saved as they change to TOML files in the per-user configuration folder, with files that can't be read reported and left alone; output names and file name patterns checked by their rules (AC-BATCH-002.3). The CLI's `profile` lists, shows, saves, renames, duplicates and deletes profiles (REQ-CLI-006). Checked by `tests/profiles.rs`, `tests/cli.rs` and the unit tests of `src/profile/model.rs` and `src/settings.rs`. Running a profile on a batch (AC-PROF-001.1) done with Batches. The UI with step 5 |
| 6. Batches and results | In progress | The core and the CLI done ([Batches](../plans/2026-12-17-batches.md)): source images added as files or folders, in natural order, with duplicates ignored and unsupported files skipped or reported; results named by the output's pattern and placed in its folder; the checks before a run (empty batch, invalid outputs, results that would collide or overwrite a source image, results that already exist) find every problem before anything is written; the run writes every output for every source image with progress, can be cancelled, carries on past failures and ends with a summary (REQ-BATCH-001 to 007). The CLI's `run` runs a saved profile on a batch, Ctrl+C cancels it, and `convert` honours the output's pattern and adds folders as batches do (REQ-CLI-007, REQ-CLI-001, REQ-CLI-003). Checked by `tests/batches.rs`, `tests/cli.rs` and the unit tests of `src/batch/naming.rs`; the checks on 1500 results took 0.69 s (AC-BATCH-004.6). The UI with step 5 |
| 7. Preview | Not started | The Windows prototype is done ([report](../prototype/preview-windows-report.md), D-4). The Linux prototype matches mpv with HDR on ([report](../prototype/preview-linux-report.md)); some of the owner's checks are open, HDR off among them. Waits for them and for the HDR PNG prototype |
| 8. Main window | Not started | |
| 9. Packages | Not started | |
| 10. CI and releases | In progress | [REQ-REL](../requirements/releases.md) written. Done: PR checks on Windows and Linux (`checks.yml`) with the title check, fmt, Clippy, tests, the libvips smoke test, the version check and the pin check; libvips pinned in `third_party/libvips.toml`, fetched on Windows, built from source and cached on Linux (REQ-REL-001 to REQ-REL-005). The conversion tests (AC-REL-001.4) run with `cargo test` since core part 1 (`tests/formats.rs`, `tests/sizing.rs`, `tests/hdr/`, `tests/cli.rs`, which runs the CLI's `check`). Not started: release build, release tool, tagging (REQ-REL-006 to REQ-REL-008) |

### Keeping it up to date

Update this section in the same change that implements any part of the MVP.

## Risks

- **The preview depends on how each compositor treats HDR surfaces.** The
  platform paths are settled by the prototypes (D-4): Windows checked
  against Chrome on 2026-12-18, Linux against mpv with HDR on on 2026-12-21.
  On Linux, KWin 6.8 clamps an image that doesn't declare its peak, which
  also breaks HDR in Chrome 157 there; other KWin versions weren't tried,
  and the preview with HDR off on Linux isn't checked yet. _Handling:_ the
  preview declares each image's peak (D-4.8); the owner's open checks come
  before REQ-PREV.
- **Bundling libvips and its codecs on Linux.** Building libvips, libjxl,
  libheif with aom and libultrahdr from pinned sources for the AppImage, the
  Flatpak and CI is the largest piece of new build work (D-1.2). _Handling:_
  done in step 1: `scripts/build-linux-deps.sh` builds every library from
  `third_party/libvips.toml`, and the pin check keeps the Linux versions
  equal to the Windows build's (REQ-REL-002, REQ-REL-003).
- **libvips workarounds** (D-1.5) may change meaning when upstream fixes the
  LV issues. _Handling:_ libvips is pinned; the conversion tests on the
  samples run on every pull request, so an upgrade that breaks a workaround
  fails the checks.
- **Memory on large batches.** 1.2–1.6 GB per 36 MP image (D-1.7), more on
  Linux. _Handling:_ one image at a time; the malloc arena limit is measured
  again in the core.
- **MSIX file-system virtualisation and Flatpak file access** change where
  profiles are stored and which folders results can be written to.
  _Handling:_ Kinoteka's MSIX findings apply; the Flatpak's file access is
  settled in REQ-PKG.
- **Gain map quality.** The spike's half-resolution map lost a third of the
  peak. _Handling:_ settled with a measured check in REQ-HDR: the gain map
  is made at full resolution (REQ-HDR-004).

## Open questions

- **UI layout** of the batch, profiles and preview: decided at the start of
  step 5 (vision, open questions).
- The pinned codec versions for the Linux build and the packages (brief
  §7) are settled by REQ-REL-002: the Windows build's versions.
- The gain map's resolution and filtering (D-2.6; brief §7) is settled by
  REQ-HDR-004: full resolution, no filtering (owner decision, 2026-12-15).
- The brief's other open questions are settled by this document: kernels
  (mitchell only), the gain map JPEG headroom setting (deferred), HDR JPEG XL
  with custom primaries (converted to BT.2020, area 1), and the packaging
  formats (area 9).
