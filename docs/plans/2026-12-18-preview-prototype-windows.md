# Preview prototype, Windows

> Status: **Done** (#19)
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

### Wave 1 (Task 1), 2026-12-18: done

- **Qt 6.12.1**, not 6.11: the only Qt installed (`C:\Qt\6.12.1\msvc2022_64`).
  _(My call.)_ cxx-qt 0.10 built with it unchanged.
- **Running:** `spikes/preview/scripts/run.ps1 [-Release] <file> [--profile
  <name>] [--output <name>] [--store <folder>] [--quit-after <secs>]`. It
  builds, runs `windeployqt`, puts libvips' `bin` on `PATH` and sets
  `RUST_LOG=info`. Without `--profile` it takes the first profile and its
  first output. `--store` and `--quit-after` are for checks without a
  person at the machine. The first build takes about 3 minutes.
- **For Task 2:** `images::fit` returns a `PreviewImage { width, height,
  pixels }`, RGBA `f32`, linear scRGB with 1.0 = SDR white (not yet scaled
  to nits). The latest image of each area is at
  `images::latest(SOURCE_AREA | RESULT_AREA) -> Option<Arc<PreviewImage>>`
  (a global, so that the surface code outside the QObject can read it). The
  bridge's `imagesChanged` counter rises when one changes. QML reports each
  area's size in device pixels (`size × Screen.devicePixelRatio`); the
  worker fits again 150 ms after the last change.
- **`fit` never enlarges:** a smaller image stays 1:1 in its area.
  _(My call.)_ It uses the core's `sizing::resize` (mitchell, linear light).
- **Threading:** one worker thread owns every libvips object; it posts to
  the GUI with cxx-qt's `qt_thread().queue`.
- **Gain map JPEG sources** are read as their base image for now; Task 3
  shows them at the display's headroom.
- **First timings** (Release build not yet tried; debug at opt-level 2,
  window 1400×800, areas 1032×1010 device px): a 12 MP SDR JPEG to a
  1600 px JPEG result in 179 ms, each fit 70 ms; an 8 MP PQ PNG to a 2000 px
  HLG AVIF in 849 ms, fits 66 and 115 ms. S13 (36 MP) isn't in the
  repository; W8 is measured in Task 4.
- Not yet tried by a person: the Open… dialog and the profile and output
  lists.
- **Next:** wave 2, Task 2 (the native surface), in a fresh session.

### Wave 2 (Task 2), 2026-12-18: done

- **W1:** a child HWND per area (`WS_CHILD | WS_CLIPSIBLINGS`,
  `WM_NCHITTEST` → `HTTRANSPARENT` so the mouse goes to Qt) with its own
  flip-model swapchain (`CreateSwapChainForHwnd`, `FLIP_DISCARD`, 2
  buffers) works under Qt Quick; no DirectComposition visual was needed.
  One D3D11 device for both. Code: `src/windows/surface.rs`.
- **W2:** FP16 scRGB works. On the RTX 5080 with Windows HDR on:
  `CheckColorSpaceSupport` scRGB 0x3, HDR10 0x0, sRGB 0x0;
  `SetColorSpace1(G10_NONE_P709)` succeeds; `IDXGIOutput6::GetDesc1`
  reports HDR10, 10 bit, 0.3–1400 nits. Not yet tried with HDR off (W5,
  Task 4).
- **Drawing:** f32 → f16 (`half`), `UpdateSubresource` straight into the
  back buffer, `Present(1, 0)`; no shaders. The child window is the
  image's size, centred in the area, not the whole area. During a live
  resize the window is placed at the old image fitted into the new area
  and DWM stretches the buffers (`DXGI_SCALING_STRETCH`); `ResizeBuffers`
  runs only when the refitted image arrives. _(My call, by the
  implementer.)_ A preview with zoom or pan would need a full-area
  swapchain and a draw path. Alpha is ignored (`DXGI_ALPHA_MODE_IGNORE`).
- **W7:** a right-click `Menu { popupType: Popup.Window }` with no
  enter/exit transitions draws above the surface. At 150 % an 800×450
  image covers 800 device pixels (1:1). `preview.shutdown()` from
  `onClosing` releases the swapchains before their windows; nothing was
  left running. The Profile and Output combo popups aren't `Popup.Window`
  yet, so they hide under the surface when they overlap it.
- **Scripted live resize** (`MoveWindow`, 30 steps over 1 s): the surfaces
  followed, stretched, and refit 1:1 about 150 ms after the last step.
  The result area moves twice per layout step (its x and width change in
  separate notifications); if the owner sees jitter, coalesce `report()`
  with `Qt.callLater`.
- **Outside the plan's file list** (allowed for a prototype): `bridge.rs`
  (`attachSurfaces`, `setAreaGeometry`, `shutdown`), `cpp/helpers.*`
  (`preview_window_id`), `qml/Main.qml`, `Cargo.toml` (`windows` 0.62 and
  `half` 2, Windows only).
- **Spike formatting:** don't run `cargo fmt` on the whole crate (no
  `rustfmt.toml`; it rewrites Task 1's files). Format a new file alone with
  `--config max_width=120`.
- **For Task 4, by hand:** drag-resize by corners and edges, fast and slow
  (lag, tearing, a black frame, the jump at the refit); flicker while Qt
  repaints (hover, combo popups, busy indicator); move between displays at
  100 % and 150 %, HDR on and off (the log's `surface …: display …` line
  should change and the image refit 1:1); switch HDR off and on while
  running; minimise, restore, maximise; close while a result is being
  made.
- **Next:** wave 3, Task 3 (brightness and gain maps), then Task 4 with the
  owner, in a fresh session.

### Wave 3 (Task 3), 2026-12-18: done

- **W3, where the values come from** (all agree on this machine; the log
  line `display: …` names the API of each value): the SDR white level from
  `DisplayConfigGetDeviceInfo(GET_SDR_WHITE_LEVEL)` (1000 = 80 nits; 204
  nits here), on the path whose source GDI name is the monitor's
  `szDevice`; the peak and HDR on or off from `IDXGIOutput6::GetDesc1` of
  the output with the window's `HMONITOR` (`MaxLuminance` 1400, `ColorSpace`
  G2084 = HDR on; with HDR off sRGB, 160 nits, SDR white level 80 nits).
  `GET_ADVANCED_COLOR_INFO` and WinRT `AdvancedColorInfo` are logged only
  for comparison. Code: `src/windows/display.rs`.
- **WinRT:** `IDisplayInformationStaticsInterop` isn't in the `windows`
  crate, so it is called through its vtable. `GetForWindow` answers
  `E_NOTIMPL` for Qt's window; `GetForMonitor` works. Subscribing to
  `AdvancedColorInfoChanged` needs a `DispatcherQueue` on the GUI thread
  (`CreateDispatcherQueueController`; 0x8000000E without), which Qt's loop
  runs. The subscription stays with the monitor the window started on.
- **Events** (a `Watcher` subclasses Qt's top-level window; the surfaces'
  child windows get none):
  - HDR on or off (Win+Alt+B, scripted): 2–3 WinRT
    `AdvancedColorInfoChanged` and 1–2 `WM_DISPLAYCHANGE`, no
    `WM_SETTINGCHANGE` or `WM_DPICHANGED`. The first WinRT event carries the
    old peak, so the values are read 200 ms after the last event, and a
    second read converges. The redraw came about 1 s after the toggle.
  - A move to another display (scripted `MoveWindow`): only
    `WM_WINDOWPOSCHANGED` with another `MonitorFromWindow`. Both displays
    here have the same values.
  - The SDR brightness slider: not tried (Task 4, by hand).
  - A poll once a second stays in as a fallback; it never found a change
    that no event announced.
- **W4:** scRGB = working × SDR white / 80 (2.55 at 204 nits), in
  `src/brightness.rs` (shared with Linux: `DisplayValues`, `headroom()`,
  `scrgb_scale()`, `to_display()`). A change re-presents the kept f32
  image with the new scale, no refit. With HDR off the scale is 1.0 and
  the headroom 1.0 (the look is judged in Task 4, W5). Above the peak is
  not clipped. The display values are those of the top-level window's
  monitor, shared by both areas. _(My call, by the implementer.)_
- **W6:** gain map JPEGs (a source and a result alike) are rendered at the
  display's headroom (peak / SDR white = 6.86× here) by
  `images::rendition_at`, a copy of the core's `gainmap::rendition` with
  `gainmap::weight(&meta, headroom)` (the core's `convert_pixels` is
  private, so the spike has its own). A headroom change renders both again
  and refits. The result is still made from the base image's `Working`,
  as the core does. The description line says "shown at headroom 6.86×,
  weight 1.00".
  - Weights: S8 at 6.86× 1.000, at 3.50× 0.746, at 2.33× 0.505, with HDR
    off 0.000; S5 1.000 down to 3.5×.
  - Rendition times (debug, opt-level 2, at the full source size): S8
    (2272×2274) 142–181 ms, its 1599×1600 result 73–99 ms, S5 (800×450)
    25–31 ms. Fits 40–50 ms.
- **Testing aid:** `PREVIEW_SDR_WHITE_NITS=<n>` overrides the SDR white
  level read from the system.
- **For Task 4, by hand:** the SDR brightness slider (which events arrive;
  whether dragging floods the worker with renditions, which aren't
  coalesced); a move to a display with other values; the look with HDR off
  (is scale 1.0 right?); the Chrome comparison.
- **Next:** Task 4 with the owner.

### Wave 3 (Task 4), 2026-12-18: done

- **The owner's checks:** everything under **Checked another way** looked
  correct by eye (HDR on and off, two slider positions, resizes, moves
  between displays, popups, 150 %).
- **W8** (S13, release build, area 1032×1010 device px, "HDR AVIF"
  output): about 2.4 s from choosing the file to both images shown (the
  result 2.0 s, fits 217 and 168 ms); about 0.35 s after a resize; peak
  working set about 2.1 GB, 565 MB once shown. Measured by the
  orchestrator. _(My call:_ the owner left W8 to the orchestrator.)
- **The SDR brightness slider** (the owner's log): 2 WinRT
  `AdvancedColorInfoChanged` per step, with the new SDR white level
  already in them, and no Win32 message; both surfaces redrew in the same
  second.
- **Gain map JPEGs and the slider** (the owner's second log, a gain map
  JPEG result): one rendition per step, 78–82 ms plus a 36–42 ms fit; two
  steps in one second didn't pile up. Renditions aren't coalesced, so
  REQ-PREV should render only the latest headroom (in the report).
- **Wrap-up written:** the report, D-4, the brief's §3 Windows, the MVP's
  risk and status. The plan's status goes to **Done** with the pull
  request's number.

### Outside the plan, 2026-12-18

- CI on Linux failed on `ac_cli_007_a_second_ctrl_c_stops_at_once`, as it
  had once on `master` (09:39): its two `kill -INT` were sent back to back,
  and Linux merged them into one SIGINT, which only cancels (exit 1, not
  130). The test now waits 200 ms between them. Fixed in this pull request
  at the owner's request; the CLI was right.
