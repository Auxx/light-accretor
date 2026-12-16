//! The knee curve of tone mapping (REQ-HDR-003, D-2.5).

/// The knee curve of REQ-HDR-003; values are × SDR white.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KneeCurve {
    pub knee: f64,
    pub peak: f64,
}

impl KneeCurve {
    /// A peak below 1.0 counts as 1.0.
    pub fn new(knee: f64, peak: f64) -> KneeCurve {
        KneeCurve {
            knee,
            peak: peak.max(1.0),
        }
    }

    /// Maps one max(R,G,B) value: the identity up to the knee, then an
    /// extended Reinhard roll-off with slope 1 at the knee that maps the
    /// peak to SDR white (D-2.5). With the peak at SDR white, values above
    /// it clip; values above the peak map to SDR white.
    pub fn map(&self, y: f64) -> f64 {
        let (k, p) = (self.knee, self.peak);
        if y <= k {
            return y;
        }
        if p <= 1.0 || y >= p {
            return y.min(1.0);
        }
        // The excess over the knee, in units of the room left (1 − k).
        let t = (y - k) / (1.0 - k);
        let tp = (p - k) / (1.0 - k);
        (k + (1.0 - k) * t * (1.0 + t / (tp * tp)) / (1.0 + t)).min(1.0)
    }
}

/// Tone-maps linear RGB pixels (3 floats each, × SDR white, in the
/// result's primaries) in place, scaling each pixel by map(max)/max.
/// Doesn't clip.
pub fn tone_map(rgb: &mut [f32], curve: &KneeCurve) {
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    let per = (rgb.len() / 3).div_ceil(threads).max(1024) * 3;
    std::thread::scope(|scope| {
        for part in rgb.chunks_mut(per) {
            scope.spawn(move || {
                for px in part.as_chunks_mut::<3>().0 {
                    let y = px[0].max(px[1]).max(px[2]) as f64;
                    if y > 0.0 {
                        let scale = (curve.map(y) / y) as f32;
                        px.iter_mut().for_each(|c| *c *= scale);
                    }
                }
            });
        }
    });
}
