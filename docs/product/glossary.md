# Glossary

> Status: **Draft**

This glossary defines the terms used in the product's documentation, code and
UI. Where a word has more than one common meaning, the glossary picks one and
lists the words to avoid.

Terms are grouped by area. Within each group they are listed in a logical order
rather than alphabetically.

## Images and formats

**Supported format**
: One of the five image formats Light Accretor reads and writes: PNG, JPEG,
JPEG XL, AVIF and WebP. These are the formats web browsers display. _Avoid_
file type, codec (for a format).

**Source image**
: An image file the user adds to a batch. Light Accretor never changes it.
_Avoid_ input file, original.

**Result**
: One file that Light Accretor writes: one source image processed by one
output of a profile. _Avoid_ output file, export, rendition.

## HDR

**SDR**
: Standard dynamic range: an image whose brightest white is the display's
SDR white. An SDR image uses the sRGB transfer function (or another SDR
one, such as Adobe RGB's), with any of the colour primaries below.

**HDR**
: High dynamic range: an image that can be brighter than SDR white, encoded
with PQ or HLG, or as a gain map JPEG.

**Transfer function**
: The curve that maps pixel values to light: sRGB or another SDR curve, PQ
or HLG (HDR).
_Avoid_ gamma, EOTF, OETF, curve (in the UI and requirements).

**Colour primaries**
: The red, green and blue that define an image's gamut. They don't depend on
SDR or HDR: SDR images can use sRGB (BT.709), Adobe RGB, Display P3 or BT.2020
primaries, HDR images BT.2020 or Display P3, and JPEG XL images any custom
primaries. _Avoid_ colour space (for the primaries alone), gamut (for the
setting).

**PQ**
: Perceptual Quantizer (SMPTE ST 2084): an absolute HDR transfer function,
where a pixel value means a fixed brightness in nits.

**HLG**
: Hybrid Log-Gamma (ARIB STD-B67): a relative HDR transfer function, where
brightness is relative to the display's capabilities. Light Accretor's
default for HDR results.

**CICP**
: The code points (ITU-T H.273) that say which colour primaries, transfer
function and matrix an image uses. HDR files carry them in a `cICP` chunk
(PNG), an `nclx` box (AVIF) or the colour encoding (JPEG XL). _Avoid_ nclx,
colour tags (except when naming the AVIF box).

**Gain map**
: An extra image stored in a JPEG next to an SDR base image, which tells the
viewer how much brighter each part of the picture should be on an HDR
display (Ultra HDR, ISO 21496-1).

**Gain map JPEG**
: A JPEG that carries a gain map. Light Accretor's only form of HDR JPEG.
_Avoid_ Ultra HDR JPEG (except when naming the Android format), HDR JPEG.

**Base image**
: The SDR image in a gain map JPEG, which viewers without HDR support show.
_Avoid_ primary image, fallback.

**Tone mapping**
: Converting an HDR image to SDR (or to a lower peak brightness), so that its
highlights fit into the available range instead of being clipped. _Avoid_
HDR to SDR conversion, downmapping.

**Non-compliant HDR PNG**
: An HDR PNG that doesn't follow the PNG specification, such as those
written by DaVinci Resolve. Light Accretor reads it and writes a compliant
result. _Avoid_ broken PNG, Resolve PNG.

## Processing

**Batch**
: The set of source images the user processes in one go with one profile.
_Avoid_ job, queue, session.

**Profile**
: A named, saved set of outputs. Running a profile on a batch writes every
output for every source image. _Avoid_ preset, template, recipe.

**Output**
: One entry in a profile: the format, size, fit, HDR handling, DPI, metadata
and naming for one kind of result (for example "Thumbnail" or "Full size").
_Avoid_ target, rendition, variant.

**DPI**
: The print resolution stored in a result's metadata. It doesn't change the
pixels. _Avoid_ PPI, resolution (for this value).

**Fit**
: How an output's size is applied to a source image: fit inside a box, set
the long edge, scale by a percentage, or fill an exact size and crop.
Light Accretor never enlarges an image. _Avoid_ resize mode, scale mode.

## Display

**Preview**
: The area of the window that shows a source image or a result with correct
colours and brightness on SDR and HDR displays. It is drawn on its own native
surface, not by Qt Quick. _Avoid_ viewer, canvas.

**SDR white level**
: The brightness, in nits, that the operating system uses for SDR white on an
HDR display. Light Accretor reads it from the system and never hard-codes
it. _Avoid_ paper white, reference white.

**Headroom**
: How many times brighter than SDR white the display (or an image) can go.
_Avoid_ HDR boost, dynamic range (for this number).
