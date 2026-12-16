//! The test's own knee curve, written from the formula in REQ-HDR-003.

/// The knee curve of REQ-HDR-003 (D-2.5), values × SDR white.
///
/// The identity up to the knee `k`, then an extended Reinhard roll-off with
/// `t = (y - k) / (1 - k)` and `tp = (p - k) / (1 - k)`:
/// `k + (1 - k) * t * (1 + t / tp²) / (1 + t)`. A peak below SDR white counts
/// as SDR white; when the peak is at most SDR white, values above SDR white
/// clip. The result is also clipped at 1.0, because an SDR result can't hold
/// more (the formula keeps rising for values above the peak).
#[allow(dead_code)]
pub fn knee_curve(knee: f64, peak: f64, y: f64) -> f64 {
    let p = peak.max(1.0);
    if y <= knee || p <= 1.0 {
        return y.min(1.0);
    }
    let t = (y - knee) / (1.0 - knee);
    let tp = (p - knee) / (1.0 - knee);
    let mapped = knee + (1.0 - knee) * t * (1.0 + t / (tp * tp)) / (1.0 + t);
    mapped.min(1.0)
}

/// Tone-maps one linear RGB pixel (REQ-HDR-003): scales R, G and B by
/// `knee_curve(max) / max`, so the ratios are kept. A pixel whose maximum is
/// not positive is returned unchanged. Doesn't clip to the gamut.
#[allow(dead_code)]
pub fn tone_map_pixel(rgb: [f64; 3], knee: f64, peak: f64) -> [f64; 3] {
    let max = rgb[0].max(rgb[1]).max(rgb[2]);
    if max <= 0.0 {
        return rgb;
    }
    let scale = knee_curve(knee, peak, max) / max;
    [rgb[0] * scale, rgb[1] * scale, rgb[2] * scale]
}
