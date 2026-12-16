//! The light levels of HDR results: MaxCLL and MaxFALL, and the JPEG XL
//! intensity target (REQ-HDR-002, D-2.8).

use crate::colour::SDR_WHITE_NITS;
use crate::encode::HdrTransfer;

/// MaxCLL and MaxFALL in nits (REQ-HDR-002, D-2.8).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightLevels {
    /// The largest max(R,G,B) of any pixel.
    pub max_cll: f64,
    /// The average of max(R,G,B) over all pixels.
    pub max_fall: f64,
}

/// The light levels of linear RGB pixels (interleaved, 1.0 = SDR white), which
/// must already be in the result's primaries and clipped as the file will be.
pub fn measure(rgb: &[f32]) -> LightLevels {
    let pixels = rgb.as_chunks::<3>().0;
    if pixels.is_empty() {
        return LightLevels {
            max_cll: 0.0,
            max_fall: 0.0,
        };
    }
    let mut max = 0.0f64;
    let mut sum = 0.0f64;
    for p in pixels {
        let v = p[0].max(p[1]).max(p[2]).max(0.0) as f64;
        max = max.max(v);
        sum += v;
    }
    LightLevels {
        max_cll: max * SDR_WHITE_NITS,
        max_fall: sum / pixels.len() as f64 * SDR_WHITE_NITS,
    }
}

/// The JPEG XL intensity target in nits: MaxCLL, but at least 203 nits, for PQ;
/// 1000 nits for HLG (REQ-HDR-002, LV-11).
pub fn intensity_target(transfer: HdrTransfer, levels: &LightLevels) -> f64 {
    match transfer {
        HdrTransfer::Pq => levels.max_cll.max(SDR_WHITE_NITS),
        HdrTransfer::Hlg => 1000.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_hdr_002_measure_takes_the_largest_component_of_each_pixel() {
        // Pixel maxima 1.0, 2.0 and 0.5 times SDR white.
        let rgb = [1.0, 0.0, 0.5, 0.0, 2.0, 1.0, 0.1, 0.5, 0.2];
        let l = measure(&rgb);
        assert!((l.max_cll - 2.0 * SDR_WHITE_NITS).abs() < 1e-3, "{l:?}");
        let fall = (1.0 + 2.0 + 0.5) / 3.0 * SDR_WHITE_NITS;
        assert!((l.max_fall - fall).abs() < 1e-3, "{l:?}");
    }

    #[test]
    fn ac_hdr_002_measure_ignores_negative_components() {
        let l = measure(&[-1.0, -2.0, -3.0, 0.5, -1.0, 0.0]);
        assert!((l.max_cll - 0.5 * SDR_WHITE_NITS).abs() < 1e-3, "{l:?}");
        assert!((l.max_fall - 0.25 * SDR_WHITE_NITS).abs() < 1e-3, "{l:?}");
    }

    #[test]
    fn ac_hdr_002_measure_of_nothing_is_black() {
        let l = measure(&[]);
        assert_eq!((l.max_cll, l.max_fall), (0.0, 0.0));
    }

    #[test]
    fn ac_hdr_002_5_the_pq_intensity_target_is_max_cll_but_at_least_sdr_white() {
        let at = |max_cll| {
            intensity_target(
                HdrTransfer::Pq,
                &LightLevels {
                    max_cll,
                    max_fall: 10.0,
                },
            )
        };
        assert_eq!(at(704.0), 704.0);
        assert_eq!(at(5000.0), 5000.0);
        assert_eq!(at(100.0), SDR_WHITE_NITS);
        assert_eq!(at(0.0), SDR_WHITE_NITS);
    }

    #[test]
    fn ac_hdr_002_5_the_hlg_intensity_target_is_1000_nits() {
        for max_cll in [0.0, 300.0, 1000.0] {
            let l = LightLevels {
                max_cll,
                max_fall: 1.0,
            };
            assert_eq!(intensity_target(HdrTransfer::Hlg, &l), 1000.0);
        }
    }
}
