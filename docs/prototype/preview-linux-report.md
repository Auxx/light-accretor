# Preview Prototype Report, Linux

> Status: **Draft** (2026-12-21): two of the owner's checks are still open
> ([Task 4](#task-4-the-owners-checks-and-the-measurements)). Plan:
> [`2026-12-18-preview-prototype-linux.md`](../plans/2026-12-18-preview-prototype-linux.md).

This report answers the plan's questions about how the **preview** is drawn
on Linux (Wayland, KDE Plasma). **Answers** gives each answer in short; the
sections after it hold the evidence from the spike (`spikes/preview`), and
the last one compares the two platforms. The decisions are in
[`decisions.md`](../architecture/decisions.md) (D-4).

The machine ran Fedora 45 with Plasma and KWin 6.8.4, an RTX 5080 (driver
620.70.10) and two 4K HDR displays with a peak of 1405 nits, SDR white
levels of 203 and 204 nits, and scales of 150 % and 149 %. Qt was 6.12.1 and
libvips 8.19.0.

## Answers

### L1 Buffer path?

**`wl_shm` with `Abgr16161616f`** (half floats). KWin offers it, and a still
image needs no GPU context, so the EGL path and its NVIDIA problems don't
arise. Each image is one buffer, destroyed when KWin releases it.

### L2 Image description?

**One linear scRGB buffer for every image, the same as on Windows, described
by parameters, with the image's own peak:**

| Parameter | Value |
| --- | --- |
| Transfer function | `ext_linear` |
| Primaries | sRGB (values below 0 and above 1 carry wider gamuts) |
| Luminances | 0–80 nits, reference white 203 nits |
| Mastering primaries | BT.2020 |
| Mastering maximum and max CLL | the image's brightest channel, in nits, at least 203 |

**`create_windows_scrgb` must not be used.** It describes the same buffer
but can't declare a peak. KWin then takes the reference white as the maximum
and clamps everything above it, so highlights turn flat white
([Task 4](#the-blown-out-highlights)).

### L3 Primaries KWin accepts?

Not needed, since every image is converted to scRGB. For the record: named
sRGB, PAL, PAL-M, NTSC, generic film, BT.2020, CIE XYZ, DCI-P3, Display P3
and Adobe RGB; custom primaries (`set_primaries`); no ICC profiles.

### L4 Display values?

**From `wp_color_management_surface_feedback_v1` of the top-level window's
surface:** the reference luminance is the SDR white level, the target
maximum luminance the peak. The headroom is peak / SDR white, 6.9× here.

- A surface that isn't mapped gets a default (reference 80 nits), so the
  feedback is that of Qt's window, not of our subsurfaces.
- With HDR off, KWin reports 200 nits for both: headroom 1.
- `preferred_changed2` announces every change seen: the window moving
  between the displays, and Plasma's SDR brightness (the owner moved it
  between 50 and 370 nits).
- Nothing dispatches our event queue by itself. The prototype polls it
  every 250 ms; the app should wake on the connection instead.

### L5 Brightness?

**With HDR on, the preview matches mpv** (the owner, 2026-12-21), after the
fix described under L2.

- Working 1.0 is always written as scRGB 2.5375 (203 nits), the reference
  white. KWin maps it to the user's SDR white level itself, so the preview
  must not scale by that level, as it does on Windows.
- **mpv is the reference on Linux, not a browser** (owner decision,
  2026-12-21). Chrome 157 shows the same flat highlights as the preview did,
  and Firefox 162 didn't tag its window for HDR. mpv is run with
  `target-colorspace-hint=yes`.
- mpv is not known to apply gain maps, so S5 is compared with S3, the same
  photo.
- mpv can't be the reference for S12 ([below](#s12-and-mpv)): S12's ProPhoto
  RGB file is compared with S6, its DaVinci Wide Gamut file with S4.

### L6 Resizing?

**Synchronised mode works in the scripted resize:** the subsurface's
position and size are committed before the parent's commit in every step.
The old image is stretched during the resize and fitted again about 150 ms
after the last step. Resizing by hand works correctly too (the owner).

### L7 SDR display (HDR off)?

**Correct, with no extra work** (the owner). KWin's target is then sRGB at
200 nits. From its source, an image whose declared peak is above that is
tone-mapped by KWin.

### L8 Gain map JPEGs?

**Shown at the display's headroom**, as on Windows, and rendered again when
it changes. S8 and its result have weight 1.000 at 6.9×.

### L9 Around the surface?

- **Fractional scaling:** `wp_viewporter` keeps the image 1:1 at 149 % and
  150 %, cropping about a pixel per edge at most. QML must use the
  **window's** device pixel ratio: `Screen.devicePixelRatio` gives 2.
- **Shutting down:** `onClosing` destroys our objects before Qt destroys
  its window. The program exits with 0.
- **Popups:** the menu is an `xdg_popup`. On Wayland, Qt 6.12 ignores the
  position given to a `Popup.Window` menu and anchors it to the bottom left
  of its **parent item** (`QQuickPopupWindow::parentControlGeometry`,
  `QWaylandXdgSurface::createPositioner`). With the whole area as the
  parent, the owner's right-click opened it under the window. The parent is
  now a 1×1 item moved to the click; in a scripted run KWin places the menu
  there.
- Not handled: Qt recreating the window's `wl_surface` (hide, then show).

### L10 Cost?

**For S13** (7360×4912 PQ JPEG XL, 36 MP), as a release build, with a
1026×1031 device pixel area and an "HDR AVIF" output (2000 px, HLG), beside
the Windows numbers:

| Step | Linux | Windows |
| --- | --- | --- |
| Make the result | 1.1–1.2 s | 2.0 s |
| Fit the source image | 170–217 ms | 217 ms |
| Fit the result | 84–93 ms | 168 ms |
| **From opening the file to both images shown** | **1.5–1.7 s** | **about 2.4 s** |
| After a resize, both images | 0.22–0.24 s | about 0.35 s |
| Peak resident memory | 2.3–2.6 GB | about 2.1 GB |
| Resident memory once shown | 1.4–2.0 GB | 565 MB |

The resize on Linux went to a smaller area (579×673), so that row isn't a
like-for-like comparison.

Most of the memory kept on Linux is probably freed memory that glibc holds:
with `MALLOC_TRIM_THRESHOLD_=1048576` it was 0.71 GB (one run). The core's
limit of two malloc arenas was in effect in every run.

Gain map renditions at full source size: S8 135 ms, S8's 1600 px result
71 ms, S5 19 ms, S5's result 13 ms.

## For REQ-PREV

- Declare each image's peak to the compositor (L2).
- Test on the KWin versions that are supported: the clamp was read in
  6.8.4, and only that version was run.
- Consider `malloc_trim` after an image is shown (L10).
- Render only the latest headroom while the SDR brightness changes, as on
  Windows.

## Tasks 1 to 3

The details are in the plan's notes: what KWin offers and its descriptions
with HDR on and off (wave 1), the surfaces, scaling and shutdown (wave 2),
and the display values and events (wave 3).

## Task 4: The owner's checks and the measurements

### The blown-out highlights

In the first check, every HDR sample had blown-out highlights in the
preview and in Chrome alike, while mpv was right on the same display.

- **Cause.** KWin takes a description's maximum as
  `maxHdrLuminance().value_or(referenceLuminance())` (`glshader.cpp`), and
  its shader clamps the image to it (`colormanagement.glsl`). KWin's
  description for `create_windows_scrgb` has no maximum.
- **What the others declare.** mpv declares the display's peak, 1405 nits.
  Chrome declares max CLL 204 nits, its reference white, which leads to the
  same clamp. The same is reported for Brave
  ([#61967](https://github.com/brave/brave-browser/issues/61967)); the
  owner names Chromium issues
  [577131189](https://issues.chromium.org/issues/577131189) and
  [475549558](https://issues.chromium.org/issues/475549558), which weren't
  read for this report.
- **Fix.** The description under L2, for example 783 nits for S3 and 1246
  for S8. `PREVIEW_TAG=windows-scrgb` brings the old one back, to compare.

### S12 and mpv

The owner saw other colours for both S12 files in mpv than in the preview.
**The preview is right.** The files are S6 converted to ProPhoto RGB and S4
converted to DaVinci Wide Gamut, so they should look the same as S6 and S4.

- mpv's decoder (FFmpeg's libjxl) reports "Falling back on wide gamut
  output" for both and "Unsupported gamma transfer: 0.555556" for ProPhoto
  RGB. It leaves the pixel values as they are and labels them BT.2020, with
  the sRGB transfer function instead of gamma 1.8 for ProPhoto RGB.
- Computed from the pixels without the core (every 37th pixel, in linear
  BT.2020, SDR white = 1; saturation is (max − min) / max):

| | Mean luminance | Mean saturation |
| --- | --- | --- |
| S6 | 0.1695 | 0.236 |
| S12 ProPhoto RGB, as its profile says | 0.1695 | 0.236 |
| S12 ProPhoto RGB, as mpv reads it | 0.1314 | 0.214 |
| S4 | 0.3442 | 0.242 |
| S12 DaVinci Wide Gamut, as its profile says | 0.3442 | 0.242 |
| S12 DaVinci Wide Gamut, as mpv reads it | 0.3379 | 0.192 |

### What was checked

| Check | Result |
| --- | --- |
| HDR on, against mpv: S1–S8, S11, S13 | Correct (the owner) |
| S12, both files | They look like the other images, as they should; mpv is wrong ([above](#s12-and-mpv)) |
| Moving between the displays | The log shows the new values and a 1:1 refit; the owner reported no problem |
| SDR brightness settings | SDR white is correct (the owner; the log shows 50 to 370 nits) |
| HDR off | Correct (the owner) |
| Resizing by hand | Correct (the owner) |
| The menu above the image | Failed, then fixed (L9). **Open:** the owner's right-click after the fix |
| 100 % scaling | **Open** (149 % and 150 %: 1:1 in the log; at 100 % only a unit test) |

The CLI's `check` ran on this machine too: 275 results, 0 failed.

## The two platforms compared

**Shared unchanged:** the window (`Main.qml`), the worker and the images
(`images.rs`), and `brightness.rs`: the working image (1.0 = SDR white),
converted to linear FP16 scRGB, 1:1 in device pixels.

**Different:**

| | Windows | Linux |
| --- | --- | --- |
| Surface | child HWND with a DXGI swapchain | synchronised `wl_subsurface` |
| Pixels reach it through | Direct3D 11 | `wl_shm` |
| Working 1.0 becomes | the SDR white level / 80 | 2.5375, always |
| Who applies the SDR white level | the preview | KWin |
| The image's peak | not declared | must be declared |
| Above the display's peak | left to the display | KWin tone-maps |
| Changes arrive by | WinRT event, window messages | `preferred_changed2` |
| Reference for the owner's check | Chrome | mpv |

**The interface a preview surface needs in the app** is the one both
`Surfaces` types already have, apart from how changes arrive:

- create the surfaces for the window's areas, on the GUI thread;
- set an area's place, in device pixels;
- show an image, or nothing, in an area (the Linux side takes the image's
  peak from its pixels);
- give the display's values, for the gain maps' headroom, and tell when
  they change (a callback on Windows, a poll on Linux: the app should use a
  callback on both);
- shut down before the window goes.
