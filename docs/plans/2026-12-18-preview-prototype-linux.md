# Preview prototype, Linux

> Status: **In progress** (tasks 4 of 4)
> Roadmap: [MVP roadmap](2026-12-16-mvp-roadmap.md). Starts when the
> [Windows preview prototype](2026-12-18-preview-prototype-windows.md) is
> merged.

**Goal:** Find out how the **preview** draws on Linux (Wayland, KDE Plasma
6.3 or later), before REQ-PREV is written: the Windows prototype's window,
with each preview area on a `wl_subsurface` tagged through
`wp_color_management_v1`, with correct colours and brightness on an SDR and
an HDR display. The answers go into a report and D-4. **Pull request:**
"The preview is prototyped on Linux"

**Spec:** none: a prototype ([specs.md](../process/specs.md#prototypes)),
started by the owner's approval of this plan. It settles the Linux
**[verify]** items of the [brief](../PROJECT_BRIEF.md#linux-wayland-kde-plasma),
§3, and answers the questions below for
[MVP area 7](../product/mvp.md#7-preview-req-prev).

**Approach:**

- Adds `cfg(target_os = "linux")` modules to `spikes/preview/`. The window,
  the images and `src/brightness.rs` come from the Windows prototype
  unchanged, where they can.
- Starts from Kinoteka's Linux prototype
  (`../kinoteka/docs/prototype/linux-prototype-report.md` and its
  `src/bridge/linux_app.rs`, `video.rs`): a child `QWindow` is the
  subsurface; its `wl_surface` comes from Qt's private `QWaylandWindow`;
  the surface ignores input; tagging is ours.
- Runs on the owner's Fedora 45 desktop (KDE Plasma, Wayland, HDR on, an
  NVIDIA GPU), not in WSL: WSLg has no colour management. The sessions
  for Tasks 2–4 run there.

## Questions

- **L1 Buffer path.** `wl_shm` with a 16-bit or FP16 format
  (`ABGR16161616F`, `ABGR16161616`), if KWin offers one (simplest for a
  still image: no GPU context), or our own EGL with an FP16 config, as
  Kinoteka does (NVIDIA has no 10-bit configs and deadlocks on blocking
  swaps).
- **L2 Image description.** One linear description for every image, so the
  buffer is the same scRGB as on Windows (`create_windows_scrgb`, or
  `ext_linear` with sRGB primaries and an extended target volume), or the
  image's own (PQ, HLG or an SDR transfer function, with its primaries).
  The first is preferred if KWin supports it. _(My call.)_
- **L3 Primaries KWin accepts:** named (sRGB, Adobe RGB, Display P3,
  BT.2020), custom (`set_primaries`), ICC. Needed only if L2 takes the
  image's own description.
- **L4 Display values.** The SDR white level and the peak, from the
  surface's preferred image description (`wp_color_management_surface_feedback_v1`):
  reference and maximum luminance. Do they change when the window moves to
  another display or the user changes Plasma's SDR brightness, and do
  events say so?
- **L5 Brightness.** The working image scaled by `src/brightness.rs` with
  L4's values. Does the preview match a browser on the same files? Which
  browser shows HDR on Plasma is checked first; if none does, the
  comparison is with the Windows preview on the same display.
- **L6 Resizing.** The subsurface moved and resized in the same commit as
  the parent (synchronised mode): no lag or tearing during live resizes.
- **L7 SDR display.** With HDR off in Plasma, are Display P3 and BT.2020
  sources (S6, S11, S12) shown right?
- **L8 Gain map JPEGs** (S5, S8) at the display's headroom, as on Windows.
- **L9 Around the surface.** Popups and menus over it (`Popup.Window` as
  `xdg_popup`), fractional scaling (`wp_viewporter`, 1:1 pixels at 150 %),
  shutdown order (Kinoteka, problem 6).
- **L10 Cost.** As W8, on the same samples.

## Tasks

### Task 1: What KWin offers

- **Covers:** L1, L2, L3, L4 (facts only)
- **Files:** owns `spikes/preview/src/bin/wayland-probe.rs`
- **Depends on:** none
- **Model:** sonnet
- **Done when:** the probe prints KWin's `wl_shm` formats, the colour
  manager's features, transfer functions and primaries, and the preferred
  image description of each output and of a test surface; its output on
  the owner's machine, with HDR on and off, is in the notes.

### Task 2: The native surface

- **Covers:** L1, L2, L3, L6, L9
- **Files:** owns `spikes/preview/src/linux/surface.rs`; changes
  `src/main.rs` only to create it
- **Depends on:** Task 1, which picks the buffer path and description
- **Model:** opus
- **Done when:** both areas show their image on tagged subsurfaces that
  follow live resizes, with a popup over them, at 100 % and 150 %.

### Task 3: Brightness and gain maps

- **Covers:** L4, L5, L8
- **Files:** owns `spikes/preview/src/linux/display.rs`
- **Depends on:** Task 2
- **Model:** sonnet
- **Done when:** the display values come from KWin and are logged, the
  images redraw when they change, and gain map JPEGs use the display's
  headroom.

### Task 4: The owner's checks and the measurements

- **Covers:** L5, L7, L8, L9, L10
- **Files:** owns the report
- **Depends on:** Task 3
- **Model:** the orchestrator, with the owner
- **Done when:** the checks below are done and L10 is measured.

## Waves

| Wave | Tasks | Notes |
| --- | --- | --- |
| 1 | 1 | short: the same session as wave 2 |
| 2 | 2 | |
| 3 | 3, then 4 | 4 needs the owner at the machine |

## Checked another way

- **The owner's check** on the HDR display, then with HDR off: the preview
  beside the comparison of L5, on S1–S8 and S11–S13, at two SDR brightness
  settings.
- Resizing, moving between displays, popups, 150 %: by eye, in the report.

## Wrap-up

- `docs/prototype/preview-linux-report.md`, and a closing section that
  compares the two platforms: what `src/brightness.rs` and the window share,
  and the interface a preview surface needs in the app.
- D-4 gets the Linux decisions; brief §3's Linux **[verify]** items are
  settled; the MVP's risk is closed or restated; the roadmap row set to
  **Done**.

## Notes

### Wave 1 (Task 1), 2026-12-19: done

- **Dependencies** (the owner's choice, 2026-12-19): the Rust crates
  `wayland-client` 0.31 and `wayland-protocols` 0.32 (`client`, `staging`),
  Linux only, rather than C glue from `wayland-scanner` as in Kinoteka.
  `wayland-protocols` 0.32.13 has color-management-v1 at version 3.
- **The probe has its own package**, `spikes/preview/probe/`, which builds
  `src/bin/wayland-probe.rs`: the preview's `build.rs` links the cxx-qt
  library into every binary of its package, and that library needs
  `bridge.rs`. The preview's `Cargo.toml` sets `autobins = false`. Run it
  with `cd spikes/preview/probe && cargo run -q`.
- **The machine:** two HKC S2741LM, 3840×2160 at 160 Hz, scale 2
  (DP-2, DP-3); KWin's `wl_compositor` v6, `wp_color_manager_v1` v3
  (sends only `ready2`), `wp_viewporter`, `wp_fractional_scale_manager_v1`,
  `wp_single_pixel_buffer_manager_v1`, `zwp_linux_dmabuf_v1` v6,
  `wp_color_representation_manager_v1`, `kde_external_brightness_v1`.
- **L1:** `wl_shm` offers `Abgr16161616f`, `Xbgr16161616f`,
  `Abgr16161616`, `Xbgr16161616` and the 10-bit formats. A still image
  needs no GPU context: Task 2 uses `wl_shm` with `Abgr16161616f`.
- **L2:** features `parametric`, `set_primaries`, `set_luminances`,
  `set_mastering_display_primaries`, `extended_target_volume`,
  `windows_scrgb`, `windows_bt2100`; `create_windows_scrgb` is ready. Task 2
  tags every image as Windows scRGB, the same buffer as on Windows.
- **L3** (only needed if L2 changes): named primaries sRGB, PAL-M, PAL,
  NTSC, generic film, BT.2020, CIE XYZ, DCI-P3, Display P3, Adobe RGB;
  custom primaries accepted; no ICC (`icc_v2_v4` absent). Transfer
  functions gamma 2.2, PQ, `ext_linear`, BT.1886, HLG,
  `compound_power_2_4` (the sRGB curve; the deprecated `srgb` isn't
  offered). Every parametric description tried was ready: `ext_linear`
  with sRGB primaries (with and without a BT.2020 mastering volume), PQ and
  HLG with BT.2020, gamma 2.2 with Display P3, `compound_power_2_4` with
  Adobe RGB, gamma 2.2 with custom (Adobe RGB) primaries.
- **L4, HDR on:** each output's description: BT.2020 primaries, gamma 2.2,
  luminances 0–1405 nits with reference (SDR white) 203 nits on DP-2 and
  204 on DP-3; target primaries close to Display P3, target luminance
  0.005–1405 nits, max CLL 1405, max FALL 911. A surface that isn't mapped
  gets the default (sRGB, gamma 2.2, 0.2–80 nits, reference 80), so Task 3
  reads the feedback of the mapped subsurface.
- **L4, HDR off** (DP-3 only, DP-2 still on): DP-3's description becomes
  sRGB primaries, gamma 2.2, luminances 0.01–200 nits with reference
  (SDR white) 200 nits, target primaries sRGB, target 0.01–200 nits, max
  CLL and FALL 200: the headroom is 1. DP-2's is unchanged. The manager's
  features, transfer functions and primaries don't change, and every
  description tried is still ready. With HDR off KWin's target gamut is
  sRGB, not the panel's: for L7 (Display P3 and BT.2020 sources on an SDR
  display) Task 4 checks whether KWin maps wide-gamut pixels into it or
  clips them, and whether Plasma's colour profile setting changes this.

### Wave 2 (Task 2), 2026-12-19: done

- **The surfaces** (`src/linux/surface.rs`, the same interface as
  Windows' `Surfaces`): Qt gives only the `wl_display` and the window's
  `wl_surface`, through the QPA native interface (`cpp/helpers.cpp`;
  `build.rs` adds QtGui's QPA include folder on Linux). Everything else is
  ours, on our own event queue: per area a `wl_surface`, a `wl_subsurface`,
  an empty input region, a `wp_viewport` and a colour-management surface.
  wayland-client's feature is `system` (it switches on
  `wayland-backend/client_system`).
- **L1:** `wl_shm` `Abgr16161616f` works without a GPU context: one buffer
  per image, filled by `brightness::to_display`, then f16, alpha 1; each
  is destroyed on `wl_buffer.release`.
- **L2:** every surface is tagged with `create_windows_scrgb`, perceptual
  intent; KWin raised no protocol error in any run. L3 wasn't needed.
- **Scale:** the owner's displays run at a fractional scale: the window's
  device pixel ratio is 1.4917 (179/120), while `Screen.devicePixelRatio`
  gives the integer `wl_output` scale 2. `Main.qml` now uses the window's
  ratio (`mainWindow.devicePixelRatio`), and reports again when it
  changes; Windows gets the same value as before. The buffer is in device
  pixels, the viewport's destination the logical size rounded down, and
  the source is cropped to the device pixels it covers (at most about one
  pixel per edge), so the image is 1:1. _(My call, by the implementer.)_
  Every run so far was at this ratio; 100 % is for Task 4.
- **L6:** synchronised mode. After each `set_area` and `show` our surfaces
  commit and `QQuickWindow::update()` makes Qt commit the parent; in
  `WAYLAND_DEBUG` our position, destination and commit come before Qt's
  parent commit in every step of a scripted resize. While the window
  resizes the old image is stretched; about 150 ms after the last step it
  refits 1:1, as on Windows. `PREVIEW_SUBSURFACE=desync` switches to
  desynchronised mode for comparison.
- **L9:** the right-click menu is an `xdg_popup` (`get_popup` with a
  grab), drawn on top, but scripted runs couldn't open it over the image
  (no input serial without focus): the owner's right-click in Task 4.
  Shutdown (`PREVIEW_CLOSE_TEST`): `onClosing` → `shutdown()` destroys the
  colour-management surfaces, viewports, subsurfaces, surfaces, buffers and
  globals before Qt's `xdg_toplevel` and `wl_surface`; exit code 0.
  `--quit-after` skips this path (`process::exit`). If Qt recreates the
  window's `wl_surface` (hide, then show) ours aren't recreated: not
  handled in the prototype.
- **Testing aids** (Linux, by environment variable): `PREVIEW_RESIZE_TEST`
  (30 steps of a scripted resize), `PREVIEW_CLOSE_TEST=<seconds>`,
  `PREVIEW_MENU_TEST`.
- **Running** needs `LD_LIBRARY_PATH=third_party/libvips/linux-x86_64/lib`:
  with the system's libvips 8.18 the preview crashes in `CICP2scRGB`.
- **The display values** are a placeholder (SDR white 203 nits, peak 1000
  nits) until Task 3.
- **Next:** wave 3, Task 3 (`src/linux/display.rs`: the values from the
  mapped subsurface's preferred image description, redraw on change, gain
  map headroom), then Task 4 with the owner, in a fresh session. Task 4's
  list so far: 100 % and 150 % scale, a drag-resize by hand, moving between
  displays, the right-click menu over the image, HDR off on one display
  (L7: KWin's SDR target gamut is sRGB, see wave 1).

### Wave 3, Task 3, 2026-12-19: done (Task 4 still to do)

- **The values** (`src/linux/display.rs`): the feedback of the parent's
  `wl_surface` (Qt's top-level, always mapped), not a subsurface's: it gave
  the output's description at once. `get_preferred` → `ready2` →
  `get_information`; the peak is the target maximum luminance, else the
  maximum; the headroom is peak / reference, at least 1.
- **L5, the scale** _(My call.)_: the surfaces are Windows scRGB, whose
  reference white the protocol tells a compositor to take as 2.5375
  (203 nits) and map to the output's SDR white. So the working image's 1.0
  goes into the buffer as 2.5375 whatever Plasma's SDR brightness is;
  Plasma's SDR white level only sets the headroom. `brightness.rs` is
  unchanged: Linux gives it SDR white 203, peak 203 × headroom, HDR on.
  Task 4 checks it: at two SDR brightness settings the preview's SDR white
  must match the desktop's.
- **Events:** nothing dispatches our queue by itself, so a thread asks the
  GUI thread to dispatch it every 250 ms (`display_polled`).
- **L4, measured on DP-3:** reference 204 nits, 0–1405, target max 1405,
  max CLL 1405, max FALL 911: headroom 6.887. Changing DP-3's SDR
  brightness to 150 with `kscreen-doctor` sent `preferred_changed2` within
  250 ms (reference 150, headroom 9.367); the images were redrawn and
  `samples/android.jpg` (a gain map JPEG, L8) rendered again at 9.37×;
  restored to 204, which came back as an event too.
- **For Task 4**, added to wave 2's list: the window on DP-2 and moved
  between displays (does `preferred_changed2` arrive?); HDR off (headroom
  1, scale still 2.5375: is SDR white right?); the scale check above.

### Wave 3, Task 4, 2026-12-21: done

- **L5, the owner's first check: failed.** Every HDR sample had blown-out
  highlights, in the preview and in Chrome 157 alike; mpv 0.41 showed them
  right on the same display.
- **The cause** (KWin 6.8.4's source, `glshader.cpp`,
  `colormanagement.glsl`): KWin takes the reference white as the maximum of
  a description that declares none, and clamps everything above it.
  `create_windows_scrgb` declares none and has no way to. Chrome declares
  its reference, 204 nits, as max CLL, with the same effect (also reported
  as brave/brave-browser#61967; the owner names Chromium issues 577131189
  and 475549558). mpv declares the display's peak, 1405 nits.
- **The fix** (`src/linux/surface.rs`; replaces wave 2's L2): the same
  scRGB buffer, described by parameters (`ext_linear`, sRGB primaries, 0–80
  nits with reference 203, BT.2020 mastering primaries), with the image's
  own peak as mastering maximum and max CLL. KWin accepts it. Three unit
  tests, red before the fix. With HDR on the owner confirmed that it
  matches mpv.
  `PREVIEW_TAG=windows-scrgb` brings the old tag back, to compare. Above
  the display's peak KWin now tone-maps, which MVP area 7 leaves to the
  compositor.
- **The comparison is with mpv** (owner decision), not a browser: Chrome can't be the
  reference on Linux for now, and Firefox 162 tagged no surface. mpv
  doesn't apply gain maps, so S5 is compared with S3 (the same photo).
- **The check page** (`light-accretor-cli check`, Linux, release): 275
  results, 0 failed.
- **L10** (S13, release build, area 1026×1031 device px, an "HDR AVIF"
  output: 2000 px, HLG). Measured before the fix; three runs after it gave
  1.5–1.7 s and 0.22–0.24 s:
  - From opening the file to both images shown: about 1.54 s (the result
    1.1 s, fits 170–175 and 84–87 ms).
  - After a scripted resize (to 579×673): both refitted about 0.22 s after
    the last step (the 150 ms wait included; fits 54–57 and 26–27 ms).
  - Peak resident memory 2.3–2.6 GB. Once shown it stays at 1.4–2.0 GB
    (Windows: 565 MB), with the core's two malloc arenas. With
    `MALLOC_TRIM_THRESHOLD_=1048576` it was 0.71 GB (one run), so most of
    it is freed memory that glibc keeps: REQ-PREV should consider
    `malloc_trim` after an image is shown.
- **L8, the cost** (release, headroom 6.89×, weight 1.000): S8's rendition
  135 ms and its 1600 px result's 71 ms; S5's 19 and 13 ms.
- **Written:** the report, D-4.7 to D-4.10, the brief's §3 Linux,
  the MVP's criterion 4, status and risk, the roadmap's gate.
- **The owner's second round:** correct with HDR on, with HDR off, at
  several SDR brightness settings, and when resizing by hand. S12 looks
  different in mpv because mpv reads custom primaries as BT.2020; the
  preview is right (the numbers are in the report).
- **The right-click menu opened under the window:** Qt anchors it to its
  parent item on Wayland. Fixed in `qml/Main.qml` with a 1×1 parent at the
  click; `PREVIEW_MENU_TEST` shows KWin placing it there.
- **The owner's last checks:** the right-click after the fix and 100 %
  scaling are correct. The report is final.
- **Not run on Windows:** `qml/Main.qml` and `cpp/helpers.cpp` are shared,
  and the menu's new parent was only tried on Linux.
