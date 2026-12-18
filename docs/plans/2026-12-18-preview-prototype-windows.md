# Preview prototype, Windows

> Status: **Approved** (owner, 2026-12-18)
> Roadmap: [MVP roadmap](2026-12-16-mvp-roadmap.md). Can start at once: it
> needs only the core, which is merged.

**Goal:** Find out how the **preview** draws on Windows 11, before REQ-PREV
is written: a Qt Quick window with a source image and its result side by
side, each on its own native surface, with correct colours and brightness
on an SDR and an HDR display. The answers go into a report and decisions
(D-4.x); the code stays in `spikes/preview/` for the Linux prototype and,
through a later plan, the main window. **Pull request:** "The preview is
prototyped on Windows"

**Spec:** none: this is a prototype ([specs.md](../process/specs.md#prototypes)),
started by the owner's approval of this plan. No tests first and no review
of the spike's code. It settles the Windows **[verify]** items and
assumptions of the [brief](../PROJECT_BRIEF.md#windows-11), §3, and answers
the questions below for [MVP area 7](../product/mvp.md#7-preview-req-prev).

**Approach:**

- One crate, `spikes/preview/`, outside the workspace like
  `spikes/libvips-check`, with the platform code behind `cfg(windows)` and
  `cfg(target_os = "linux")` (as Kinoteka does), so that the
  [Linux prototype](2026-12-18-preview-prototype-linux.md) adds to it.
- It depends on the core by path (`light-accretor = { path = "../.." }`):
  `Source::open`, the working image (scRGB, 1.0 = SDR white = 203 nits,
  D-2.1), `process_output` for the result, and `hdr::gainmap` for gain map
  JPEGs at the display's headroom (D-2.7). A result is written to a
  temporary folder and read back; computing it in memory is a question for
  REQ-PREV, not for this prototype.
- Qt 6.11 with CXX-Qt, the FluentWinUI3 style, `scripts/dev-env.ps1` and
  the `QQuickStyle` helper as in Kinoteka (its Windows prototype report,
  problems 3 and 4).
- **The core resizes, the GPU copies.** Each preview area gets the image
  resized by the core to the area's size in device pixels (mitchell, in
  linear light, D-2.4), so the GPU draws it 1:1 and never filters. A new
  size is computed after the layout settles; until then the old image is
  stretched. _(My call.)_

## Questions

- **W1 Surface.** A child HWND with its own flip-model DXGI swapchain
  (start here: Kinoteka proved a child HWND under Qt Quick), or a
  DirectComposition visual. It must follow the layout during a live resize
  without visible lag or tearing, and not flicker when Qt repaints.
- **W2 Pixel format.** `R16G16B16A16_FLOAT` with
  `DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709` (scRGB, the brief's choice), or
  `R10G10B10A2` with HDR10 if FP16 fails somewhere.
- **W3 Display values.** Where the SDR white level and the display's peak
  come from: `DisplayConfigGetDeviceInfo` (SDR white level),
  `IDXGIOutput6::GetDesc1` (peak), or `AdvancedColorInfo`. How the preview
  learns that they changed: the SDR brightness slider, HDR on or off, the
  window moved to another display.
- **W4 Brightness.** Working value × SDR white / 80 nits gives the scRGB
  value. Above the display's peak is left to the display (MVP area 7).
  Does the preview match Chrome on the same files (S1–S8, S13)?
- **W5 SDR display.** With HDR off, does the FP16 swapchain show Display
  P3 and BT.2020 sources (S6, S11, S12) right, with and without Windows
  11's automatic colour management? If not, what must the preview do?
- **W6 Gain map JPEGs** (S5, S8) at the display's headroom (peak / SDR
  white) with the core's gain map code: do they match Chrome's?
- **W7 Around the surface.** Popups and menus over it (`Popup.Window`),
  fractional scaling (150 %: is the image still 1:1?), shutting down before
  the HWND goes away (Kinoteka, problem 5).
- **W8 Cost.** Time and memory from choosing a file to both images shown,
  and after a resize, for S13 (36 MP). Measured, no limit yet: REQ-PREV
  sets one from the numbers.

## Tasks

### Task 1: The window and the images

- **Covers:** the base for W1–W8
- **Files:** owns `spikes/preview/` (`Cargo.toml`, `build.rs`, `src/main.rs`,
  `src/images.rs`, `qml/`, `scripts/run.ps1`); reads Kinoteka's build set-up
- **Depends on:** none
- **Model:** sonnet
- **Done when:** the window opens a file (dialog and command line), picks
  an output of a saved profile (the core's store), shows the source's and
  the result's format, size, SDR or HDR, transfer function and primaries
  (MVP area 7), and hands each preview area a working image resized to its
  device-pixel size. The areas are empty QML items for now.

### Task 2: The native surface

- **Covers:** W1, W2, W7
- **Files:** owns `spikes/preview/src/windows/surface.rs`; changes
  `src/main.rs` only to create it
- **Depends on:** Task 1
- **Model:** opus
- **Done when:** both areas show their image on a child HWND with an FP16
  scRGB swapchain (SDR white fixed at 80 nits for now), following the
  layout during live resizes, with a popup menu over it; or the notes say
  why a DirectComposition visual or HDR10 was needed.

### Task 3: Brightness and gain maps

- **Covers:** W3, W4, W6
- **Files:** owns `spikes/preview/src/windows/display.rs`,
  `src/brightness.rs` (shared with Linux: working image + SDR white +
  headroom → display values)
- **Depends on:** Task 2
- **Model:** sonnet
- **Done when:** the SDR white level and the peak are read from the system
  and logged, the images redraw when they change, and gain map JPEGs are
  shown at the display's headroom. The notes say which API gave which
  value and which events arrived.

### Task 4: The owner's checks and the measurements

- **Covers:** W4, W5, W6, W7, W8
- **Files:** owns the report (below); nothing in the spike unless a check
  fails
- **Depends on:** Task 3
- **Model:** the orchestrator, with the owner
- **Done when:** the checks below are done and W8 is measured.

## Waves

| Wave | Tasks | Notes |
| --- | --- | --- |
| 1 | 1 | |
| 2 | 2 | |
| 3 | 3, then 4 | 4 needs the owner at the machine |

## Checked another way

- **The owner's check** (Task 4) on the HDR display, then with HDR off: the
  preview beside Chrome showing the same source images and results (the
  `check` page), S1–S8, S11–S13, at two SDR brightness slider positions.
  They match, or the report says how they differ.
- Resizing the window, moving it between displays, a popup over each area,
  150 % scaling: by eye, noted in the report.

## Wrap-up

- `docs/prototype/preview-windows-report.md`: the answer to each question,
  with the evidence, in the form of the feasibility report.
- `docs/architecture/decisions.md`: a new **D-4: Preview** with the
  Windows decisions.
- `docs/PROJECT_BRIEF.md` §3: the Windows assumptions replaced by the
  findings.
- MVP: the risk about the preview's platform paths updated; the roadmap
  row set to **Done**.

## Notes

Filled in during the prototype.
