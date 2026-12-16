//! The source's peak brightness, for tone mapping (REQ-HDR-003, D-2.5).

use crate::colour::{self, SDR_WHITE_NITS};
use crate::source::{Source, Working};
use crate::{Error, Result, jxl, vips};

/// Where a source's peak came from (D-2.5), for `inspect`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeakOrigin {
    /// The file's MaxCLL (`clli-max-content-light-level`).
    ContentLightLevel,
    /// The JPEG XL intensity target.
    IntensityTarget,
    /// The 99.9th percentile of max(R,G,B) in BT.2020, measured on the
    /// full-size decoded image.
    Measured,
}

/// A source's peak brightness.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Peak {
    /// × SDR white, as found (not raised to 1).
    pub value: f64,
    pub origin: PeakOrigin,
}

impl Peak {
    /// The peak in nits.
    pub fn nits(&self) -> f64 {
        self.value * SDR_WHITE_NITS
    }
}

/// The peak of a source, in the order of D-2.5, measuring `working` (the
/// full-size decode) only when the file says nothing. A gain map's
/// `hdr-capacity-max` comes between the intensity target and the
/// measurement in part 2b.
pub fn of_source(source: &Source, working: &Working) -> Result<Peak> {
    match from_file(source)? {
        Some(p) => Ok(p),
        None => measure(working),
    }
}

/// The peak the file states, without looking at its pixels: its content
/// light level, then its JPEG XL intensity target (D-2.5).
pub fn from_file(source: &Source) -> Result<Option<Peak>> {
    if let Some(p) = content_light_level(source) {
        return Ok(Some(p));
    }
    intensity_target(source)
}

/// The MaxCLL of `clli-*` (PNG `cLLI`, AVIF `clli`), when it is set.
fn content_light_level(source: &Source) -> Option<Peak> {
    let nits = vips::int(&source.image, "clli-max-content-light-level")?;
    (nits > 0).then(|| Peak {
        value: f64::from(nits) / SDR_WHITE_NITS,
        origin: PeakOrigin::ContentLightLevel,
    })
}

/// The intensity target of a JPEG XL source, read from the file's header.
fn intensity_target(source: &Source) -> Result<Option<Peak>> {
    if source.loader != "jxlload" {
        return Ok(None);
    }
    let bytes = std::fs::read(&source.path).map_err(|e| Error::Io {
        path: source.path.display().to_string(),
        source: e,
    })?;
    match jxl::intensity_target(&bytes) {
        Ok(Some(nits)) if nits > 0.0 => Ok(Some(Peak {
            value: nits / SDR_WHITE_NITS,
            origin: PeakOrigin::IntensityTarget,
        })),
        Ok(_) => Ok(None),
        Err(e) => {
            // A call made without the owner: libvips opened the file, so a
            // header the reader can't parse measures the pixels instead of
            // failing the conversion.
            log::warn!(
                "{}: no intensity target ({e}); measuring the peak instead",
                source.path.display()
            );
            Ok(None)
        }
    }
}

/// The 99.9th percentile of max(R,G,B) in BT.2020 (D-2.5), of the full-size
/// decode.
pub fn measure(working: &Working) -> Result<Peak> {
    let m = colour::convert(&colour::BT709, &colour::BT2020);
    let rows = m.map(|r| r.map(|v| v as f32));
    // Fully transparent pixels aren't part of the picture (owner decision,
    // 2026-12-16).
    let alpha = match &working.alpha {
        Some(a) => Some(vips::floats(a)?),
        None => None,
    };
    let mut maxima: Vec<f32> = {
        let rgb = vips::floats(&working.rgb)?;
        rgb.as_chunks::<3>()
            .0
            .iter()
            .enumerate()
            .filter(|(i, _)| {
                alpha
                    .as_ref()
                    .is_none_or(|a| a.get(*i).is_some_and(|v| *v > 0.0))
            })
            .map(|(_, p)| {
                rows.iter()
                    .map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2])
                    .fold(f32::MIN, f32::max)
            })
            .collect()
    };
    let value = if maxima.is_empty() {
        0.0
    } else {
        let i = ((maxima.len() as f64 * 0.999) as usize).min(maxima.len() - 1);
        f64::from(*maxima.select_nth_unstable_by(i, f32::total_cmp).1)
    };
    Ok(Peak {
        value,
        origin: PeakOrigin::Measured,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::colour::{self, BT709, BT2020};
    use crate::vips;
    use rs_vips::enums::Interpretation;

    /// A working image from linear BT.709 pixels.
    fn working(pixels: &[[f32; 3]], width: usize) -> Working {
        crate::init().unwrap();
        let data: Vec<f32> = pixels.iter().flatten().copied().collect();
        Working {
            rgb: vips::from_floats(&data, width, pixels.len() / width, 3, Interpretation::Scrgb)
                .unwrap(),
            alpha: None,
        }
    }

    fn grey(v: f32) -> [f32; 3] {
        [v, v, v]
    }

    #[test]
    fn fully_transparent_pixels_are_not_measured() {
        // Half the image hides 10× SDR white under alpha 0; the visible
        // half is at 0.5×, partly transparent pixels count.
        let mut w = working(&[vec![grey(0.5); 200], vec![grey(10.0); 200]].concat(), 20);
        let alpha: Vec<f32> = [vec![0.4f32; 200], vec![0.0; 200]].concat();
        w.alpha = Some(vips::from_floats(&alpha, 20, 20, 1, Interpretation::BW).unwrap());
        let p = measure(&w).unwrap();
        assert!((p.value - 0.5).abs() < 1e-6, "{p:?}");
    }

    #[test]
    fn nits_are_the_value_times_sdr_white() {
        let p = Peak {
            value: 2.0,
            origin: PeakOrigin::Measured,
        };
        assert_eq!(p.nits(), 2.0 * SDR_WHITE_NITS);
    }

    #[test]
    fn measuring_a_flat_image_gives_its_value_and_says_measured() {
        let w = working(&vec![grey(2.5); 400], 20);
        let p = measure(&w).unwrap();
        assert!((p.value - 2.5).abs() < 1e-6, "{p:?}");
        assert_eq!(p.origin, PeakOrigin::Measured);
    }

    #[test]
    fn measuring_ignores_the_brightest_tenth_of_a_percent() {
        // One pixel in ten thousand at 50× is the top 0.01%.
        let mut pixels = vec![grey(1.0); 10_000];
        pixels[1234] = grey(50.0);
        let p = measure(&working(&pixels, 100)).unwrap();
        assert!((p.value - 1.0).abs() < 1e-6, "{p:?}");
        // One hundred pixels (1%) at 8× count.
        for px in pixels.iter_mut().take(100) {
            *px = grey(8.0);
        }
        let p = measure(&working(&pixels, 100)).unwrap();
        assert!((p.value - 8.0).abs() < 1e-6, "{p:?}");
    }

    #[test]
    fn measuring_is_done_in_bt2020() {
        // Pure BT.709 green at 4× is inside BT.2020 at a smaller maximum.
        let m = colour::convert(&BT709, &BT2020);
        let want = colour::mul(&m, [0.0, 4.0, 0.0])
            .into_iter()
            .fold(f64::MIN, f64::max);
        assert!(want < 3.9, "the test needs BT.2020 to differ: {want}");
        let p = measure(&working(&vec![[0.0, 4.0, 0.0]; 400], 20)).unwrap();
        assert!((p.value - want).abs() < 1e-4, "{} vs {want}", p.value);
    }

    #[test]
    fn a_peak_below_sdr_white_is_reported_as_found() {
        let p = measure(&working(&vec![grey(0.5); 400], 20)).unwrap();
        assert!((p.value - 0.5).abs() < 1e-6, "{p:?}");
    }
}
