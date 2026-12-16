//! The check's own tone mapping, written from the formula of REQ-HDR-003
//! and not from the core's code (`hdr::tonemap`), so that the check doesn't
//! depend on what it checks. Values are × SDR white.

use crate::colour::{self, BT709, Mat, Rgb};
use crate::encode::Target;
use crate::source;
use crate::{Error, Result};

use super::Reference;

/// The knee curve of REQ-HDR-003: the identity up to the knee `k`, then
/// `k + (1 - k)·t·(1 + t/tp²)/(1 + t)` with `t = (y - k)/(1 - k)` and
/// `tp = (p - k)/(1 - k)`. A peak below SDR white counts as SDR white, and
/// then values above SDR white clip; values above the peak map to 1.0.
pub fn knee_curve(knee: f64, peak: f64, y: f64) -> f64 {
    let p = peak.max(1.0);
    if y <= knee || p <= 1.0 {
        return y.min(1.0);
    }
    let t = (y - knee) / (1.0 - knee);
    let tp = (p - knee) / (1.0 - knee);
    (knee + (1.0 - knee) * t * (1.0 + t / (tp * tp)) / (1.0 + t)).min(1.0)
}

/// One pixel in the result's primaries: R, G and B are scaled by the same
/// factor, so that the curve works on max(R,G,B).
pub fn tone_map_pixel(rgb: Rgb, knee: f64, peak: f64) -> Rgb {
    let max = rgb[0].max(rgb[1]).max(rgb[2]);
    if max <= 0.0 {
        return rgb;
    }
    let scale = knee_curve(knee, peak, max) / max;
    rgb.map(|v| v * scale)
}

/// The matrices from linear BT.709 to a tone-mapped result's primaries and
/// back.
fn matrices(target: &Target) -> Result<(Mat, Mat)> {
    match target {
        Target::Sdr { primaries } => {
            let p = primaries.primaries();
            Ok((colour::convert(&BT709, &p), colour::convert(&p, &BT709)))
        }
        Target::SdrProfile { profile } => {
            let back = crate::colour::icc::parse(profile)
                .and_then(|p| source::profile_to_scrgb(&p))
                .ok_or_else(|| Error::Vips("the result's ICC profile has no matrix".into()))?;
            Ok((colour::inverse(&back), back))
        }
        Target::Hdr { .. } => Err(Error::Vips("an HDR result is not tone-mapped".into())),
    }
}

/// Tone-maps a linear BT.709 reference for an SDR result of `target`, with
/// the source's `peak` (× SDR white): in the result's primaries, then back
/// to BT.709. The check's clipping to the gamut comes after.
pub fn tone_map(reference: &mut Reference, knee: f64, peak: f64, target: &Target) -> Result<()> {
    let (to, back) = matrices(target)?;
    for px in reference.data.as_chunks_mut::<3>().0 {
        let rgb = [px[0] as f64, px[1] as f64, px[2] as f64];
        let mapped = colour::mul(&back, tone_map_pixel(colour::mul(&to, rgb), knee, peak));
        *px = mapped.map(|v| v as f32);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curve_is_the_identity_up_to_the_knee_and_reaches_one_at_the_peak() {
        assert_eq!(knee_curve(0.75, 4.0, 0.5), 0.5);
        assert!((knee_curve(0.75, 4.0, 4.0) - 1.0).abs() < 1e-12);
        assert_eq!(knee_curve(0.75, 4.0, 40.0), 1.0);
        // A peak below SDR white clips above SDR white.
        assert_eq!(knee_curve(0.75, 0.5, 3.0), 1.0);
    }

    #[test]
    fn a_pixel_keeps_its_ratios() {
        let m = tone_map_pixel([4.0, 2.0, 1.0], 0.75, 4.0);
        assert!((m[0] - 1.0).abs() < 1e-12);
        assert!((m[1] / m[0] - 0.5).abs() < 1e-12);
    }
}
