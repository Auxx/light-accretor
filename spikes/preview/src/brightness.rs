//! From working values to display values (W3, W4): the working image's 1.0 is
//! SDR white (D-2.1); the display's scRGB surface takes 1.0 = 80 nits. No
//! platform types here: Windows reads the display's numbers in
//! `windows::display`, Linux will fill the same struct.

/// The nits that scRGB's 1.0 stands for.
pub const SCRGB_WHITE_NITS: f64 = 80.0;

/// What the preview needs to know about the display it is on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayValues {
    /// The SDR white level, in nits (the system's SDR brightness slider).
    pub sdr_white_nits: f64,
    /// The display's peak brightness, in nits.
    pub peak_nits: f64,
    /// Whether the system has HDR on for this display.
    pub hdr: bool,
}

impl DisplayValues {
    /// Before anything is known: an SDR display with SDR white at 80 nits.
    pub const SDR: DisplayValues = DisplayValues {
        sdr_white_nits: SCRGB_WHITE_NITS,
        peak_nits: SCRGB_WHITE_NITS,
        hdr: false,
    };

    /// How many times brighter than SDR white the display can go: peak / SDR
    /// white, 1.0 when HDR is off (the display has no room above SDR white).
    pub fn headroom(&self) -> f64 {
        if self.hdr && self.sdr_white_nits > 0.0 {
            (self.peak_nits / self.sdr_white_nits).max(1.0)
        } else {
            1.0
        }
    }

    /// The factor from working values to scRGB values (W4): SDR white / 80
    /// nits with HDR on. With Windows HDR off the scRGB surface shows 1.0 as
    /// the display's SDR white, so the factor is 1 (not verified with HDR off
    /// yet: Task 4).
    pub fn scrgb_scale(&self) -> f32 {
        if self.hdr {
            (self.sdr_white_nits / SCRGB_WHITE_NITS) as f32
        } else {
            1.0
        }
    }
}

/// Working RGBA values → the display's scRGB values (alpha is kept). Values
/// above the display's peak are not clipped: the display deals with them
/// (MVP area 7).
pub fn to_display(working: &[f32], display: &DisplayValues, out: &mut Vec<f32>) {
    let scale = display.scrgb_scale();
    out.clear();
    out.reserve(working.len());
    for p in working.chunks_exact(4) {
        out.extend_from_slice(&[p[0] * scale, p[1] * scale, p[2] * scale, p[3]]);
    }
}
