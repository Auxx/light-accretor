//! Tone mapping (REQ-HDR-003, AC-FMT-005.6).

use crate::reference;
use light_accretor::hdr::tonemap::{KneeCurve, tone_map};

const KNEES: [f64; 8] = [0.25, 0.35, 0.5, 0.65, 0.75, 0.85, 0.9, 0.95];
const PEAKS: [f64; 7] = [1.5, 2.0, 4.0, 10.0, 20.0, 33.3, 50.0];

/// AC-HDR-003.1: 0.5, 1, 2, 4 and 8 map to 0.50, 0.88, 0.96, 0.98, 1.00.
const TABLE: [(f64, f64); 5] = [
    (0.5, 0.50),
    (1.0, 0.88),
    (2.0, 0.96),
    (4.0, 0.98),
    (8.0, 1.00),
];

#[test]
fn ac_hdr_003_1_the_reference_matches_the_table() {
    for (y, want) in TABLE {
        let got = reference::knee_curve(0.75, 10.0, y);
        assert!(
            (got - want).abs() <= 0.005,
            "reference({y}) = {got}, want {want}"
        );
    }
}

#[test]
fn ac_hdr_003_1_the_curve_matches_the_table() {
    let curve = KneeCurve::new(0.75, 10.0);
    for (y, want) in TABLE {
        let got = curve.map(y);
        assert!((got - want).abs() <= 0.005, "map({y}) = {got}, want {want}");
    }
}

#[test]
fn ac_hdr_003_1_identity_below_the_knee() {
    for knee in KNEES {
        let curve = KneeCurve::new(knee, 10.0);
        for i in 0..=100 {
            let y = knee * f64::from(i) / 100.0;
            assert!((curve.map(y) - y).abs() < 1e-12, "knee {knee}, y {y}");
        }
    }
}

#[test]
fn ac_hdr_003_1_slope_1_at_the_knee() {
    let h = 1e-6;
    for knee in KNEES {
        for peak in PEAKS {
            let curve = KneeCurve::new(knee, peak);
            let slope = (curve.map(knee + h) - curve.map(knee)) / h;
            assert!(
                (slope - 1.0).abs() <= 0.001,
                "knee {knee}, peak {peak}: slope {slope}"
            );
        }
    }
}

#[test]
fn ac_hdr_003_1_the_peak_maps_to_sdr_white() {
    for knee in KNEES {
        for peak in PEAKS {
            assert_eq!(
                KneeCurve::new(knee, peak).map(peak),
                1.0,
                "knee {knee}, peak {peak}"
            );
        }
    }
}

#[test]
fn ac_hdr_003_1_rises_monotonically() {
    for knee in KNEES {
        for peak in PEAKS {
            let curve = KneeCurve::new(knee, peak);
            let steps = 5000;
            let mut last = curve.map(0.0);
            for i in 1..=steps {
                let y = peak * f64::from(i) / f64::from(steps);
                let v = curve.map(y);
                assert!(v >= last, "knee {knee}, peak {peak}, y {y}: {v} < {last}");
                last = v;
            }
        }
    }
}

#[test]
fn ac_hdr_003_1_matches_the_reference() {
    for knee in KNEES {
        for peak in [0.5, 1.0, 1.5, 4.0, 10.0, 50.0] {
            let curve = KneeCurve::new(knee, peak);
            for i in 0..=400 {
                let y = f64::from(i) * 0.05;
                let want = reference::knee_curve(knee, peak, y);
                let got = curve.map(y);
                assert!(
                    (got - want).abs() < 1e-9,
                    "knee {knee}, peak {peak}, y {y}: {got} vs {want}"
                );
            }
        }
    }
}

#[test]
fn ac_hdr_003_1_a_peak_below_sdr_white_counts_as_sdr_white() {
    let curve = KneeCurve::new(0.75, 0.5);
    assert_eq!(curve.peak, 1.0);
    for y in [0.0, 0.3, 0.75, 0.9, 1.0] {
        assert!((curve.map(y) - y).abs() < 1e-12, "y {y}");
    }
    for y in [1.1, 2.0, 10.0] {
        assert_eq!(curve.map(y), 1.0, "y {y}");
    }
}

const PIXELS: [[f32; 3]; 8] = [
    [0.2, 0.4, 0.1],
    [1.0, 1.0, 1.0],
    [4.0, 2.0, 1.0],
    [10.0, 0.0, 0.0],
    [0.0, 8.0, 0.5],
    [3.0, 6.0, 9.0],
    [0.9, 0.02, 0.3],
    [25.0, 20.0, 2.5],
];

#[test]
fn ac_hdr_003_2_ratios_are_kept() {
    let curve = KneeCurve::new(0.75, 10.0);
    for px in PIXELS {
        let mut buf = px;
        tone_map(&mut buf, &curve);
        // The ratio of each channel to the brightest one is unchanged.
        let max_in = px.iter().cloned().fold(f32::MIN, f32::max);
        let max_out = buf.iter().cloned().fold(f32::MIN, f32::max);
        for c in 0..3 {
            let before = f64::from(px[c]) / f64::from(max_in);
            let after = f64::from(buf[c]) / f64::from(max_out);
            assert!(
                (before - after).abs() <= 0.001 * before.max(1e-3),
                "pixel {px:?} -> {buf:?}"
            );
        }
    }
}

#[test]
fn ac_hdr_003_2_follows_the_reference_on_a_buffer() {
    let (knee, peak) = (0.6, 6.0);
    let curve = KneeCurve::new(knee, peak);
    let mut buf: Vec<f32> = PIXELS.iter().flatten().copied().collect();
    tone_map(&mut buf, &curve);
    for (i, px) in PIXELS.iter().enumerate() {
        let want = reference::tone_map_pixel(px.map(f64::from), knee, peak);
        for c in 0..3 {
            let got = f64::from(buf[i * 3 + c]);
            assert!(
                (got - want[c]).abs() < 1e-5,
                "pixel {i} channel {c}: {got} vs {}",
                want[c]
            );
        }
    }
}

#[test]
fn ac_hdr_003_2_does_not_clip() {
    let (knee, peak) = (0.75, 10.0);
    let curve = KneeCurve::new(knee, peak);
    let mut buf = [4.0_f32, -0.5, 1.0];
    tone_map(&mut buf, &curve);
    let scale = reference::knee_curve(knee, peak, 4.0) / 4.0;
    assert!(
        buf[1] < 0.0,
        "the negative component stays negative: {buf:?}"
    );
    assert!((f64::from(buf[1]) - -0.5 * scale).abs() < 1e-5, "{buf:?}");
    assert!((f64::from(buf[0]) - 4.0 * scale).abs() < 1e-5, "{buf:?}");
}
