//! Tone mapping (REQ-HDR-003, AC-FMT-005.6).

use std::path::{Path, PathBuf};

use crate::common::*;
use crate::reference;
use light_accretor::check::{self, Class, Expected, Reference, refs};
use light_accretor::colour::{self, BT709, BT2020};
use light_accretor::encode::{self, Resolved, Target};
use light_accretor::hdr::peak::{self, PeakOrigin};
use light_accretor::hdr::tonemap::{KneeCurve, tone_map};
use light_accretor::settings::{BitDepth, Format, HdrHandling, Output};
use light_accretor::source::{Source, Working};
use light_accretor::vips;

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

// ---------------------------------------------------------------- SDR results

const CLL: &str = "clli-max-content-light-level";
const FALL: &str = "clli-max-frame-average-light-level";

/// A lossless 8-bit SDR PNG output with the given knee.
fn sdr_png(name: &str, knee: f64) -> Output {
    let mut o = output(name, Format::Png);
    o.hdr = Some(HdrHandling::Sdr);
    o.bit_depth = BitDepth::Bits(8);
    o.knee = knee;
    o
}

fn result_of(source: &Source, output: &Output, dir: &Path) -> (PathBuf, Resolved) {
    let w = source.decode().unwrap();
    let r = write(source, &w, output, dir);
    (r.path, r.resolved)
}

fn within(value: f64, expected: f64, relative: f64) -> bool {
    (value - expected).abs() <= expected.abs() * relative
}

/// The result's primaries, as matrices from and to linear BT.709.
fn matrices(r: &Resolved) -> (colour::Mat, colour::Mat) {
    let Target::Sdr { primaries } = &r.target else {
        panic!("not an SDR result with standard primaries: {:?}", r.target);
    };
    let p = primaries.primaries();
    (colour::convert(&BT709, &p), colour::convert(&p, &BT709))
}

fn max_of(c: [f64; 3]) -> f64 {
    c[0].max(c[1]).max(c[2])
}

fn pixels(rgb: &[f32]) -> impl Iterator<Item = [f64; 3]> + '_ {
    rgb.as_chunks::<3>()
        .0
        .iter()
        .map(|p| [p[0] as f64, p[1] as f64, p[2] as f64])
}

/// The source tone-mapped by the test's own curve in the result's primaries
/// (REQ-HDR-003); the check's evaluation clips it to the result's gamut.
fn tone_mapped(w: &Working, r: &Resolved, knee: f64, peak: f64) -> Expected {
    let (to, back) = matrices(r);
    let mut data = Vec::new();
    for px in pixels(&floats(w)) {
        let mapped = reference::tone_map_pixel(colour::mul(&to, px), knee, peak);
        data.extend(colour::mul(&back, mapped).map(|v| v as f32));
    }
    Expected {
        reference: Reference {
            name: "tone-mapped".into(),
            width: w.width() as usize,
            height: w.height() as usize,
            data,
        },
        alpha: None,
    }
}

/// The 99.9th percentile of max(R,G,B) in BT.2020, by the test's own code.
fn p999_in_bt2020(w: &Working) -> f64 {
    let m = colour::convert(&BT709, &BT2020);
    let mut maxima: Vec<f64> = pixels(&floats(w))
        .map(|p| max_of(colour::mul(&m, p)))
        .collect();
    maxima.sort_by(|a, b| a.total_cmp(b));
    let i = ((maxima.len() as f64 * 0.999) as usize).min(maxima.len() - 1);
    maxima[i]
}

fn mean_luminance(rgb: &[f32]) -> f64 {
    let y = colour::luminance(&BT709);
    let n = rgb.len() / 3;
    pixels(rgb)
        .map(|p| y[0] * p[0] + y[1] * p[1] + y[2] * p[2])
        .sum::<f64>()
        / n as f64
}

fn clli(path: &Path) -> (Option<i32>, Option<i32>) {
    init();
    let s = Source::open(path).unwrap();
    (vips::int(&s.image, CLL), vips::int(&s.image, FALL))
}

// ---------------------------------------------------------------- REQ-HDR-001

/// The `ramp` reference as a 16-bit PQ PNG with `cICP` 1/16: HDR with sRGB
/// (BT.709) primaries.
fn pq_png_with_srgb_primaries(dir: &Path) -> PathBuf {
    use rs_vips::voption::{Setter, VOption};
    init();
    let w = refs::ramp().to_working().unwrap();
    let mut img = w
        .rgb
        .scRGB2CICP_with_opts(
            VOption::new()
                .set("colour_primaries", 1)
                .set("transfer_characteristics", 16)
                .set("depth", 16),
        )
        .unwrap();
    vips::remove_colour_metadata(&mut img);
    img.set_int("cicp-colour-primaries", 1).unwrap();
    img.set_int("cicp-transfer-characteristics", 16).unwrap();
    img.set_int("cicp-matrix-coefficients", 0).unwrap();
    img.set_int("cicp-full-range-flag", 1).unwrap();
    let bytes = img
        .pngsave_buffer_with_opts(VOption::new().set("bitdepth", 16))
        .unwrap();
    let path = dir.join("ramp-pq-srgb.png");
    std::fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn ac_hdr_003_an_sdr_result_keeps_the_hdr_sources_srgb_primaries() {
    // REQ-FMT-006: "keep" is the source's primaries; only HDR results fall
    // back to BT.2020.
    let dir = temp();
    let s = Source::open(&pq_png_with_srgb_primaries(dir.path())).unwrap();
    assert!(s.encoding.is_hdr(), "{:?}", s.encoding);
    let r = encode::resolve(&sdr_png("sdr", 0.75), &s.encoding).unwrap();
    assert_eq!(
        r.target,
        Target::Sdr {
            primaries: light_accretor::colour::icc::Standard::Srgb
        }
    );
    // An HDR result of the same source is BT.2020.
    let mut hdr = output("hdr", Format::Png);
    hdr.hdr = Some(HdrHandling::Pq);
    assert!(matches!(
        encode::resolve(&hdr, &s.encoding).unwrap().target,
        Target::Hdr {
            primaries: light_accretor::colour::icc::Standard::Bt2020,
            ..
        }
    ));
}

#[test]
fn ac_hdr_001_1_an_hdr_source_gives_an_sdr_result_as_webp() {
    let s = open("lr/sample.avif");
    let dir = temp();
    let (path, r) = result_of(&s, &output("webp", Format::Webp), dir.path());
    assert!(matches!(r.target, Target::Sdr { .. }), "{:?}", r.target);
    let loaded = Source::open(&path).unwrap();
    assert_eq!(loaded.loader, "webpload");
    assert!(!loaded.encoding.is_hdr(), "{:?}", loaded.encoding);
}

// ---------------------------------------------------------------- REQ-HDR-002

#[test]
fn ac_hdr_002_4_an_sdr_result_of_an_hdr_source_has_no_content_light_level() {
    let s = open("lr/sample.avif");
    assert!(
        vips::int(&s.image, CLL).is_some(),
        "S3 has a MaxCLL of its own, which must not be copied"
    );
    let dir = temp();
    for f in [Format::Png, Format::Avif] {
        let mut o = output(f.key(), f);
        o.hdr = Some(HdrHandling::Sdr);
        let (path, r) = result_of(&s, &o, dir.path());
        assert!(matches!(r.target, Target::Sdr { .. }), "{f}");
        assert_eq!(clli(&path), (None, None), "{f}");
    }
}

// ---------------------------------------------------------------- REQ-HDR-003

#[test]
fn ac_hdr_003_3_the_peak_is_the_files_content_light_level() {
    for (file, nits) in [("lr/sample.avif", 704.0), ("fh.png", 562.0)] {
        let s = open(file);
        let p = peak::of_source(&s, &s.decode().unwrap()).unwrap();
        assert_eq!(p.origin, PeakOrigin::ContentLightLevel, "{file}");
        assert!(within(p.nits(), nits, 0.001), "{file}: {} nits", p.nits());
    }
}

#[test]
fn ac_hdr_003_3_the_peak_is_the_jpeg_xl_intensity_target() {
    // S13 is 36 MP: it is only opened, and its pixels are never decoded.
    for (file, nits) in [("lr/sample.jxl", 704.0), ("lr/sample-large.jxl", 604.0)] {
        let s = open(file);
        let p = peak::of_source(&s, &s.decode().unwrap()).unwrap();
        assert_eq!(p.origin, PeakOrigin::IntensityTarget, "{file}");
        assert!(within(p.nits(), nits, 0.001), "{file}: {} nits", p.nits());
    }
}

#[test]
fn ac_hdr_003_3_without_light_levels_the_peak_is_measured_in_bt2020() {
    for file in ["resolve/pq.png", "resolve/hlg.png"] {
        let s = open(file);
        assert_eq!(vips::int(&s.image, CLL), None, "{file} has a MaxCLL");
        let w = s.decode().unwrap();
        let p = peak::of_source(&s, &w).unwrap();
        assert_eq!(p.origin, PeakOrigin::Measured, "{file}");
        let want = p999_in_bt2020(&w);
        assert!(
            within(p.value, want, 0.01),
            "{file}: the core finds {}×, the test {want}×",
            p.value
        );
    }
}

#[test]
fn ac_hdr_003_3_the_ramps_peak_is_9_96() {
    let ramp = refs::ramp().to_working().unwrap();
    let p = peak::measure(&ramp).unwrap();
    assert_eq!(p.origin, PeakOrigin::Measured);
    assert!(within(p.value, 9.96, 0.01), "{}×", p.value);
}

#[test]
fn ac_hdr_003_4_sdr_results_match_the_source_tone_mapped_by_the_reference() {
    let dir = temp();
    for file in [
        "lr/sample.avif",
        "lr/sample.jxl",
        "fh.png",
        "resolve/pq.png",
    ] {
        let s = open(file);
        let w = s.decode().unwrap();
        let knee = 0.75;
        // A name per source: libvips caches loads by file name.
        let o = sdr_png(&format!("sdr-{}", file.replace('/', "-")), knee);
        let (path, r) = result_of(&s, &o, dir.path());
        assert_eq!(r.depth, 8, "{file}");
        let peak = peak::of_source(&s, &w).unwrap().value;
        let expected = tone_mapped(&w, &r, knee, peak);
        assert_passes(file, &path, &r, &expected, Class::Bit8Converted);
    }
}

#[test]
fn ac_hdr_003_5_tone_mapping_does_not_darken_the_picture() {
    let dir = temp();
    for file in ["lr/sample.avif", "fh.png"] {
        let s = open(file);
        let w = s.decode().unwrap();
        let (path, r) = result_of(&s, &sdr_png("sdr", 0.75), dir.path());
        let (to, back) = matrices(&r);
        // The same source simply clipped at SDR white, in the result's
        // primaries.
        let mut clipped = Vec::new();
        for px in pixels(&floats(&w)) {
            let c = colour::mul(&to, px).map(|v| v.clamp(0.0, 1.0));
            clipped.extend(colour::mul(&back, c).map(|v| v as f32));
        }
        let mapped = mean_luminance(&check::decode_result(&path).unwrap().rgb);
        let clipped = mean_luminance(&clipped);
        println!("{file}: tone mapped {mapped:.3}, clipped {clipped:.3}");
        assert!(
            within(mapped, clipped, 0.10),
            "{file}: mean luminance {mapped} against {clipped} when clipped"
        );
    }
}

#[test]
fn ac_hdr_003_6_a_lower_knee_darkens_only_the_highlights() {
    let s = open("lr/sample.avif");
    let w = s.decode().unwrap();
    let dir = temp();
    let (low_path, r) = result_of(&s, &sdr_png("knee-050", 0.5), dir.path());
    let (high_path, _) = result_of(&s, &sdr_png("knee-095", 0.95), dir.path());
    let low = check::decode_result(&low_path).unwrap().rgb;
    let high = check::decode_result(&high_path).unwrap().rgb;
    let (to, _) = matrices(&r);
    let source = floats(&w);

    let y = colour::luminance(&BT709);
    let lum = |p: [f64; 3]| y[0] * p[0] + y[1] * p[1] + y[2] * p[2];
    let (mut n_high, mut sum_low, mut sum_high, mut brighter) = (0usize, 0.0, 0.0, 0usize);
    let mut shadows = 0usize;
    for (i, src) in pixels(&source).enumerate() {
        let max = max_of(colour::mul(&to, src));
        let at = |buf: &[f32]| [buf[3 * i], buf[3 * i + 1], buf[3 * i + 2]].map(f64::from);
        if max < 0.5 {
            shadows += 1;
            assert_eq!(at(&low), at(&high), "pixel {i} is below 0.5× SDR white");
        } else if (1.0..=3.0).contains(&max) {
            n_high += 1;
            sum_low += lum(at(&low));
            sum_high += lum(at(&high));
            if lum(at(&low)) > lum(at(&high)) + 0.005 {
                brighter += 1;
            }
        }
    }
    assert!(shadows > 0, "S3 has no pixel below 0.5× SDR white");
    assert!(n_high > 0, "S3 has no pixel between 1× and 3× SDR white");
    println!(
        "{n_high} highlight pixels: mean luminance {} (knee 0.5), {} (knee 0.95)",
        sum_low / n_high as f64,
        sum_high / n_high as f64
    );
    assert!(
        sum_low < sum_high * 0.98,
        "knee 0.5 isn't darker in the highlights: {sum_low} against {sum_high}"
    );
    assert_eq!(brighter, 0, "pixels brighter with knee 0.5 than with 0.95");
}

#[test]
fn ac_hdr_003_7_a_knee_outside_its_range_or_step_is_an_error() {
    let s = open("lr/sample.avif");
    for knee in [0.2, 1.0, 0.77] {
        let mut o = sdr_png("sdr", knee);
        o.knee = knee;
        let e = encode::resolve(&o, &s.encoding)
            .expect_err(&format!("knee {knee}"))
            .to_string();
        assert!(
            e.contains("knee") && e.contains("0.25") && e.contains("0.95") && e.contains("0.05"),
            "knee {knee}: {e}"
        );
    }
}

#[test]
fn ac_hdr_003_7_the_ends_of_the_range_and_its_steps_are_accepted() {
    let s = open("lr/sample.avif");
    for knee in [0.25, 0.3, 0.75, 0.95] {
        encode::resolve(&sdr_png("sdr", knee), &s.encoding)
            .unwrap_or_else(|e| panic!("knee {knee}: {e}"));
    }
}

#[test]
fn ac_hdr_003_7_the_error_stops_the_result() {
    let s = open("lr/sample.avif");
    let w = s.decode().unwrap();
    let dir = temp();
    let o = sdr_png("sdr", 0.77);
    let path = dir.path().join("never.png");
    let e = light_accretor::process::process_output(&s, &w, &o, &path).unwrap_err();
    assert!(e.to_string().contains("knee"), "{e}");
    assert!(!path.exists());
}
