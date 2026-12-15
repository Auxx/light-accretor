# Product vision

> Status: **Draft**

This document describes the product's purpose, its users, its goals and its
long-term direction. Requirements, the MVP and the architecture build on it.

Points marked _(My call.)_ were proposed while writing and not explicitly
confirmed by the owner; they can be revisited cheaply.

## Problem

HDR photos and screenshots can now be shown on the web: browsers display PQ
and HLG images in AVIF, JPEG XL and PNG, and JPEGs with gain maps. Getting
images into that shape is still hard:

- Batch image tools resize and convert, but usually write 8-bit SDR files.
  The HDR signal is lost, or the file keeps HDR pixels but loses the tags
  that tell the browser how to show them.
- The tools that do write HDR correctly (photo editors, command-line tools
  with the right flags) export one image at a time, or need expert knowledge
  of transfer functions, CICP and gain maps.
- Some applications write HDR files that browsers show wrongly. DaVinci
  Resolve, for example, writes HDR PNGs that don't follow the PNG
  specification.
- Few image viewers show HDR correctly on Linux (Wayland), so there's no easy
  way to check the result before publishing it.

**Light Accretor turns a folder of HDR or SDR images into correct,
web-ready files in one step, using saved profiles, and shows the source and
the result correctly on both SDR and HDR displays, on Windows and Linux.**

## Users

### The HDR photographer

- **Role:** a photographer who edits in Adobe Lightroom or DaVinci Resolve
  and publishes HDR photos on a blog, a portfolio or social media.
- **Technical level:** knows what HDR is and has an HDR display; doesn't
  want to learn libvips or ImageMagick flags.
- **Primary use:** export a set of photos once, then produce several
  renditions from it: thumbnails and full-size images for a blog, square
  crops for social media, SDR versions for places that don't show HDR.
- **What disappoints them today:** every target needs its own export with
  its own settings, and HDR is lost or shown wrongly along the way.

### The HDR gamer

- **Role:** a PC gamer who takes HDR screenshots (PNG) and shares them.
- **Technical level:** comfortable installing apps, not interested in colour
  science.
- **Primary use:** shrink a batch of large HDR screenshots into files that
  are small enough to upload and still look right, in HDR where the site
  supports it and tone-mapped to SDR where it doesn't.
- **What disappoints them today:** HDR screenshots look washed out or
  over-bright once they're shared, and converting them keeps the size but
  loses the HDR.

Both users sometimes convert photos taken with a mobile phone (gain map JPEG
or AVIF). Phone photos saved as HEIF have to be exported to a supported format
first (see the non-goals).

### What this means for the design

- **Profiles** are central: a user sets up their outputs once and reuses
  them for every batch.
- Sensible HDR defaults that a non-expert can trust (HLG for new HDR files,
  tone mapping when the target is SDR), with the details available to those
  who want them.
- The user can see the source and the result side by side, on an HDR display
  as well as an SDR one, before writing anything.
- Windows and Linux get the same features and behaviour.

## Goals

### 1. HDR survives resizing and conversion

An HDR image stays HDR whenever the output format supports it, and the output
file is tagged so that browsers show it as intended. Resizing doesn't clip
highlights or shift colours.

### 2. Every conversion between HDR and SDR is supported

- **HDR to SDR:** tone mapping, for SDR-only formats (WebP) and whenever the
  user wants an SDR file.
- **HDR to gain map JPEG:** Light Accretor creates the SDR base image and the
  gain map from a PQ or HLG source, because AVIF, JPEG XL and PNG sources
  usually come without a gain map.
- **Gain map JPEG to PQ or HLG:** the HDR rendition is written as PQ or HLG.
- **PQ and HLG:** the user chooses the transfer function of each HDR output;
  **HLG is the default**, because as a relative transfer function it suits
  images better than the absolute PQ. Converting between PQ and HLG is
  supported.

### 3. Profiles make repeated work one step

A profile is a named, saved set of outputs, each with its own format, size,
fit or crop, HDR handling, DPI, metadata and naming. Running a profile on a
batch produces every output for every image: for example, thumbnails and
full-size images for a blog, or a set for social media or printing.

There are no special kinds of profile. A print output, for example, is an
ordinary SDR output with the DPI the user sets.

### 4. A correct preview on SDR and HDR displays

The source image and the result are shown with correct colours and
brightness on an SDR display and on an HDR display, on Windows 11 and on
Linux (Wayland, KDE Plasma).

### 5. Files that follow the specifications

Light Accretor writes only the formats that web browsers support (PNG, JPEG,
JPEG XL, AVIF, WebP), and every file it writes follows its format's
specification. It also reads HDR files that don't (for example HDR PNGs from
DaVinci Resolve) and writes correct versions of them.

### 6. The same app on both platforms

The UI, profiles, options and results are the same on Windows and Linux.
Platform differences stay inside the preview.

## Non-goals

- **Image editing.** No colour grading, exposure changes, retouching or
  filters. Light Accretor resizes, crops to fit, and converts.
- **Enlarging images.** Images are only made smaller or kept at their size;
  there is no upscaling.
- **Formats that browsers can't display** (EXR, TIFF, camera RAW) as input
  or output.
- **A photo library.** Light Accretor processes the files it's given; it
  doesn't catalogue them. _(My call.)_

- **HEIF** (HEIC), as input or output. libvips doesn't ship HEVC support
  because of patent licensing, and Light Accretor will be open source. HEIF
  is reconsidered only if its legal status for an open-source app becomes
  clear. (Owner decision, 2026-12-14.) AVIF isn't affected: it uses AV1,
  which is royalty-free.

### Not now, maybe later

- macOS. _(My call.)_
- X11 sessions on Linux. _(My call.)_
- Shipping the CLI as a supported product, beyond its use for testing.
  _(My call.)_

## Open questions

- **UI structure.** How the file list, profiles, source and result previews
  fit into the window is decided when the UI work starts, after the rendering
  prototypes.
