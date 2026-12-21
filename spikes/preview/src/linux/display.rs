//! The display's values on Wayland (L4, L5, L8): what KWin says about the
//! output the window is on, and what the preview does with it.
//!
//! # Where the values come from (L4)
//!
//! `wp_color_management_surface_feedback_v1` of the **parent** `wl_surface`
//! (Qt's top-level window, always mapped; a surface that isn't mapped gets
//! KWin's default, sRGB 0.2-80 nits with reference 80, so our subsurfaces,
//! which are mapped only with an image, would answer wrongly at first). The
//! feedback's `get_preferred` gives the image description the compositor
//! prefers for the surface, that is the output's; `get_information` on it
//! sends `luminances` (min, max, reference = SDR white), `target_luminance`,
//! `target_max_cll` and `target_max_fall`. `preferred_changed2` (v2+;
//! `preferred_changed` at v1) says it changed: we ask `get_preferred` again.
//!
//! # From the output's values to the preview's (L5) _(My call.)_
//!
//! The surfaces hold Windows scRGB, described with a reference white of 203
//! nits (`super::surface`, L2): 1.0 = 80 nits, but "the
//! reference white level of Windows-scRGB is unknown. If a reference white
//! level must be assumed for compositor processing, it should be
//! R=G=B=2.5375 corresponding to 203 cd/m²" (color-management-v1.xml). A
//! compositor maps the content's reference white to the output's reference
//! white, so KWin itself moves our 2.5375 to the output's SDR white level
//! (Plasma's SDR brightness). Scaling by output reference / 80, as Windows
//! does, would apply Plasma's SDR brightness twice. So the working image's
//! 1.0 (SDR white, D-2.1) goes into the buffer as 2.5375 whatever the output's
//! reference is: [`surface_values`] gives `crate::brightness` an SDR white of
//! [`SCRGB_REFERENCE_NITS`] (203), a peak of 203 × headroom and HDR on, so
//! `scrgb_scale()` is 2.5375 and `headroom()` is the output's headroom.
//! `brightness.rs` is shared with Windows and doesn't change.
//!
//! The headroom is the peak / the output's reference, at least 1. The peak is
//! the target maximum luminance if the description has one, else the maximum
//! luminance (all three, with max CLL, are logged). _(My call.)_
//!
//! Task 4 checks it with the owner: at two Plasma SDR brightness settings the
//! preview's SDR white must look the same as the desktop's.

use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::wp::color_management::v1::client::wp_color_management_surface_feedback_v1::{
    self, WpColorManagementSurfaceFeedbackV1,
};
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::WpColorManagerV1;
use wayland_protocols::wp::color_management::v1::client::wp_image_description_info_v1::{
    self, WpImageDescriptionInfoV1,
};
use wayland_protocols::wp::color_management::v1::client::wp_image_description_v1::{self, WpImageDescriptionV1};

use super::surface::State;
use crate::brightness::DisplayValues;

/// The reference white the protocol tells a compositor to assume for
/// Windows-scRGB content: R=G=B=2.5375, which is 203 nits.
pub const SCRGB_REFERENCE_NITS: f64 = 203.0;

/// What KWin says about the output, in nits.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OutputValues {
    /// `luminances`: the minimum, maximum and reference (SDR white) luminance.
    pub min_nits: f64,
    pub max_nits: f64,
    pub reference_nits: f64,
    /// `target_luminance`'s maximum, if sent.
    pub target_max_nits: Option<f64>,
    /// `target_max_cll`, if sent.
    pub max_cll_nits: Option<f64>,
    /// `target_max_fall`, if sent.
    pub max_fall_nits: Option<f64>,
}

impl OutputValues {
    /// One line for the log.
    pub fn describe(&self) -> String {
        let opt = |v: Option<f64>| v.map_or("none".to_string(), |v| format!("{v}"));
        format!(
            "luminances {}-{} nits, reference (SDR white) {} nits, target max {}, max CLL {}, max FALL {}{}",
            self.min_nits,
            self.max_nits,
            self.reference_nits,
            opt(self.target_max_nits),
            opt(self.max_cll_nits),
            opt(self.max_fall_nits),
            if is_unmapped_default(self) {
                " (KWin's default for an unmapped surface?)"
            } else {
                ""
            }
        )
    }
}

/// The peak the headroom is measured against: the target maximum luminance if
/// there is one, else the maximum luminance.
pub fn peak_nits(o: &OutputValues) -> f64 {
    match o.target_max_nits {
        Some(t) if t > 0.0 => t,
        _ => o.max_nits,
    }
}

/// How many times brighter than SDR white the output goes: peak / reference,
/// at least 1 (also with no usable reference).
pub fn headroom(o: &OutputValues) -> f64 {
    if o.reference_nits > 0.0 {
        (peak_nits(o) / o.reference_nits).max(1.0)
    } else {
        1.0
    }
}

/// The values in the surface's terms (see the module comment): SDR white 203
/// nits, peak 203 × the output's headroom, HDR on.
pub fn surface_values(o: &OutputValues) -> DisplayValues {
    DisplayValues {
        sdr_white_nits: SCRGB_REFERENCE_NITS,
        peak_nits: SCRGB_REFERENCE_NITS * headroom(o),
        hdr: true,
    }
}

/// KWin's description for a surface that isn't mapped: 0.2-80 nits with
/// reference 80, not the output's.
pub fn is_unmapped_default(o: &OutputValues) -> bool {
    (o.min_nits - 0.2).abs() < 1e-6 && o.max_nits == 80.0 && o.reference_nits == 80.0
}

// ------------------------------------------------------------ the watcher

/// The readings the events of our queue have collected so far.
#[derive(Default)]
pub struct Collector {
    /// The description being read.
    pending: OutputValues,
    /// Why the next finished reading was asked for.
    why: Option<&'static str>,
    /// Finished readings: what announced it, the values.
    done: Vec<(&'static str, OutputValues)>,
}

impl Collector {
    /// The finished readings since the last call, oldest first.
    pub fn take(&mut self) -> Vec<(&'static str, OutputValues)> {
        std::mem::take(&mut self.done)
    }
}

/// The feedback object of the parent surface.
pub struct Watcher {
    feedback: WpColorManagementSurfaceFeedbackV1,
}

/// The user data of what `get_preferred` creates.
pub struct Preferred;

impl Watcher {
    /// Creates the feedback of `surface` (the mapped parent) and asks for the
    /// first reading.
    pub fn new(manager: &WpColorManagerV1, surface: &WlSurface, qh: &QueueHandle<State>) -> Watcher {
        let feedback = manager.get_surface_feedback(surface, qh, ());
        feedback.get_preferred(qh, Preferred);
        Watcher { feedback }
    }

    pub fn destroy(self) {
        self.feedback.destroy();
    }
}

impl Dispatch<WpColorManagementSurfaceFeedbackV1, ()> for State {
    fn event(
        st: &mut Self,
        fb: &WpColorManagementSurfaceFeedbackV1,
        e: wp_color_management_surface_feedback_v1::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        use wp_color_management_surface_feedback_v1::Event as E;
        let why = match e {
            E::PreferredChanged2 { .. } => "preferred_changed2",
            E::PreferredChanged { .. } => "preferred_changed",
            _ => return,
        };
        st.display.why = Some(why);
        fb.get_preferred(qh, Preferred);
    }
}

impl Dispatch<WpImageDescriptionV1, Preferred> for State {
    fn event(
        _: &mut Self,
        d: &WpImageDescriptionV1,
        e: wp_image_description_v1::Event,
        _: &Preferred,
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        use wp_image_description_v1::Event as E;
        match e {
            E::Ready { .. } | E::Ready2 { .. } => {
                d.get_information(qh, Preferred);
                // The information is its own object; the description can go.
                d.destroy();
            }
            E::Failed { cause, msg } => {
                log::error!("display: the preferred image description failed: {cause:?}: {msg}")
            }
            _ => {}
        }
    }
}

impl Dispatch<WpImageDescriptionInfoV1, Preferred> for State {
    fn event(
        st: &mut Self,
        _: &WpImageDescriptionInfoV1,
        e: wp_image_description_info_v1::Event,
        _: &Preferred,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use wp_image_description_info_v1::Event as E;
        let c = &mut st.display;
        match e {
            E::Luminances {
                min_lum,
                max_lum,
                reference_lum,
            } => {
                c.pending.min_nits = min_lum as f64 / 10000.0;
                c.pending.max_nits = max_lum as f64;
                c.pending.reference_nits = reference_lum as f64;
            }
            E::TargetLuminance { max_lum, .. } => c.pending.target_max_nits = Some(max_lum as f64),
            E::TargetMaxCll { max_cll } => c.pending.max_cll_nits = Some(max_cll as f64),
            E::TargetMaxFall { max_fall } => c.pending.max_fall_nits = Some(max_fall as f64),
            E::Done => {
                let values = std::mem::take(&mut c.pending);
                let why = c.why.take().unwrap_or("the first reading");
                c.done.push((why, values));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hdr(reference: f64, max: f64, target: Option<f64>) -> OutputValues {
        OutputValues {
            min_nits: 0.0,
            max_nits: max,
            reference_nits: reference,
            target_max_nits: target,
            max_cll_nits: Some(max),
            max_fall_nits: Some(911.0),
        }
    }

    #[test]
    fn the_scale_is_2_5375_whatever_the_outputs_reference() {
        for reference in [80.0, 203.0, 204.0, 300.0] {
            let v = surface_values(&hdr(reference, 1405.0, Some(1405.0)));
            assert!(v.hdr);
            assert_eq!(v.sdr_white_nits, 203.0);
            assert!((v.scrgb_scale() - 2.5375).abs() < 1e-6, "{reference}");
        }
    }

    #[test]
    fn the_headroom_is_the_peak_over_the_outputs_reference() {
        let v = surface_values(&hdr(203.0, 1405.0, Some(1405.0)));
        assert!((v.headroom() - 1405.0 / 203.0).abs() < 1e-9);
        let v = surface_values(&hdr(204.0, 1405.0, Some(1405.0)));
        assert!((v.headroom() - 1405.0 / 204.0).abs() < 1e-9);
        assert!((headroom(&hdr(204.0, 1405.0, Some(1405.0))) - 1405.0 / 204.0).abs() < 1e-9);
    }

    #[test]
    fn the_target_maximum_wins_over_the_maximum() {
        let o = hdr(200.0, 1405.0, Some(1000.0));
        assert_eq!(peak_nits(&o), 1000.0);
        assert!((surface_values(&o).headroom() - 5.0).abs() < 1e-9);
    }

    #[test]
    fn without_a_target_the_maximum_is_the_peak() {
        let o = hdr(200.0, 1000.0, None);
        assert_eq!(peak_nits(&o), 1000.0);
        assert!((surface_values(&o).headroom() - 5.0).abs() < 1e-9);
    }

    #[test]
    fn a_peak_at_or_below_the_reference_is_headroom_1() {
        let sdr = OutputValues {
            min_nits: 0.01,
            max_nits: 200.0,
            reference_nits: 200.0,
            ..OutputValues::default()
        };
        assert_eq!(headroom(&sdr), 1.0);
        assert_eq!(surface_values(&sdr).headroom(), 1.0);
        assert_eq!(headroom(&hdr(300.0, 250.0, None)), 1.0);
    }

    #[test]
    fn no_reference_is_headroom_1_not_infinity() {
        assert_eq!(headroom(&hdr(0.0, 1000.0, Some(1000.0))), 1.0);
        assert_eq!(surface_values(&OutputValues::default()).headroom(), 1.0);
    }

    #[test]
    fn a_zero_target_maximum_is_not_a_peak() {
        assert_eq!(peak_nits(&hdr(200.0, 1000.0, Some(0.0))), 1000.0);
    }

    #[test]
    fn kwins_default_for_an_unmapped_surface_is_recognised() {
        let default = OutputValues {
            min_nits: 0.2,
            max_nits: 80.0,
            reference_nits: 80.0,
            ..OutputValues::default()
        };
        assert!(is_unmapped_default(&default));
        assert_eq!(headroom(&default), 1.0);
        assert!(!is_unmapped_default(&hdr(203.0, 1405.0, Some(1405.0))));
    }
}
