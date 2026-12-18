# Light Accretor — Project Brief

Working notes for a cross-platform (Windows + Linux) desktop application for
**batch resizing and conversion of images**, with a focus on **HDR images**,
built on **libvips** with a **Rust + Qt Quick** front end.

> Status: brainstorming / pre-prototype. Items marked **[verify]** are
> assumptions that need to be confirmed early. Once the vision, the MVP,
> decisions and prototype reports exist, they win over this brief.

---

## 1. Why this project exists

HDR still images are now usable on the web: browsers display PQ and HLG
images and JPEGs with gain maps. Preparing them is still awkward. Most batch
image tools either drop the HDR signal (8-bit sRGB output, lost CICP or gain
map) or can't show the result correctly on an HDR display.

**Goal:** a desktop app that takes a batch of images, resizes and converts
them to web formats, keeps HDR intact where the target format allows it, and
shows the images correctly on both SDR and HDR displays.

---

## 2. Scope of formats

Only formats that web browsers support.

| Format   | SDR | HDR                                   |
| -------- | --- | ------------------------------------- |
| PNG      | Yes | Yes (PQ or HLG, `cICP` chunk)         |
| JPEG     | Yes | Yes, as a gain map image (Ultra HDR / ISO 21496-1) |
| JPEG XL  | Yes | Yes (PQ or HLG)                       |
| AVIF     | Yes | Yes (PQ or HLG)                       |
| WebP     | Yes | No: SDR only                          |

- **HDR transfer functions:** PQ and HLG.
- **Colour primaries** don't depend on SDR or HDR:
  - SDR images can use sRGB (BT.709), Adobe RGB, Display P3 or BT.2020
    primaries.
  - HDR images can use BT.2020 or Display P3 primaries.
  - JPEG XL images, SDR or HDR, can also use any custom primaries.

  Light Accretor keeps the source's primaries unless an output asks for
  others. **How they're signalled** (libvips feasibility check,
  2026-12-15): HDR PNG, AVIF and JPEG XL use CICP; SDR JPEG and WebP use
  only an ICC profile; Adobe RGB and custom primaries need an ICC profile
  in every format (H.273 has no code for them). libvips reads and writes
  CICP as `cicp-*` fields, but keeps the source's ICC profile through
  conversions, so the core removes it and sets CICP itself (D-2.3, D-2.8).
- **Not supported:** EXR, TIFF (browsers can't display them) and HEIF (HEVC
  patent licensing; libvips doesn't ship it, and Light Accretor will be open
  source). HEIF is reconsidered only if its legal status becomes clear.
- libvips reads and writes AVIF through **libheif**. The libvips builds ship
  libheif with **AV1 support only**: AVIF works, HEIF files with HEVC (H.265)
  don't. (Verified by the owner in another application, 2026-12-14.)
- **Non-compliant HDR PNGs:** some applications (for example DaVinci Resolve)
  write HDR PNGs that don't follow the PNG specification. Light Accretor
  should read them too, and write them correctly. What Resolve gets wrong
  (owner, confirmed on samples S1 and S2): it describes HDR with an ICC v4.4
  profile in an `iCCP` chunk, which carries a `cicp` tag inside, as an early
  HDR PNG draft did. The final specification uses a `cICP` chunk, so
  applications that follow it show these files wrongly. The repair is likely
  to be: read the CICP values from the profile's `cicp` tag and write a
  `cICP` chunk. A separate prototype confirms this and covers other
  applications' files.
- JPEG XL is supported by all major browsers since October 2026.

---

## 3. Key technical facts

### libvips (v8.19.0) and rs-vips (v0.8.0)

Settled by the libvips feasibility check (2026-12-15): the answers are in
[the report](prototype/libvips-feasibility-report.md), the decisions in
[decisions.md](architecture/decisions.md) (D-1 to D-3), and the libvips
problems in [libvips-issues.md](prototype/libvips-issues.md).

- libvips does the decoding, resizing, colour conversion and encoding.
  rs-vips is the Rust wrapper. **rs-vips 0.8.0 builds against libvips
  8.19.0 on both platforms and covers what we need**; on Windows the core
  also links glib and gobject itself (D-1.3).
- **libvips reads and writes PQ and HLG correctly** in PNG (16 bit), AVIF
  (10, 12 bit) and JPEG XL (16 bit), with CICP signalling, given a few
  workarounds the core applies: JPEG XL never at 10 or 12 bit, float input
  quantised to 16 bit first, CICP always set by the core (D-1.5, D-2.8).
- **Gain map JPEGs:** libvips reads the HDR rendition correctly (at the
  file's full boost only), and only `thumbnail` resizes the gain map with
  the image. Its own way of creating one (libultrahdr's defaults) doesn't
  fit, so **the core makes the base image and the gain map itself** and
  libvips packages them (D-2.6, D-2.7).
- **Resizing HDR in linear light works:** `resize` on the scRGB float image
  keeps values above SDR white; mitchell is the HDR default kernel (D-2.4).
- **libvips has no tone mapping.** The core tone-maps with its own knee
  curve, knee at 0.75 × SDR white by default and adjustable per output
  (D-2.5).
- The core processes one image at a time with all threads: about 7 s and
  1.2–1.6 GB per 36 MP HDR photo for three outputs (D-1.7).

### Linux (Wayland, KDE Plasma)

- The image preview is a **`wl_subsurface` under the Qt window**, in
  **synchronised mode** so that it resizes with the parent.
- The subsurface is tagged with **`wp_color_management_v1`** (an image
  description for the image's colour space: its transfer function, sRGB, PQ
  or HLG, and its primaries, see section 2). KWin supports the final
  protocol since Plasma 6.3.
- **[verify]** Which primaries KWin accepts: the named ones (sRGB, Adobe RGB,
  Display P3, BT.2020), custom primaries (`set_primaries`), and ICC-based
  image descriptions. If custom primaries aren't accepted, the preview
  converts the image to primaries that are.
- When the layout changes, the subsurface is moved **in the same commit as
  the parent**; otherwise it lags behind or tears during resizes.
- Kinoteka's Linux prototype already proved a colour-managed video subsurface
  under a Qt Quick window on KDE. Its findings apply here
  (`../kinoteka/docs/prototype/linux-prototype-report.md`).
- **[verify]** Which buffer path to use for a still image: `wl_shm` with a
  16-bit or FP16 format (if KWin advertises one), or a GPU buffer (Vulkan or
  EGL/dmabuf).

### Windows 11

Settled by the [Windows preview prototype](prototype/preview-windows-report.md)
(D-4):

- The preview is a **child HWND per area with a flip-model DXGI swapchain**
  in **`R16G16B16A16_FLOAT` scRGB**. HDR10 and DirectComposition weren't
  needed. It works with Windows HDR on and off.
- scRGB is scene-referred: 1.0 = 80 nits. Working values are scaled by
  `sdrWhiteLevel / 80`; with HDR off Windows reports 80 nits, so the scale
  is 1.0.
- scRGB uses BT.709 primaries with values below 0 and above 1, so an image
  with any primaries (wider ones included) is converted into it for display
  without clipping its gamut.
- **The SDR white level** comes from `DisplayConfigGetDeviceInfo`
  (`DISPLAYCONFIG_SDR_WHITE_LEVEL`), **the peak and HDR on or off** from
  `IDXGIOutput6::GetDesc1`. Changes arrive as WinRT
  `AdvancedColorInfoChanged` (HDR on or off, and the only signal of the
  SDR brightness slider), `WM_DISPLAYCHANGE` (HDR on or off) and
  `WM_WINDOWPOSCHANGED` (another display).
- The "airspace" problem from Kinoteka applies: Qt content can't be drawn
  over a native child surface, so popups that overlap the preview must be
  their own windows (`Popup.Window`).

---

## 4. Proposed architecture

**Core idea:** a Rust core that does all image work and can run without a UI
(a CLI uses it for testing), a Qt Quick UI on top of it, and an image
preview in its own native surface with its own colour space, separate from
the SDR UI.

```
┌──────────────── Main window (Qt Quick / QML, SDR sRGB) ────────────────┐
│  File list, output settings, progress …                                │
│  ┌─────────────── Preview surface (native) ───────────────┐            │
│  │  Linux:   wl_subsurface, synchronised, tagged with      │            │
│  │           wp_color_management_v1                        │            │
│  │  Windows: DirectComposition visual / child HWND,        │            │
│  │           DXGI FP16 scRGB swapchain                     │            │
│  └─────────────────────────────────────────────────────────┘            │
└────────────────────────────────────────────────────────────────────────┘
```

### Stack

- **Rust** for the core: the job model, the processing pipeline, settings.
- **libvips 8.19.0** through **rs-vips 0.8.0** for image processing.
- **CXX-Qt** (KDAB) for the Rust ↔ Qt/QML bridge.
- **Qt Quick / Qt Quick Controls** for the UI, in the platform style (as in
  Kinoteka, not Kirigami).
- A **CLI** on the same core, used first to test that resizing and
  conversion are correct, and kept afterwards for automated tests.

---

## 5. Work order

1. **Rust core with a CLI**, to test that resizing and conversion are correct.
2. **Image rendering prototypes** for Windows and Linux, to test the approaches
   in section 3.
3. **HDR PNG prototype**: what non-compliant HDR PNGs (DaVinci Resolve and
   others) get wrong, and how to repair them.
4. **Qt UI** on top of the Rust core.
5. **Finish the MVP.**
6. **Plan post-MVP work.**

---

## 6. Owner decisions so far (2026-12-14)

These move into the vision (`product/vision.md`) and, later, into
requirements.

- **Users:** photographers (Lightroom, DaVinci Resolve) and gamers with HDR
  PNG screenshots; both sometimes convert phone photos.
- **HDR → SDR:** tone mapping is an option.
- **PQ/HLG → gain map JPEG:** Light Accretor creates the SDR base image and
  the gain map (AVIF, JPEG XL and PNG sources usually have no gain map).
- **HDR results:** the user chooses PQ or HLG; **HLG is the default** (a
  relative transfer function suits images better than absolute PQ).
- **PQ ↔ HLG conversion:** supported.
- **Resizing:** fit, crop and resize options are all user-selectable; no
  enlargement.
- **Metadata and output naming/folders:** controlled in the UI. Overwriting
  an existing file asks the user to confirm.
- **Preview:** the source and the result are both visible; the UI layout is
  decided later.
- **Profiles:** named, saved sets of outputs (for example blog thumbnails plus
  full-size images, social media, printing). There are no special kinds of
  profile: a print output is an ordinary SDR output with a DPI setting.
- **HEIF:** not supported, because of HEVC patent licensing in an open-source
  app; reconsidered only if its legal status becomes clear.
- **UI layout:** discussed when the UI work starts.

## 7. Open questions

Settled by the libvips feasibility check (2026-12-15):

- **Tone mapping method:** the core's own knee curve, knee at 0.75 by
  default and adjustable per output (owner decision, D-2.5).
- **Bundling libvips:** the application bundles libvips and its codec
  libraries on Linux too, built from pinned sources (owner decision,
  D-1.2).
- **Gain map JPEG → PQ/HLG:** the file's full boost by default (owner
  decision, D-2.7).
- **Default resize kernel for HDR:** mitchell (owner decision, D-2.4).

Settled by the [MVP](product/mvp.md) (2026-12-15):

- **Headroom setting for gain map JPEG → PQ/HLG:** not in the MVP; the
  file's full boost only (owner decision).
- **Resampling kernels:** mitchell only in the MVP; a kernel choice is
  deferred (owner decision).
- **HDR JPEG XL with custom primaries:** left out; an HDR result of a source
  with primaries other than Display P3 or BT.2020 is converted to BT.2020
  (MVP, area 1, _my call_).
- **Packaging formats:** an NSIS installer and an MSIX package on Windows,
  an AppImage and a Flatpak on Linux, as in Kinoteka (owner decision).

Still open:

- The gain map's resolution and filtering when the core makes one (D-2.6),
  for REQ-HDR.
- The pinned versions of the bundled codec libraries, for REQ-PKG.
- The libvips issues (LV-1 to LV-23): analyse and report upstream.

---

## 8. Dev environment

- Fedora 45, KDE Plasma (Wayland), HDR enabled.
- Windows 11 dual-boot.
- **[verify]** Same machine and shell as for Kinoteka (Fish on Linux: keep
  scripts POSIX `sh`).

---

## 9. References

- libvips: https://www.libvips.org/
- rs-vips: https://crates.io/crates/rs-vips
- CXX-Qt: https://github.com/KDAB/cxx-qt
- Wayland `color-management-v1`:
  https://wayland.app/protocols/color-management-v1
- PNG specification (third edition, `cICP`): https://www.w3.org/TR/png-3/
- Ultra HDR image format:
  https://developer.android.com/media/platform/hdr-image-format
- DirectComposition:
  https://learn.microsoft.com/en-us/windows/win32/directcomp/directcomposition-portal
- Kinoteka prototype reports: `../kinoteka/docs/prototype/`
