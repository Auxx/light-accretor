//! The comparison of "How conversions are checked" (REQ-FMT): what a result
//! should hold (the reference clipped to the result's gamut and range), ΔE
//! ITP statistics computed by the core's own colour code, and the classes
//! with their limits.

use std::fmt;

use crate::colour::icc::Standard;
use crate::colour::{self, BT709, BT2020, Mat, Rgb};
use crate::encode::{HdrTransfer, Resolved, Target};
use crate::settings::Format;
use crate::source::{self, Encoding, Step, Transfer};

/// How a result's gamut and range clip the reference.
#[derive(Clone, Debug)]
pub enum Clip {
    /// Nothing is clipped.
    None,
    /// To the primaries' gamut, and above SDR white (SDR) or the PQ peak.
    Range { to: Mat, back: Mat, max: f64 },
    /// HLG: clipped in scene light, which clips above 1000 nits.
    Hlg { to: Mat, back: Mat, lum: Rgb },
}

impl Clip {
    /// The clipping of a result's target.
    pub fn of(target: &Target) -> Clip {
        let standard = |s: Standard| {
            let p = s.primaries();
            (colour::convert(&BT709, &p), colour::convert(&p, &BT709), p)
        };
        match target {
            Target::Hdr {
                transfer,
                primaries,
            } => {
                let (to, back, p) = standard(*primaries);
                match transfer {
                    HdrTransfer::Pq => Clip::Range {
                        to,
                        back,
                        max: colour::PQ_PEAK,
                    },
                    HdrTransfer::Hlg => Clip::Hlg {
                        to,
                        back,
                        lum: colour::luminance(&p),
                    },
                }
            }
            Target::Sdr { primaries } => {
                let (to, back, _) = standard(*primaries);
                Clip::Range { to, back, max: 1.0 }
            }
            Target::SdrProfile { profile } => {
                match crate::colour::icc::parse(profile).and_then(|p| source::profile_to_scrgb(&p))
                {
                    Some(back) => Clip::Range {
                        to: colour::inverse(&back),
                        back,
                        max: 1.0,
                    },
                    None => Clip::None,
                }
            }
        }
    }

    /// What the result should hold for a reference pixel.
    pub fn apply(&self, px: Rgb) -> Rgb {
        match self {
            Clip::None => px,
            Clip::Range { to, back, max } => {
                let t = colour::mul(to, px).map(|v| v.clamp(0.0, *max));
                colour::mul(back, t)
            }
            Clip::Hlg { to, back, lum } => {
                let t = colour::mul(to, px);
                let scene = colour::hlg_inverse_ootf(t.map(|v| v.max(0.0)), *lum);
                let d = colour::hlg_ootf(scene.map(|v| v.clamp(0.0, 1.0)), *lum);
                colour::mul(back, d)
            }
        }
    }
}

/// ΔE ITP statistics of a result against what it should hold.
#[derive(Clone, Debug, Default)]
pub struct Stats {
    /// The largest ΔE ITP over pixels of at least 1 nit (near black one
    /// 8-bit step is ΔE ITP 7–25).
    pub max: f64,
    pub p99: f64,
    pub mean: f64,
    /// p99 and mean over pixels of at least 1 nit, as the Lossy class
    /// counts them.
    pub p99_bright: f64,
    pub mean_bright: f64,
    /// Pixels the clipping changed, in %.
    pub clipped: f64,
    /// Where `max` is: x, y, expected, got.
    pub worst: Option<(usize, usize, Rgb, Rgb)>,
    /// Pixels compared.
    pub pixels: usize,
    /// The brightest max(R,G,B) of the result over the expected image's
    /// (the **Gain map** class's peak kept); `None` where it isn't measured.
    pub peak_kept: Option<f64>,
}

impl fmt::Display for Stats {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(
            f,
            "ΔE ITP max {:.2}, p99 {:.2}, mean {:.3} (pixels of at least 1 nit; all pixels: p99 {:.2}, mean {:.3})",
            self.max, self.p99_bright, self.mean_bright, self.p99, self.mean
        )?;
        if let Some(p) = self.peak_kept {
            write!(f, "; peak kept {p:.3}")?;
        }
        Ok(())
    }
}

/// Compares `got` with `reference` clipped by `clip`; both linear BT.709,
/// RGB interleaved, `width` pixels wide. `mask` (one value per pixel)
/// leaves out pixels where it is 0, such as fully transparent ones.
pub fn compare(
    reference: &[f32],
    got: &[f32],
    width: usize,
    clip: &Clip,
    mask: Option<&[f32]>,
) -> Result<Stats, String> {
    if reference.len() != got.len() {
        return Err(format!(
            "the result has {} values, the reference {}",
            got.len(),
            reference.len()
        ));
    }
    let n = reference.len() / 3;
    let to2020 = colour::convert(&BT709, &BT2020);
    let one_nit = 1.0 / colour::SDR_WHITE_NITS;
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    let per = n.div_ceil(threads).max(4096);
    // Per thread: (ΔE values, of them those of at least 1 nit, sum, max,
    // worst, clipped count).
    type Part = (
        Vec<f32>,
        Vec<f32>,
        f64,
        f64,
        Option<(usize, Rgb, Rgb)>,
        usize,
    );
    let parts: Vec<Part> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..n)
            .step_by(per)
            .map(|start| {
                let end = (start + per).min(n);
                let to2020 = &to2020;
                scope.spawn(move || {
                    let mut des = Vec::with_capacity(end - start);
                    let mut bright = Vec::with_capacity(end - start);
                    let (mut sum, mut max, mut worst, mut clipped) = (0.0, 0.0, None, 0);
                    for i in start..end {
                        if mask.is_some_and(|m| m[i] <= 0.0) {
                            continue;
                        }
                        let px = [
                            reference[3 * i] as f64,
                            reference[3 * i + 1] as f64,
                            reference[3 * i + 2] as f64,
                        ];
                        let e = clip.apply(px);
                        if (0..3).any(|c| (e[c] - px[c]).abs() > 1e-4 * px[c].abs().max(1.0)) {
                            clipped += 1;
                        }
                        let g = [
                            got[3 * i] as f64,
                            got[3 * i + 1] as f64,
                            got[3 * i + 2] as f64,
                        ];
                        let de =
                            colour::delta_e_itp(colour::itp(e, to2020), colour::itp(g, to2020));
                        let de = if de.is_finite() { de } else { 1e9 };
                        let y = 0.2126 * e[0] + 0.7152 * e[1] + 0.0722 * e[2];
                        if y >= one_nit {
                            bright.push(de as f32);
                            if de > max {
                                max = de;
                                worst = Some((i, e, g));
                            }
                        }
                        des.push(de as f32);
                        sum += de;
                    }
                    (des, bright, sum, max, worst, clipped)
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut all = Vec::with_capacity(n);
    let mut all_bright = Vec::with_capacity(n);
    let mut s = Stats::default();
    let mut sum = 0.0;
    let mut clipped = 0;
    for (des, bright, part_sum, part_max, worst, c) in parts {
        all.extend(des);
        all_bright.extend(bright);
        sum += part_sum;
        clipped += c;
        if worst.is_some() && (s.worst.is_none() || part_max > s.max) {
            s.max = part_max;
            s.worst = worst.map(|(i, e, g)| (i % width, i / width, e, g));
        }
    }
    let count = all.len();
    if count == 0 {
        return Err("no pixels to compare".into());
    }
    let p99 = |v: &mut Vec<f32>| {
        v.sort_by(|a, b| a.total_cmp(b));
        v.get((v.len() * 99 / 100).min(v.len().saturating_sub(1)))
            .copied()
            .unwrap_or(0.0) as f64
    };
    s.p99 = p99(&mut all);
    s.mean = sum / count as f64;
    s.mean_bright = if all_bright.is_empty() {
        0.0
    } else {
        all_bright.iter().map(|v| *v as f64).sum::<f64>() / all_bright.len() as f64
    };
    s.p99_bright = p99(&mut all_bright);
    s.clipped = 100.0 * clipped as f64 / count as f64;
    s.pixels = count;
    Ok(s)
}

/// The Lossy class's limits (p99, mean).
pub const LOSSY_P99: f64 = 35.0;
pub const LOSSY_MEAN: f64 = 8.0;

/// The least share of the source's brightest value a gain map JPEG's HDR
/// rendition keeps (REQ-HDR-004).
pub const PEAK_KEPT: f64 = 0.9;

/// The classes of "How conversions are checked" and their limits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Class {
    Exact,
    Bit12,
    Bit10,
    Bit8,
    /// Lossless 8 bit whose values the conversion moved off the source's
    /// 8-bit grid: other primaries than the source's, or resized.
    Bit8Converted,
    /// Through an ICC profile; `deep` at 10 bit or more.
    Icc {
        deep: bool,
    },
    Lossy,
    /// The HDR rendition of a gain map JPEG the core made, against the
    /// source clipped to Display P3: for the synthetic references (`reference`)
    /// max 5 and mean 1.0, for samples mean 5.5 and the peak kept at least
    /// 0.9 (REQ-HDR-004).
    GainMap {
        reference: bool,
    },
    /// A gain map JPEG re-encoded at its own size: mean 4.0 (REQ-HDR-006).
    GainMapKept,
    /// A gain map JPEG resized with its gain map: mean 6.5 (REQ-SIZE-006).
    GainMapResized,
    /// A limit set by a criterion itself: max (if any), mean.
    Custom {
        max: Option<f64>,
        mean: f64,
    },
}

impl Class {
    /// The first class that fits a result (REQ-FMT). `resized`: the result
    /// was resampled.
    pub fn of(r: &Resolved, source: Option<&Encoding>, resized: bool) -> Class {
        if !r.lossless || r.format == Format::Jpeg {
            return Class::Lossy;
        }
        if let Target::SdrProfile { .. } = r.target {
            return Class::Icc {
                deep: r.depth >= 10,
            };
        }
        match (r.format, r.depth) {
            (Format::Avif, 12) => return Class::Bit12,
            (Format::Avif, 10) => return Class::Bit10,
            (_, 16) => return Class::Exact,
            _ => {}
        }
        // Tone mapping moves every value off the source's grid (REQ-HDR,
        // the Tone mapped class).
        if r.tone_map.is_some() {
            return Class::Bit8Converted;
        }
        // Lossless 8 bit: exact only for an 8-bit source with the same
        // encoding, signalled the same way (not through an ICC profile).
        let same = match (source, &r.target) {
            (Some(e), Target::Sdr { primaries }) => {
                e.bits == 8
                    && matches!(e.step, Step::Cicp | Step::Default)
                    && e.transfer == Transfer::Srgb
                    && e.kept == source::Kept::Standard(*primaries)
            }
            _ => false,
        };
        if same && !resized {
            return Class::Exact;
        }
        let converted = resized
            || match (source, &r.target) {
                (Some(e), Target::Sdr { primaries }) => {
                    e.kept != source::Kept::Standard(*primaries)
                }
                _ => false,
            };
        if converted {
            Class::Bit8Converted
        } else {
            Class::Bit8
        }
    }

    /// (max, p99, mean) limits; `None` where there is no limit.
    pub fn limits(self) -> (Option<f64>, Option<f64>, f64) {
        match self {
            Class::Exact => (Some(0.1), None, 0.01),
            Class::Bit12 => (Some(0.5), None, 0.2),
            Class::Bit10 => (Some(1.5), None, 0.7),
            Class::Bit8 => (Some(2.0), None, 0.3),
            Class::Bit8Converted => (Some(4.0), None, 1.0),
            Class::Icc { deep: true } => (Some(6.0), None, 0.7),
            Class::Icc { deep: false } => (Some(10.0), None, 1.5),
            Class::Lossy => (None, Some(LOSSY_P99), LOSSY_MEAN),
            Class::GainMap { reference: true } => (Some(5.0), None, 1.0),
            Class::GainMap { reference: false } => (None, None, 5.5),
            Class::GainMapKept => (None, None, 4.0),
            Class::GainMapResized => (None, None, 6.5),
            Class::Custom { max, mean } => (max, None, mean),
        }
    }

    /// Whether the statistics are within the class's limits. Every class
    /// counts max, p99 and mean over pixels of at least 1 nit: near black,
    /// one 8-bit step is ΔE ITP 7–25.
    pub fn passes(self, s: &Stats) -> bool {
        let (max, p99, mean) = self.limits();
        // The Gain map class's samples must also keep the source's peak.
        let peak = match self {
            Class::GainMap { reference: false } => s.peak_kept.is_some_and(|p| p >= PEAK_KEPT),
            _ => true,
        };
        peak && max.is_none_or(|m| s.max <= m)
            && p99.is_none_or(|p| s.p99_bright <= p)
            && s.mean_bright <= mean
    }

    pub fn name(self) -> String {
        match self {
            Class::Exact => "Exact".into(),
            Class::Bit12 => "12 bit".into(),
            Class::Bit10 => "10 bit".into(),
            Class::Bit8 => "8 bit".into(),
            Class::Bit8Converted => "8 bit, converted".into(),
            Class::Icc { deep: true } => "ICC (10 bit or more)".into(),
            Class::Icc { deep: false } => "ICC (8 bit)".into(),
            Class::Lossy => "Lossy".into(),
            Class::GainMap { .. } => "Gain map".into(),
            Class::GainMapKept => "Gain map kept".into(),
            Class::GainMapResized => "Gain map resized".into(),
            Class::Custom { .. } => "criterion's own".into(),
        }
    }

    pub fn limit_text(self) -> String {
        let (max, p99, mean) = self.limits();
        let mut parts = Vec::new();
        if let Some(m) = max {
            parts.push(format!("max {m}"));
        }
        if let Some(p) = p99 {
            parts.push(format!("p99 {p}"));
        }
        parts.push(format!("mean {mean}"));
        if self == (Class::GainMap { reference: false }) {
            parts.push(format!("peak kept at least {PEAK_KEPT}"));
        }
        parts.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_images_have_no_difference() {
        let r = crate::check::refs::patches();
        let s = compare(&r.data, &r.data, r.width, &Clip::None, None).unwrap();
        assert_eq!(s.max, 0.0);
        assert_eq!(s.mean, 0.0);
        assert!(Class::Exact.passes(&s));
    }

    fn stats(max: f64, mean: f64, peak_kept: Option<f64>) -> Stats {
        Stats {
            max,
            mean,
            mean_bright: mean,
            peak_kept,
            ..Stats::default()
        }
    }

    /// The Gain map class (hdr.md): references max 5, mean 1.0; samples mean
    /// 5.5 and the peak kept at least 0.9.
    #[test]
    fn gain_map_class_limits_and_peak_rule() {
        let refs = Class::GainMap { reference: true };
        assert!(refs.passes(&stats(5.0, 1.0, None)));
        assert!(!refs.passes(&stats(5.1, 0.5, None)), "max");
        assert!(!refs.passes(&stats(3.0, 1.1, None)), "mean");
        let samples = Class::GainMap { reference: false };
        assert!(samples.passes(&stats(30.0, 5.5, Some(0.9))), "no max");
        assert!(!samples.passes(&stats(1.0, 5.6, Some(1.0))), "mean");
        assert!(!samples.passes(&stats(1.0, 1.0, Some(0.89))), "peak");
        assert!(!samples.passes(&stats(1.0, 1.0, None)), "peak not measured");
        assert!(samples.name().contains("Gain map"));
        assert!(samples.limit_text().contains("5.5"));
    }

    #[test]
    fn gain_map_kept_and_resized_limits() {
        assert!(Class::GainMapKept.passes(&stats(99.0, 4.0, None)));
        assert!(!Class::GainMapKept.passes(&stats(1.0, 4.1, None)));
        assert!(Class::GainMapResized.passes(&stats(99.0, 6.5, None)));
        assert!(!Class::GainMapResized.passes(&stats(1.0, 6.6, None)));
        assert_ne!(Class::GainMapKept.name(), Class::GainMapResized.name());
    }

    #[test]
    fn hlg_clips_above_1000_nits() {
        let clip = Clip::of(&Target::Hdr {
            transfer: HdrTransfer::Hlg,
            primaries: Standard::Bt2020,
        });
        let e = clip.apply([10.0, 10.0, 10.0]);
        assert!((e[1] - 1000.0 / 203.0).abs() < 1e-6, "{e:?}");
        let e = clip.apply([2.0, 2.0, 2.0]);
        assert!((e[1] - 2.0).abs() < 1e-9);
    }
}
