# Architecture decisions

> Status: **Draft**

This document records product and technical decisions that shape the
architecture but are not yet written up as requirements. Each decision will
later move into a requirement (or into the architecture itself); until then,
this document is the source of truth for it.

Decisions are numbered **D-x.y** so that requirements and the architecture can
cite them. Decisions marked _(My call.)_ were proposed during discussion and not
explicitly confirmed; they can be revisited cheaply.

The evidence for D-1 to D-3 is in the
[libvips feasibility report](../prototype/libvips-feasibility-report.md);
LV-n and RV-n are the problems in
[libvips-issues.md](../prototype/libvips-issues.md). The evidence for D-4
is in the preview prototype reports.

## D-1: Image library

- **D-1.1** The core does decoding, resizing, colour conversion between
  standard encodings, and encoding with **libvips 8.19.0** through
  **rs-vips 0.8.0**, and does in Rust only what libvips can't (D-1.4).
  (Feasibility check, 2026-12-15.)
- **D-1.2** **Where libvips comes from:**
  - **Windows:** the official build, `vips-dev-x64-all-8.19.0.zip` from
    `libvips/build-win64-mxe`, pinned by SHA-256. It has libjxl 0.13.0,
    libheif 1.23.7 with aom only (no HEVC), libultrahdr 2.0.2, libpng,
    mozjpeg and libwebp. Its JPEG XL support is a module DLL
    (`bin/vips-modules-8.19/`), which packaging must keep.
  - **Linux:** **the application bundles libvips and its codec libraries**,
    built from pinned sources, rather than using the distribution's
    packages. Fedora 45, for example, has libvips 8.18.3 and libjxl 0.11.2,
    and that libjxl breaks lossy JPEG XL (LV-23). The pins should match the
    Windows build: libjxl 0.13 or later, libheif with AV1 only, and
    libultrahdr 2.0.2. (Owner decision, 2026-12-15.)
- **D-1.3** **Linking:**
  - On Windows, the core's `build.rs` links `libvips.lib` plus `libglib-2.0`
    and `libgobject-2.0`, because rs-vips links only libvips (RV-1).
  - On Linux, `build.rs` uses `pkg-config` with the bundled prefix.
- **D-1.4** **What libvips does, and what the core writes itself:**

  | libvips (through rs-vips) | The core, in Rust |
  | --- | --- |
  | Loading and saving all five formats; `uhdrload` / `uhdrsave` packaging | Reading the `cicp` tag of an ICC profile (DaVinci Resolve PNGs) |
  | `CICP2scRGB` / `scRGB2CICP` for H.273 encodings, `icc_import` for ICC-only sources | The matrices and the PQ curve for HDR with custom primaries (LV-5) |
  | `resize`, `extract_area`, `smartcrop`, `autorot` | Tone mapping (D-2.5) |
  | `thumbnail_image` for gain map JPEGs (it resizes the gain map too) | Making gain maps, and applying them for a given headroom (D-2.6, D-2.7) |
  | `UHDR2scRGB` at full boost | Measuring the source's peak; reading the JPEG XL intensity target (LV-11) |
  | Metadata: `keep`, and removing single fields | Adding XMP where libvips loses it (D-3.3) |

  (Feasibility check, 2026-12-15.)
- **D-1.5** **Workarounds for libvips 8.19.0**, until upstream fixes them
  (each with an LV number):
  - JPEG XL is saved at 16 bit or float, never 10 or 12 (LV-1).
  - Float input with PQ or HLG CICP is quantised to 16 bit before
    `CICP2scRGB` (LV-2).
  - The CICP fields are always set on the image, never passed to
    `CICP2scRGB` as options (LV-3).
  - A CICP value of 2 ("unspecified") means the core falls back to the ICC
    profile (LV-4).
  - Display P3 for JPEG and WebP is embedded as a full Display P3 profile,
    not libvips' built-in `p3` (LV-7).
    - Lossy AVIF gets matrix coefficients 9 (BT.2020) or 1 (BT.709), so it's
    coded as YCbCr (LV-8).
  - `heifsave` gets the aom encoder explicitly.
  - HDR results are clipped to their gamut before `scRGB2CICP`, which
    clips HLG only after the inverse OOTF (LV-6). (Part 1, 2026-12-16.)
  - 10- and 12-bit AVIF is scaled to the full 16-bit range after
    `heifload`, and scaled before `heifsave` so that its truncation stores
    the nearest code (LV-24). (Part 1, 2026-12-16.)

  (Feasibility check, 2026-12-15.)
- **D-1.6** **rs-vips:** metadata is changed only on a fresh `copy()`,
  never on an operation's result, which may be a shared, cached image
  (RV-2). (Feasibility check, 2026-12-15.)
- **D-1.7** **Batch processing:**
  - The core processes **one source image at a time, with all threads**
    (libvips' concurrency and the core's own Rust threads), and keeps the
    decoded image lazy (no `copy_memory`).
  - Parallel images would multiply the 1.2–1.6 GB peak per 36 MP image
    without being faster.
    - On Linux, the core limits glibc's malloc arenas (`MALLOC_ARENA_MAX=2`
    cut the peak by 0.3–0.5 GB at the same speed) or uses another
    allocator; it's measured again in the core.
    - Part 1 sets the limit in `init()`, before libvips starts its threads,
    with `mallopt(M_ARENA_MAX, 2)`, unless `MALLOC_ARENA_MAX` is already
    set (so a measurement can override it).
  - Measured with the core (Fedora 45 in WSL 2, 20 threads, the pinned
    libraries, 2026-12-16): S13 (36 MP) written as an HLG PNG, an HLG AVIF,
    a PQ JPEG XL and a PQ AVIF with a long edge of 2000, three runs each.
    glibc's default (`MALLOC_ARENA_MAX=160`, 8 per core): peak 3.1–3.4 GB,
    16.4–16.7 s. The core's two arenas: peak 2.1–2.6 GB, 15.9–16.1 s
    (`MALLOC_ARENA_MAX=2` from the environment: 2.0 GB, the same). Two
    arenas stay: 0.6–1.4 GB less at the same speed.

  (Owner decision, 2026-12-15.)

## D-2: HDR handling

- **D-2.1** **Working colour space:** linear scRGB float (BT.709 primaries,
  values below 0 and above 1 allowed), with **1.0 = SDR white = 203 nits**
  (ITU-R BT.2408), which is libvips' scale. Every source is decoded into it
  before resizing or tone mapping, and every result is encoded from it.
  (Feasibility check, 2026-12-15.)
- **D-2.2** **Reference levels:**
  - PQ is decoded and encoded with 203 nits as SDR white.
  - HLG uses the BT.2100 OOTF for a 1000-nit display (system gamma 1.2), so
    HLG results clip above 1000 nits.

  Both are what libvips does; the core's own colour maths uses the same.
  (Feasibility check, 2026-12-15.)
- **D-2.3** **Recognising HDR and the colour encoding of a source**, in
  order:
  1. the `cicp-*` fields, when no value is 2 ("unspecified");
  2. the `cicp` tag inside the ICC profile (DaVinci Resolve PNGs and other
     non-compliant HDR PNGs);
  3. the ICC profile itself (Adobe RGB, custom primaries; PQ recognised by
     its `cicp` tag or libjxl's `…_PeQ` profile name);
  4. a gain map (`uhdrload`);
  5. otherwise sRGB.

  (Feasibility check, 2026-12-15.)
- **D-2.4** **Resizing** is done with `resize` on the scRGB image, after
  `autorot`:
  - The default kernel for HDR is **mitchell**: sharper kernels ring below
    black next to bright highlights. Which kernels to offer is for the
    requirements. (Owner decision, 2026-12-15.)
  - Light Accretor never enlarges. An image smaller than a "fill" target is
    left unchanged rather than cropped to the target's shape. (Owner
    decision, 2026-12-15.)
- **D-2.5** **Tone mapping** (HDR → SDR, and the base image of a gain map
  JPEG) is the core's own:
  - The curve: a **knee curve on max(R,G,B)** that keeps hue. It's the
    identity up to the knee, then an extended Reinhard roll-off that maps
    the source's peak to SDR white.
  - **The knee is at 0.75 × SDR white by default**, and an output setting
    lets the photographer move it. (Owner decision, 2026-12-15.)
  - **The source's peak**, in order: MaxCLL (`clli-*`), the JPEG XL
    intensity target, a gain map's `hdr-capacity-max`, or the 99.9th
    percentile of max(R,G,B), measured on the full-size image. (Owner
    decision, 2026-12-15.)
  - Colours outside the target's gamut are clipped. Gamut mapping is a
    later question.
- **D-2.6** **Creating a gain map JPEG:** the core makes the base image
  and the gain map itself, and `uhdrsave` only packages them:
  - The base image is the tone-mapped image (D-2.5) in **Display P3, 8
    bit**, with a full Display P3 profile.
  - The gain map has **3 bands**, because a 1-band gain map can't restore
    colours clipped in the base.
  - `max_content_boost` and `hdr-capacity-max` are set from the source's
    peak.
  - libultrahdr's own path isn't used: its base image is dark, its gain map
    always spans 49×, and it's BT.709 only (LV-16).
  - The gain map's resolution and filtering are for the core: half
    resolution, point-sampled, lost a third of the peak in Task 9. Settled
    by [REQ-HDR-004](../requirements/hdr.md#req-hdr-004-pq-or-hlg--gain-map-jpeg):
    full resolution, no filtering (owner decision, 2026-12-15).

  (Feasibility check, 2026-12-15.)
- **D-2.7** **Gain map JPEG → PQ/HLG** applies the gain map with the
  **file's full boost** (its `hdr-capacity-max`) by default: that's the
  rendition its author made. The core applies gain maps itself (ISO
  21496-1 weight), so a headroom setting and the preview's display headroom
  use the same code. (Owner decision, 2026-12-15.)
- **D-2.8** **Encoding HDR results:**
  - PNG 16 bit with `cICP`.
  - AVIF 10 or 12 bit with `nclx`.
  - JPEG XL 16 bit with an enum colour encoding.
  - Before saving, the core removes the source's ICC profile (and the
    `clli-*` fields if the brightness changed) and sets all four `cicp-*`
    fields itself. libvips carries the source's colour metadata through
    conversions (LV-13), and a lossy JPEG XL tagged with an ICC profile
    loads wrong (LV-23).
  - HDR JPEG XL with custom primaries needs a structured colour encoding,
    which libvips can't write (LV-5). It's left out until the core can
    write one.

  (Feasibility check, 2026-12-15.)

## D-3: Metadata and orientation

- **D-3.1** **The core applies `autorot` before saving** and writes
  orientation 1. JPEG XL ignores EXIF orientation (LV-14), and every other
  format comes out sideways once EXIF is dropped. (Feasibility check,
  2026-12-15.)
- **D-3.2** **Metadata is controlled by removing single fields before
  saving.** libvips rebuilds EXIF from the `exif-ifdN-*` fields, so the core
  can:
  - strip GPS (`exif-ifd3-*`) or single tags while the rest of EXIF stays;
  - cut EXIF down to the resolution alone for a DPI-only output;
  - drop the embedded thumbnail (`jpeg-thumbnail-data`).

  `keep` then picks the kinds of metadata (EXIF, XMP, IPTC, ICC). Some
  format limits stay:
  - IPTC exists only in JPEG.
  - DPI needs EXIF in every format but PNG (LV-22).
  - A JPEG's stale Photoshop APP13 block is dropped unless IPTC is kept.

  (Feasibility check, 2026-12-15.)
- **D-3.3** **Where libvips loses XMP, the core adds it itself:**
  - Gain map JPEGs lose XMP on load (LV-9). The core reads the source's XMP
    itself.
  - On save, `uhdrsave` with libultrahdr 2.0.2 drops XMP (LV-21). The core
    inserts it into the finished file, merged with libultrahdr's `hdrgm`
    XMP.

  `uhdrsave` is always called with `keep` including `Gainmap`, since it
  fails otherwise (LV-21). (Owner decision, 2026-12-15.)
- **D-3.4** Before saving a JPEG, the core **flattens transparency onto a
  background colour** that the output sets. `jpegsave` silently flattens
  onto black (LV-15). An SDR JPEG output is always encoded to 8-bit sRGB (or
  its ICC target) first, so that `jpegsave` doesn't turn it into a gain map
  JPEG (LV-20). (Owner decision, 2026-12-15.)

## D-4: Preview

The evidence is in the
[Windows](../prototype/preview-windows-report.md) and
[Linux](../prototype/preview-linux-report.md) preview prototype reports.

- **D-4.1** **On Windows, each preview area is a child HWND with its own
  flip-model DXGI swapchain**, `R16G16B16A16_FLOAT` in scRGB
  (`DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709`), with one Direct3D 11 device
  for both areas. No DirectComposition visual and no HDR10 format. The
  child window passes the mouse to Qt (`HTTRANSPARENT`) and never erases
  its background. (Windows prototype, owner's check, 2026-12-18.)
- **D-4.2** **The core resizes, the GPU copies:** each area gets its image
  fitted by the core to the area's size in device pixels (mitchell, in
  linear light, D-2.4), never enlarged, and drawn 1:1. During a live
  resize the compositor stretches the old image; the core fits again once
  the layout has been still for 150 ms. _(My call.)_
- **D-4.3** **Display values on Windows:** the SDR white level from
  `DisplayConfigGetDeviceInfo` (`GET_SDR_WHITE_LEVEL`), the peak and
  whether HDR is on from `IDXGIOutput6::GetDesc1`, for the monitor of the
  window. The scRGB value is the working value × SDR white level / 80;
  with HDR off Windows reports 80 nits, so the scale is 1.0 and the
  headroom 1.0. Values above the peak are left to the display (MVP area 7).
  (Windows prototype, 2026-12-18.)
- **D-4.4** **Changes on Windows** are noticed through WinRT
  `AdvancedColorInfoChanged` (from `GetForMonitor`, with a
  `DispatcherQueue` on the GUI thread), `WM_DISPLAYCHANGE` and a change of
  monitor on `WM_WINDOWPOSCHANGED`, received by subclassing the top-level
  window; the values are read again 200 ms after the last event. _(My
  call.)_ The SDR brightness slider sends only the WinRT event, so it is
  required, not optional. (Windows prototype, owner's log, 2026-12-18.)
- **D-4.5** **Gain map JPEGs are shown at the display's headroom** (peak /
  SDR white level), source images and results alike, with the core's
  `gainmap::weight` and `gainmap::apply` (D-2.7), rendered again when the
  headroom changes. The core gets a public rendition at a given headroom
  for this (REQ-PREV). (Windows prototype, owner's check, 2026-12-18.)
- **D-4.6** **Around the surface:** popups and menus that may overlap the
  preview are `Popup.Window` (combo box popups included); the native
  surfaces are released in `onClosing`, before Qt destroys their parent
  window (Kinoteka, problem 5). (Windows prototype, 2026-12-18.) A context
  menu's parent is a 1×1 item moved to the click: on Wayland Qt opens a
  `Popup.Window` menu at the bottom left of its parent item, whatever
  position it is given. (Linux prototype, 2026-12-21.)
- **D-4.7** **On Linux, each preview area is a synchronised `wl_subsurface`**
  of Qt's window with an empty input region, a `wp_viewport` for 1:1 pixels
  at fractional scales, and `wl_shm` buffers in `Abgr16161616f`: the same
  linear scRGB as on Windows, with no GPU context. D-4.2, D-4.5 and D-4.6
  apply here too. (Linux prototype, 2026-12-21.)
- **D-4.8** **Each image declares its own peak to the compositor.** The
  surface is described by parameters: `ext_linear`, sRGB primaries, 0–80
  nits with reference white 203, BT.2020 mastering primaries, and the
  image's brightest value as mastering maximum and max CLL.
  `create_windows_scrgb` isn't used: it can't declare a peak, and KWin 6.8
  then clamps the image at SDR white. (Linux prototype, matches mpv by the
  owner's eye, 2026-12-21.)
- **D-4.9** **Display values on Linux:** the SDR white level (reference
  luminance) and the peak (target maximum luminance) come from
  `wp_color_management_surface_feedback_v1` of the top-level window's
  surface, and `preferred_changed2` announces changes. They only set the
  headroom: working 1.0 is always written as 203 nits, and KWin maps it to
  the user's SDR white level. (Linux prototype, 2026-12-21.)
- **D-4.10** **The preview is compared with mpv on Linux and with Chrome on
  Windows.** Chrome 157 clamps HDR highlights at SDR white on KWin 6.8, and
  Firefox 162 doesn't tag its window for HDR. Images with custom primaries
  (S12) are compared with the samples they were made from: mpv reads them
  as BT.2020. (Owner decision, 2026-12-21; S12 is _my call_.)

## Consequences for the architecture

- The core's pipeline per source image is:
  1. **load** (libvips);
  2. **identify the colour encoding** (D-2.3), with the core's own ICC
     `cicp` reader;
  3. **decode to scRGB** (libvips, with the core's own maths for custom
     primaries);
  4. **`autorot`, resize and crop** (libvips);
  5. **per output:** tone map, make the gain map, set the colour encoding
     and metadata (the core, over a memory buffer where libvips has no
     operation);
  6. **encode** (libvips), plus XMP insertion for gain map JPEGs.
- The core has a small colour module of its own: primaries matrices,
  PQ/HLG, ICC `cicp` tag parsing, ISO 21496-1 gain maps and tone curves. The
  spike's `colour.rs`, `icc.rs`, `gainmap.rs` and `tonemap.rs` are its
  starting point, and its `refs.rs` / `roundtrip.rs` reference images and
  ΔE ITP comparison become the core's test fixtures.
- Packaging builds libvips and its codecs from pinned sources on Linux
  (D-1.2), so the Linux build takes its libvips prefix from the
  environment (`LIBVIPS_DIR`), with the prefix that
  `scripts/build-linux-deps.sh` builds from `third_party/libvips.toml` as
  the default (REQ-REL-002, REQ-REL-003).
- Batches run one source image at a time (D-1.7), so the batch runner is
  sequential over images and parallel inside libvips and the core's
  per-image work.
