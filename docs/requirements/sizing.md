# Sizing

> Status: **Approved** (owner, 2026-12-15)

This file covers how an output's size is applied to a source image: the
**fit** setting, how the result's size is worked out, the crop anchor, and
how the core resizes HDR images without losing highlights. It is MVP area 3,
[Sizing](../product/mvp.md#3-sizing-req-size). Checks use the method and the
ΔE ITP limits in [REQ-FMT](formats.md#how-conversions-are-checked).
Orientation, which comes before any fit, is
[REQ-META-005](metadata.md#req-meta-005-orientation).

Points marked _(My call.)_ come from the MVP with that mark or were decided
while writing this file.

## REQ-SIZE-001: Fit

The **fit** is an output setting. It is one of:

| Fit | Values | The result |
| --- | --- | --- |
| **None** (the default) | – | keeps the source's size: format conversion only |
| **Fit inside a box** | width and height in pixels; one of them may be left empty | the largest size that fits inside the box, keeping the aspect ratio; an empty side doesn't limit |
| **Long edge** | a length in pixels | the longer side gets that length |
| **Percentage** | 1–100 % | both sides scaled by the percentage |
| **Fill an exact size and crop** | width and height in pixels, both required; an anchor (REQ-SIZE-003) | covers the size, then crops what lies outside it |

Lengths are whole numbers from 1 to 65535; a percentage is a whole number
from 1 to 100. A box with both sides empty, a fill with one side empty, or a
value outside its range is an error that names the setting. There is no
smart (attention-based) crop in the MVP (MVP, out of scope).
_(My call: None as the default, whole numbers, the ranges.)_

**Acceptance criteria**

- **AC-SIZE-001.1** An output with no fit set writes S10 at 3072×4080 and S7
  at 3840×2160.
- **AC-SIZE-001.2** A box with both sides empty, a fill 500×(empty), a long
  edge 0, a percentage 0 and a percentage 101 are each an error that names
  the setting, and no result is written.

## REQ-SIZE-002: The result's size

The fit applies to the **upright** source size w×h, after orientation
(REQ-META-005). The core works out a scale s:

| Fit | Scale |
| --- | --- |
| None | 1 |
| Box W×H | min(W/w, H/h, 1), an empty side counting as no limit |
| Long edge N | min(N / max(w, h), 1) |
| Percentage P | P / 100 |
| Fill W×H | min(max(W/w, H/h), 1) |

The scaled size is round(w·s) × round(h·s), rounding halves up, and at least
1×1; the side that the fit sets comes out at exactly the target (a box of
1000 wide gives exactly 1000, never 999). A fill then crops the scaled image
to min(W, w′) × min(H, h′) at its anchor.

**Never enlarges** (vision, non-goals; D-2.4). An image smaller than the
target keeps its size. An image smaller than a fill target on both sides is
left unchanged, not cropped to the target's shape (owner decision, D-2.4).
An image smaller than a fill target on one side only is not scaled, and is
cropped on the other side to the target's length (a 1000×300 image filled to
500×500 gives 500×300). (Owner decision, 2026-12-15.)

When s is 1 and nothing is cropped, the pixels aren't resampled at all: the
result holds the source's pixels, only re-encoded. _(My call.)_

**Acceptance criteria**

- **AC-SIZE-002.1** The core gives these result sizes (the first four rows of
  S7, S10 and S14 are the sizes the feasibility check found, Task 6):

  | Fit | S7, 3840×2160 | S10 rotated, upright 4080×3072 | S14, 24×24 | 24×12 (S14 cropped in the test) |
  | --- | --- | --- | --- | --- |
  | Box 1000×1000 | 1000×563 | 1000×753 | 24×24 | 24×12 |
  | Long edge 1000 | 1000×563 | 1000×753 | 24×24 | 24×12 |
  | 25 % | 960×540 | 1020×768 | 6×6 | 6×3 |
  | Fill 500×500 | 500×500 | 500×500 | 24×24 | 24×12 |
  | Box 1000×(empty) | 1000×563 | 1000×753 | 24×24 | 24×12 |
  | Box (empty)×500 | 889×500 | 664×500 | 24×24 | 24×12 |
  | Long edge 5000 | 3840×2160 | 4080×3072 | 24×24 | 24×12 |
  | Fill 1000×300 | 1000×300 | 1000×300 | 24×24 | 24×12 |
  | Fill 12×12 | 12×12 | 12×12 | 12×12 | 12×12 |
  | Fill 20×500 | 20×500 | 20×500 | 20×24 | 20×12 |
  | None | 3840×2160 | 4080×3072 | 24×24 | 24×12 |

- **AC-SIZE-002.2** S7 with no fit and with a box larger than the image
  gives results whose pixels match S7's decode within the **Exact** limit
  (lossless 16-bit PNG), which shows they weren't resampled.
- **AC-SIZE-002.3** A 1000×300 image filled to 500×500 gives 500×300, and a
  300×200 image filled to 500×500 gives 300×200.

## REQ-SIZE-003: Crop anchor

A fill crops at its **anchor**: the **centre** (the default), or one of the
eight edges and corners: top left, top, top right, left, right, bottom
left, bottom, bottom right (owner decision, MVP area 3). On each side that
is cropped, the anchor keeps the start (left, top), the middle, or the end
(right, bottom) of the scaled image; the middle is offset by
floor((w′ − W) / 2). The anchor's other half doesn't matter on a side that
isn't cropped: with a landscape image filled to a square, "top left",
"left" and "bottom left" give the same result. _(My call for the
rounding.)_

**Acceptance criteria**

- **AC-SIZE-003.1** A 2000×1000 horizontal ramp (value = x / 1999) filled to
  500×500 gives, for the anchors left, centre and right, a result whose
  first column matches the scaled ramp at x = 0, 250 and 500 (of 1000).
- **AC-SIZE-003.2** A 1000×2000 vertical ramp filled to 500×500 gives, for
  the anchors top, centre and bottom, a result whose first row matches the
  scaled ramp at y = 0, 250 and 500.
- **AC-SIZE-003.3** On the 2000×1000 ramp, the anchors top left, left and
  bottom left give identical results, and so do top, centre and bottom, and
  top right, right and bottom right.

## REQ-SIZE-004: Resizing in linear light

The core resizes in linear light, on the scRGB float image (D-2.1), after
orientation, with libvips' `resize` and the **mitchell** kernel, and crops
with `extract_area` (D-2.4). It passes separate horizontal and vertical
scales so that the result has exactly the size of REQ-SIZE-002. Values above
SDR white survive, fine detail keeps its average brightness, and bright
highlights don't ring below black, which the sharper kernels do (Task 6).
`thumbnail` is not used for this, since it isn't HDR-safe (LV-19).

_Limited:_ there is no kernel setting (MVP area 3).

**Acceptance criteria**

- **AC-SIZE-004.1** The `highlights` reference (an 8×8 square and a 1-pixel
  line at 10× SDR white on 0.18 grey) resized to 0.5 and 0.3: the darkest
  pixel next to a highlight is at least 0.05 (measured 0.06 and 0.11 with
  mitchell; lanczos3 gives −0.48), and the brightest pixel is at least 9.
- **AC-SIZE-004.2** The `detail` reference resized to 0.5, 0.3 and 0.125:
  each quadrant's average brightness is within 0.5% of the source's (lines,
  checkerboard, zone plate), and no value is NaN or infinite.
- **AC-SIZE-004.3** S7 with a long edge of 1000, written as a 16-bit PQ PNG,
  peaks above 2× SDR white (max(R,G,B) of the decoded result), as the source
  does.
- **AC-SIZE-004.4** The same `detail` reference resized as 16-bit PQ values
  instead of linear light loses more than 20% of a quadrant's brightness,
  which shows the check can fail.

## REQ-SIZE-005: Transparency when resizing

An image with transparency is resized with premultiplied alpha: the colour
is multiplied by alpha before resizing and divided by it afterwards, in
linear light, so that the colour of fully transparent pixels doesn't bleed
into the edges. _(My call; the MVP doesn't say, and `resize` doesn't do it
by itself.)_

**Acceptance criteria**

- **AC-SIZE-005.1** A 64×64 image whose left half is opaque red and whose
  right half is fully transparent green, resized to 50%: every pixel with an
  alpha of at least 1/255 has a green value of at most 1% of its red.
- **AC-SIZE-005.2** S14 resized to 25% and written as a lossless PNG keeps
  its alpha band's shape: its fully transparent corners stay transparent
  (alpha at most 2/255: at 25%, mitchell reaches the gear's teeth from the
  corners; part 1 measured 1/255), and the icon's pixels stay black.

## REQ-SIZE-006: Gain map JPEG sources

When a gain map JPEG source gives a gain map JPEG result, the core resizes
it with libvips' `thumbnail_image`, which resizes, crops and rotates the
gain map together with the base image (D-1.4, LV-18); `resize` and
`extract_area` would keep the original gain map, which no longer lines up
after a crop. The result has the size of REQ-SIZE-002, and a fill's anchor
maps to `thumbnail_image`'s crop: `low`, `centre` or `high` on the side that
is cropped. `thumbnail_image` works in linear light (`linear` on).
_(My call for the anchor mapping and `linear`.)_

Every other result of a gain map JPEG source (PQ, HLG or SDR) is decoded
first (REQ-HDR) and resized as in REQ-SIZE-004.

_Limited:_ in this path the kernel is `thumbnail_image`'s own (lanczos3),
not mitchell, because the base image is SDR. _(My call.)_

**Acceptance criteria**

- **AC-SIZE-006.1** S5 and S8 written as gain map JPEGs with a box of 400×400
  are 400×225 and 400×400; each loads with its gain map, scaled by the same
  factor as the image (S5: 400×225; S8: 89×89, within one pixel).
- **AC-SIZE-006.2** The HDR rendition of each of those results matches the
  source's HDR rendition resized the same way within ΔE ITP mean 6.5
  (measured 4.2 and 4.6, Task 5).
- **AC-SIZE-006.3** S5 filled to 300×300 with the anchors left, centre and
  right: each result's HDR rendition matches the source's HDR rendition
  resized and cropped the same way within ΔE ITP mean 6.5 (a gain map that
  isn't cropped with the image gives 11.7, Task 5).
- **AC-SIZE-006.4** S5 written as a lossless 12-bit PQ AVIF with a box of
  400×400 matches the source's HDR rendition (at full boost) resized with
  `resize` and mitchell within the **12 bit** limit: results other than gain
  map JPEGs don't go through `thumbnail_image`.

## Open questions

None at the moment.
