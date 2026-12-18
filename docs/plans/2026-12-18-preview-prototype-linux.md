# Preview prototype, Linux

> Status: **Approved** (owner, 2026-12-18)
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

Filled in during the prototype.
