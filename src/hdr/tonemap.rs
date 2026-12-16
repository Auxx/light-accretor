//! The knee curve of tone mapping (REQ-HDR-003, D-2.5).

/// The knee curve of REQ-HDR-003; values are × SDR white.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KneeCurve {
    pub knee: f64,
    pub peak: f64,
}

impl KneeCurve {
    /// A peak below 1.0 counts as 1.0.
    pub fn new(_knee: f64, _peak: f64) -> KneeCurve {
        todo!()
    }

    /// Maps one max(R,G,B) value.
    pub fn map(&self, _y: f64) -> f64 {
        todo!()
    }
}

/// Tone-maps linear RGB pixels (3 floats each, × SDR white, in the
/// result's primaries) in place, scaling each pixel by map(max)/max.
/// Doesn't clip.
pub fn tone_map(_rgb: &mut [f32], _curve: &KneeCurve) {
    todo!()
}
