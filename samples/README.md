# Samples

Real image files used to check Light Accretor's conversions and, later, in
its tests. They are committed to the repository and may be published with
it.

The `#` column refers to the wanted samples (S1–S14) in the
[libvips feasibility check plan](../docs/plans/2026-12-15-libvips-feasibility.md#task-0-sample-manifest-owner-in-parallel);
leave it empty if a file isn't one of them.
S15 onwards are the HDR PNGs of the
[HDR PNG prototype](../docs/plans/2026-12-18-hdr-png-prototype.md).

For gain map JPEGs, the transfer function and primaries are those of the
**base image**; the HDR rendition comes from the gain map, not from PQ or HLG.

| #   | File                               | Made by                              | Format                | Dynamic range | Transfer function   | Primaries          | Expected look                       | Notes                                                                                                                         |
|-----|------------------------------------|--------------------------------------|-----------------------|---------------|---------------------|--------------------|-------------------------------------|-------------------------------------------------------------------------------------------------------------------------------|
| S1  | `resolve/pq.png`                   | DaVinci Resolve 21.2.1, Export Still | PNG, 16-bit           | HDR           | PQ                  | Rec.2020           | Sun highlights well above SDR white | Non-compliant: no `cICP` chunk. HDR is only described by an ICC v4.4 profile ("Rec. 2100") in `iCCP`, with a `cicp` tag inside |
| S2  | `resolve/hlg.png`                  | DaVinci Resolve 21.2.1, Export Still | PNG, 16-bit           | HDR           | HLG                 | Rec.2020           | Clouds well above SDR white         | Non-compliant: as S1                                                                                                          |
| S3  | `lr/sample.avif`                   | Adobe Lightroom Classic 15.4.1       | AVIF, 10-bit, 4:4:4   | HDR           | PQ                  | Rec.2020           | Sun in the sky well above SDR white | `nclx` 9/16/9, full range                                                                                                     |
| S4  | `lr/sample.jxl`                    | Adobe Lightroom Classic 15.4.1       | JPEG XL, 16-bit       | HDR           | PQ                  | Rec.2020           | Sun in the sky well above SDR white | Lossy; intensity target 704 nits                                                                                              |
| S5  | `lr/sample.jpg`                    | Adobe Lightroom Classic 15.4.1       | Gain map JPEG, 8-bit  | HDR           | sRGB (base image)   | Display P3         | Sun in the sky well above SDR white | Gain map metadata in both ISO 21496-1 and Adobe/Google XMP (`hdrgm`); DPI 240                                                 |
| S6  | `lr/sample-sdr.jpg`                | Adobe Lightroom Classic 15.4.1       | JPEG, 8-bit           | SDR           | Gamma 2.2 (563/256) | Adobe RGB          | Regular SDR image                   | ICC "Adobe RGB (1998)"; DPI 240                                                                                               |
| S7  | `fh.png`                           | HDRFrame                             | PNG, 16-bit           | HDR           | PQ                  | Rec.2020           | A balanced HDR image                | Compliant: `cICP` 9/16/0/1, plus an `iCCP` profile and `cLLI`                                                                 |
| S8  | `android.jpg`                      | Google Pixel 10 Pro                  | Gain map JPEG, 8-bit  | HDR           | sRGB (base image)   | Display P3         | Sun in the sky well above SDR white | Ultra HDR: gain map metadata in both ISO 21496-1 and `hdrgm` XMP; ICC "Display P3 Gamut with sRGB Transfer"; has GPS          |
| S9  |                                    |                                      |                       |               |                     |                    |                                     | Missing: no iPhone. S5 and S8 both carry ISO 21496-1 metadata, but also `hdrgm` XMP                                           |
| S10 | `android2.jpg`                     | Google Pixel 6                       | JPEG, 8-bit           | SDR           | sRGB                | sRGB               | Regular SDR image                   | Full EXIF with GPS; orientation is normal (1)                                                                                 |
| S10 | `generated/android2-rotated.jpg`   | `exiftool -n -Orientation=6`         | JPEG, 8-bit           | SDR           | sRGB                | sRGB               | Landscape: S10 turned 90° clockwise | S10 with orientation 6 (rotate 90° clockwise); pixels unchanged                                                               |
| S11 | `lr/sample-sdr2.jpg`               | Adobe Lightroom Classic 15.4.1       | JPEG, 8-bit           | SDR           | sRGB                | Display P3         | Regular SDR image                   | ICC "Display P3"; DPI 240                                                                                                     |
| S12 | `generated/prophoto-sdr.jxl`       | `tools/make_custom_primaries.py`     | JPEG XL, 16-bit       | SDR           | Gamma 1.8           | ProPhoto RGB (D50) | Same as S6                          | S6 converted to ProPhoto RGB; lossless; custom primaries and custom white point                                               |
| S12 | `generated/davinci-wg-pq.jxl`      | `tools/make_custom_primaries.py`     | JPEG XL, 16-bit       | HDR           | PQ                  | DaVinci Wide Gamut | Same as S4                          | S4 converted to DaVinci Wide Gamut; lossless; custom primaries; intensity target 704 nits                                     |
| S13 | `lr/sample-large.jxl`              | Adobe Lightroom Classic 15.4.1       | JPEG XL, 16-bit       | HDR           | PQ                  | Rec.2020           | A balanced HDR image                | 7360×4912 (36 MP); lossy; intensity target 604 nits                                                                           |
| S14 | `settings.png`                     | Lucide Icons                         | PNG, 8-bit, RGBA      | SDR           | sRGB (assumed)      | sRGB (assumed)     | An icon with transparency           | 24×24; no colour information at all                                                                                           |
| S15 | `ffmpeg/pq.png`                    | ffmpeg 9.0.3                         | PNG, 16-bit           | HDR           | PQ                  | Rec.2020           | Same as S3                          | S3 converted. Compliant: `cICP` 9/16/0/1 and `cLLI` (MaxCLL 704, MaxFALL 17 nits)                                             |
| S16 | `imagemagick/pq.png`               | ImageMagick 7.1.2-38                 | PNG, 16-bit           | HDR           | PQ                  | Rec.2020           | Same as S4                          | S4 converted. Non-compliant: no `cICP` chunk; an ICC v4.4 profile with a `cicp` tag, and a `cHRM` that wrongly says sRGB      |

## Generated samples

Files in `generated/` are made from the samples above, so that they can be
re-created:

- S12: `python -I samples/tools/make_custom_primaries.py` (from the repository
  root; needs ffmpeg and the libjxl tools).
- Rotated S10: `exiftool -n -Orientation=6 -o samples/generated/android2-rotated.jpg samples/android2.jpg`.

S15 and S16 are kept in their applications' folders, since the point is what
each application writes:

- S15: `ffmpeg -i samples/lr/sample.avif -pix_fmt rgb48be -frames:v 1 -update 1 samples/ffmpeg/pq.png`.
- S16: `magick samples/lr/sample.jxl samples/imagemagick/pq.png`.
