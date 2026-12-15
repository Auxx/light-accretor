# Samples

Real image files used to check Light Accretor's conversions and, later, in
its tests. They are committed to the repository and may be published with
it.

The `#` column refers to the wanted samples (S1–S14) in the
[libvips feasibility check plan](../docs/superpowers/plans/2026-12-15-libvips-feasibility.md#task-0-sample-manifest-owner-in-parallel);
leave it empty if a file isn't one of them.

| #   | File                  | Made by                              | Format           | Dynamic range | Transfer function | Primaries | Expected look                       | Notes                                                |
|-----|-----------------------|--------------------------------------|------------------|---------------|-------------------|-----------|-------------------------------------|------------------------------------------------------|
| S1  | `resolve/pq.png`      | DaVinci Resolve 21.2.1, Export Still | PNG, 16-bit      | HDR           | PQ                | Rec.2020  | Sun highlights well above SDR white | Known non-compliant: uses iCCP chunk instead of cICP |
| S2  | `resolve/hlg.png`     | DaVinci Resolve 21.2.1, Export Still | PNG, 16-bit      | HDR           | HLG               | Rec.2020  | Clouds well above SDR white         | Known non-compliant: uses iCCP chunk instead of cICP |
| S3  | `lr/sample.avif`      | Adobe Lightroom Classic 15.4.1       | AVIF, 10-bit     | HDR           | PQ                | Rec.2020  | Sun in the sky well above SDR white |                                                      |
| S4  | `lr/sample.jxl`       | Adobe Lightroom Classic 15.4.1       | JPEG XL, 16-bit  | HDR           | PQ                | Rec.2020  | Sun in the sky well above SDR white |                                                      |
| S5  | `lr/sample.jpg`       | Adobe Lightroom Classic 15.4.1       | UHDR JPEG, 8-bit | HDR           | PQ                | P3        | Sun in the sky well above SDR white |                                                      |
| S6  | `lr/sample-sdr.jpg`   | Adobe Lightroom Classic 15.4.1       | JPEG, 8-bit      | SDR           | Gamma 2.2         | Adobe RGB | Regular SDR image                   |                                                      |
| S7  | `fh.png`              | HDRFrame                             | PNG, 16-bit      | HDR           | PQ                | Rec.2020  | A balanced HDR image                | Shows correct use of HDR PNG with cICP chunk         |
| S8  | `android.jpg`         | Google Pixel 10 Pro                  | UHDR JPEG, 8-bit | HDR           | PQ                | Rec.2020  | Sun in the sky well above SDR white |                                                      |
| S9  |                       |                                      |                  |               |                   |           |                                     |                                                      |
| S10 | `android2.jpg`        | Google Pixel 6                       | JPEG, 8-bit      | SDR           | Gamma 2.2         | sRGB      | Regular SDR image                   |                                                      |
| S11 | `lr/sample-sdr2.jpg`  | Adobe Lightroom Classic 15.4.1       | JPEG, 8-bit      | SDR           | Gamma 2.2         | P3        | Regular SDR image                   |                                                      |
| S12 |                       |                                      |                  |               |                   |           |                                     |                                                      |
| S13 | `lr/sample-large.jxl` | Adobe Lightroom Classic 15.4.1       | JPEG XL, 16-bit  | HDR           | PQ                | Rec.2020  | A balanced HDR image                |                                                      |
| S14 | `settings.png`        | Lucide Icons                         | PNG, 8-bit       | SDR           | Gamma 2.2         | sRGB      | An icon with transparency           |                                                      |
