# Preview Prototype Report, Windows

> Status: **Done** (2026-12-18). Plan:
> [`2026-12-18-preview-prototype-windows.md`](../plans/2026-12-18-preview-prototype-windows.md).

This report answers the plan's questions about how the **preview** is drawn
on Windows 11. **Answers** gives each answer in short. The sections after
it, one per task, hold the evidence from the spike (`spikes/preview`). The
decisions that follow from it are in
[`decisions.md`](../architecture/decisions.md) (D-4).

The machine had an RTX 5080 and two 4K HDR displays, with Windows HDR on,
a peak of 1400 nits and an SDR white level of 204 nits. Qt was 6.12.1 and
libvips 8.19.0.

## Answers

### W1 Surface: a child HWND or a DirectComposition visual?

**A child HWND per preview area**, each with its own flip-model DXGI
swapchain, and one Direct3D 11 device shared by both. No DirectComposition
visual was needed (Task 2).

- The child window has the styles `WS_CHILD | WS_CLIPSIBLINGS`. It answers
  `WM_NCHITTEST` with `HTTRANSPARENT`, so the mouse goes to Qt.
- It never erases its background, so Qt's repaints don't make it flicker.
- During a live resize, the window keeps its old buffers and DWM stretches
  them to the new place (`DXGI_SCALING_STRETCH`). This costs one
  `SetWindowPos` and no GPU work.
- The core fits the image again 150 ms after the layout settles. The
  buffers then take the new size, and the image is 1:1 again.
- The owner saw no lag, tearing or flicker.

### W2 Pixel format?

**`R16G16B16A16_FLOAT` with `DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709`
(scRGB)** works with HDR on and with HDR off, so HDR10 wasn't needed.

- `CheckColorSpaceSupport` reports 0x3 for scRGB and 0x0 for HDR10 and
  sRGB on this swapchain.
- `SetColorSpace1` succeeds.
- The image is copied to the back buffer with `UpdateSubresource`: f32 is
  converted to f16, and no shaders are used.

### W3 Display values: where from, and how does the preview learn of a change?

Where each value comes from:

| Value | API | Here |
| --- | --- | --- |
| SDR white level | `DisplayConfigGetDeviceInfo` (`GET_SDR_WHITE_LEVEL`, 1000 = 80 nits) | 204 nits (80 with HDR off) |
| Peak | `IDXGIOutput6::GetDesc1`, `MaxLuminance` | 1400 nits (160 with HDR off) |
| HDR on or off | `IDXGIOutput6::GetDesc1`, `ColorSpace` (G2084 = on) | on |

- The values are read for the monitor of the preview's top-level window.
- The display config path is the one whose source GDI name is that
  monitor's device name.
- WinRT `AdvancedColorInfo` gives the same values. The prototype logs it
  only for comparison.

How the preview learns of a change:

| Change | What arrives |
| --- | --- |
| HDR on or off | 2–3 WinRT `AdvancedColorInfoChanged` and 1–2 `WM_DISPLAYCHANGE`. The first WinRT event still carries the old peak. |
| Moved to another display | `WM_WINDOWPOSCHANGED`, with a different `MonitorFromWindow` |
| SDR brightness slider | 2 WinRT `AdvancedColorInfoChanged` per step, already carrying the new SDR white level (204 → 212 → 316 nits); no Win32 message |

- Neither `WM_SETTINGCHANGE` nor `WM_DPICHANGED` arrived for these changes.
- So the WinRT event is needed: without it, only a poll would notice the
  slider.
- Both kinds of messages go to Qt's top-level window, not to the child
  windows. The prototype subclasses Qt's window (`SetWindowSubclass`) to
  receive them.
- After the last event, the preview waits 200 ms, then reads the values
  again.
- A poll once a second never found a change that no event had announced.

How the WinRT event is reached:

- `IDisplayInformationStaticsInterop::GetForWindow` answers `E_NOTIMPL` for
  Qt's window, but `GetForMonitor` works.
- The `windows` crate doesn't have this interface, so it is called through
  its vtable.
- The subscription needs a `DispatcherQueue` on the GUI thread
  (`CreateDispatcherQueueController`). Without one it fails with
  0x8000000E. Qt's event loop runs the queue.
- The subscription stays with the monitor the window started on.

### W4 Brightness: does the preview match Chrome?

**Yes.**

- The scRGB value is the working value × SDR white level / 80. With the
  SDR white level at 204 nits, that is 2.55.
- Values above the display's peak are passed to the display as they are.
- The owner compared the preview with Chrome's `check` page on the HDR
  display and found that they match.
- A change of the SDR white level converts the kept image again. No refit
  is needed.

### W5 SDR display (HDR off)?

**Correct, with no extra work.**

- With HDR off, Windows reports an SDR white level of 80 nits. The scale is
  then 1.0, and scRGB 1.0 shows as the display's SDR white.
- Display P3 and BT.2020 source images (S6, S11, S12) looked right to the
  owner on the FP16 swapchain.

### W6 Gain map JPEGs at the display's headroom?

**Yes**, and they match Chrome by the owner's eye.

- The headroom is the peak / the SDR white level: 6.86× here, and 1.0 with
  HDR off.
- The weight comes from the core's `gainmap::weight`, and the gain map is
  applied by `gainmap::apply`, as the core's `rendition` does at full
  boost.
- This applies to a gain map JPEG source image and a gain map JPEG result
  alike.
- When the headroom changes, both are rendered again and fitted again.

For REQ-PREV: the core needs a public "rendition at a headroom". The spike
copies `rendition`'s steps, because the core's `convert_pixels` is private.

### W7 Around the surface?

- **Popups:** a `Menu` with `popupType: Popup.Window` and no transitions
  draws over the surface. A combo box popup that isn't a `Popup.Window`
  hides under it. The airspace problem applies, as the brief expected.
- **150 % scaling:** the image stays 1:1. An 800×450 image covers 800
  device pixels.
- **Moving between displays:** the image is fitted again for the new
  display.
- **Shutting down:** `onClosing` releases the swapchains before their
  windows. Nothing was left running, even when the window closed while a
  result was being made.

### W8 Cost?

**For S13** (7360×4912 PQ JPEG XL, 36 MP), as a release build, with a
1032×1010 device pixel area and the "HDR AVIF" output (2000 px, HLG):

| Step | Time |
| --- | --- |
| Open and decode (lazy) | 12 ms |
| Make the result (the core: process, write, read back) | 2.0 s |
| Fit the source image to its area | 217 ms |
| Fit the result to its area | 168 ms |
| **From choosing the file to both images shown** | **about 2.4 s** |
| After a resize: the 150 ms wait, then one fit per area | about 0.35 s |

| Memory | |
| --- | --- |
| Peak working set | about 2.1 GB |
| Working set once both images are shown | 565 MB |

Most of the time goes into making the result. REQ-PREV sets the limits
from these numbers, and decides whether to compute the result in memory
(MVP area 7) and whether to fit from a smaller decode.

Gain map renditions at full source size, in a debug build at opt-level 2:

| Image | Time |
| --- | --- |
| S8 (2272×2274) | 142–181 ms |
| S8's 1599×1600 result | 73–99 ms |
| S5 (800×450) | 25–31 ms |

## Task 1: The window and the images

Built with Qt 6.12.1 rather than 6.11, because 6.12.1 was the version
installed; cxx-qt 0.10 works with it unchanged.

- The window opens a file from a dialog or the command line, and picks an
  output of a saved profile.
- It shows each image's format, size, SDR or HDR, transfer function and
  colour primaries.
- One worker thread owns every libvips object and fits each image to its
  area in device pixels, using the core's mitchell resize in linear light.
- The result is written to a temporary folder and read back.

## Task 2: The native surface

The plan's notes for wave 2 hold the details: styles, swapchain flags,
log lines, and the scripted live resize (30 `MoveWindow` steps over 1 s,
then a refit 150 ms after the last).

## Task 3: Brightness and gain maps

The details are in the plan's notes for wave 3:

- the log line that names the API of each value;
- the events per change, triggered by script (Win+Alt+B for HDR,
  `MoveWindow` for the display);
- the gain map weights: S8 gets 1.000 at 6.86×, 0.746 at 3.50×, 0.505 at
  2.33× and 0.000 with HDR off;
- the testing aid `PREVIEW_SDR_WHITE_NITS`.

## Task 4: The owner's checks and the measurements

The owner made the checks under the plan's **Checked another way**, on
2026-12-18, and found everything correct by eye:

- the preview beside Chrome's `check` page, with HDR on and off, at two
  positions of the SDR brightness slider;
- resizing the window;
- moving it between displays;
- popups over each area;
- 150 % scaling.

W8 was measured on S13 by the orchestrator.

The owner's log of a slider move (2026-12-18) shows which event carries
it (W3) and that both surfaces redraw in the same second.

A second log, with a gain map JPEG result (1032×581 in its area), shows
what a slider step costs:

- Each step renders the gain map JPEG once more, at the new headroom:
  78–82 ms for the rendition and 36–42 ms for the fit.
- Two steps inside one second didn't pile up: each was finished before
  the next arrived.
- Until the new rendition arrives, the old one is shown at the new SDR
  white level for about 120 ms. Here the weight stayed 1.000 (the file's
  capacity is below 4.43×), so nothing visible changed.

The spike doesn't coalesce the renditions. A large gain map JPEG source
would take longer per step (S8: 142–181 ms in a debug build), so a fast
drag could queue them up. REQ-PREV should render only the latest headroom
and drop the ones it has passed.
