//! HDR results and their light levels (REQ-HDR-001, REQ-HDR-002, D-2.8).
//!
//! Waiting for task 5 (tone mapping): AC-HDR-001.1's WebP case, and the last
//! sentence of AC-HDR-002.4 (S3 written as SDR has no content light level;
//! only an SDR source's SDR result is tested here).

use std::path::{Path, PathBuf};

use crate::common::*;
use light_accretor::check::{self, Class, Expected, refs};
use light_accretor::colour::{self, BT709};
use light_accretor::encode::{HdrTransfer, Resolved, Target};
use light_accretor::hdr::light::{self, LightLevels};
use light_accretor::settings::{Fit, Format, HdrHandling, Output};
use light_accretor::source::Source;
use light_accretor::{jxl, process, vips};

const CLL: &str = "clli-max-content-light-level";
const FALL: &str = "clli-max-frame-average-light-level";

fn result_of(source: &Source, output: &Output, dir: &Path) -> (PathBuf, Resolved) {
    let w = source.decode().unwrap();
    let r = write(source, &w, output, dir);
    (r.path, r.resolved)
}

fn tags(path: &Path, format: Format) -> check::Tags {
    check::tags::read(path, format).unwrap()
}

fn cicp(path: &Path, format: Format) -> Option<(i32, i32)> {
    tags(path, format).cicp.map(|c| (c[0], c[1]))
}

fn with_hdr(name: &str, format: Format, hdr: HdrHandling) -> Output {
    let mut o = output(name, format);
    o.hdr = Some(hdr);
    o
}

fn lossless(name: &str, format: Format, hdr: HdrHandling) -> Output {
    let mut o = with_hdr(name, format, hdr);
    o.lossless = true;
    o
}

/// The content light level fields of a file, read back through libvips.
fn clli(path: &Path) -> (Option<i32>, Option<i32>) {
    init();
    let s = Source::open(path).unwrap();
    (vips::int(&s.image, CLL), vips::int(&s.image, FALL))
}

/// MaxCLL and MaxFALL of the decoded result in its own primaries, by the
/// test's own code (REQ-HDR-002).
fn decoded_levels(path: &Path, r: &Resolved) -> (f64, f64) {
    let Target::Hdr { primaries, .. } = &r.target else {
        panic!("not an HDR result");
    };
    let m = colour::convert(&BT709, &primaries.primaries());
    let d = check::decode_result(path).unwrap();
    let maxima: Vec<f64> = d
        .rgb
        .as_chunks::<3>()
        .0
        .iter()
        .map(|p| {
            let c = colour::mul(&m, [p[0] as f64, p[1] as f64, p[2] as f64]);
            c[0].max(c[1]).max(c[2]) * colour::SDR_WHITE_NITS
        })
        .collect();
    let cll = maxima.iter().cloned().fold(0.0, f64::max);
    (cll, maxima.iter().sum::<f64>() / maxima.len() as f64)
}

fn within(value: f64, expected: f64, relative: f64) -> bool {
    (value - expected).abs() <= expected.abs() * relative
}

// ---------------------------------------------------------------- REQ-HDR-001

#[test]
fn ac_hdr_001_1_an_hdr_source_gives_hlg_results_by_default() {
    let s = open("lr/sample.avif");
    let dir = temp();
    for f in [Format::Png, Format::Avif, Format::JpegXl] {
        let (path, r) = result_of(&s, &output(f.key(), f), dir.path());
        assert!(
            matches!(
                r.target,
                Target::Hdr {
                    transfer: HdrTransfer::Hlg,
                    ..
                }
            ),
            "{f}: {:?}",
            r.target
        );
        assert_eq!(cicp(&path, f), Some((9, 18)), "{f}");
    }
}

#[test]
fn ac_hdr_001_2_an_sdr_source_gives_sdr_results_by_default() {
    let s = open("android2.jpg");
    let dir = temp();
    for f in [Format::Avif, Format::Png] {
        let (path, r) = result_of(&s, &output(f.key(), f), dir.path());
        assert!(matches!(r.target, Target::Sdr { .. }), "{f}");
        assert_eq!(cicp(&path, f), Some((1, 13)), "{f}");
    }
    let (path, r) = result_of(&s, &output("jpeg", Format::Jpeg), dir.path());
    assert!(matches!(r.target, Target::Sdr { .. }));
    let loaded = Source::open(&path).unwrap();
    assert_eq!(loaded.loader, "jpegload", "the JPEG has a gain map");
}

#[test]
fn ac_hdr_001_3_a_choice_the_format_lacks_is_an_error_naming_the_choices() {
    let s = open("lr/sample.avif");
    let w = s.decode().unwrap();
    let dir = temp();
    let cases = [
        (Format::Jpeg, HdrHandling::Pq, "gain-map", "sdr"),
        (Format::Png, HdrHandling::GainMap, "hlg", "pq"),
        (Format::Webp, HdrHandling::Hlg, "sdr", "sdr"),
        (Format::Webp, HdrHandling::Pq, "sdr", "sdr"),
    ];
    for (f, h, first, last) in cases {
        let o = with_hdr(&format!("{}-{}", f.key(), h.key()), f, h);
        let path = dir.path().join(process::result_name(&s, &o).unwrap());
        let e = process::process_output(&s, &w, &o, &path)
            .expect_err(&format!("{f} with {}", h.key()))
            .to_string();
        assert!(
            e.contains(h.key()) && e.contains(first) && e.contains(last),
            "{e}"
        );
        assert!(!path.exists(), "{f} with {}: a result was written", h.key());
    }
}

// ---------------------------------------------------------------- REQ-HDR-002

#[test]
fn ac_hdr_002_1_pq_to_hlg_is_exact_after_clipping_at_1000_nits() {
    let s = open("lr/sample.avif");
    let w = s.decode().unwrap();
    let dir = temp();
    for f in [Format::JpegXl, Format::Png] {
        let o = lossless(f.key(), f, HdrHandling::Hlg);
        let (path, r) = result_of(&s, &o, dir.path());
        assert_eq!(r.depth, 16);
        assert_eq!(cicp(&path, f), Some((9, 18)), "{f}");
        let expected = check::expected(&w, &o).unwrap();
        assert_passes(f.key(), &path, &r, &expected, Class::Exact);
    }
}

#[test]
fn ac_hdr_002_2_hlg_to_pq_is_exact() {
    let s = open("resolve/hlg.png");
    let w = s.decode().unwrap();
    let dir = temp();
    let o = lossless("pq", Format::Png, HdrHandling::Pq);
    let (path, r) = result_of(&s, &o, dir.path());
    assert_eq!(r.depth, 16);
    assert_eq!(cicp(&path, Format::Png), Some((9, 16)));
    let expected = check::expected(&w, &o).unwrap();
    assert_passes("hlg to pq", &path, &r, &expected, Class::Exact);
}

#[test]
fn ac_hdr_002_3_hlg_clips_above_1000_nits_and_pq_clips_nothing() {
    let ramp = refs::ramp();
    let dir = temp();
    let limit = 1000.0 / colour::SDR_WHITE_NITS;

    // HLG: every value above 1000 nits at 1000 nits, the rest unchanged.
    let o = lossless("hlg", Format::Png, HdrHandling::Hlg);
    let (path, r) = write_reference(&ramp, &o, dir.path());
    assert_eq!(cicp(&path, Format::Png), Some((9, 18)));
    let want = Expected {
        reference: refs::Reference {
            name: "ramp-clipped".into(),
            width: ramp.width,
            height: ramp.height,
            data: ramp.data.iter().map(|v| v.min(limit as f32)).collect(),
        },
        alpha: None,
    };
    assert_passes("ramp as HLG", &path, &r, &want, Class::Exact);
    let decoded = check::decode_result(&path).unwrap();
    let peak = decoded.rgb.iter().cloned().fold(0.0f32, f32::max) as f64;
    assert!(
        within(peak, limit, 0.001),
        "the peak is {} nits, not 1000",
        peak * colour::SDR_WHITE_NITS
    );

    // PQ: the ramp's 2030 nits fit.
    let o = lossless("pq", Format::Png, HdrHandling::Pq);
    let (path, r) = write_reference(&ramp, &o, dir.path());
    assert_eq!(cicp(&path, Format::Png), Some((9, 16)));
    assert_passes(
        "ramp as PQ",
        &path,
        &r,
        &expected_of(&ramp, &o),
        Class::Exact,
    );
    let decoded = check::decode_result(&path).unwrap();
    let peak = decoded.rgb.iter().cloned().fold(0.0f32, f32::max) as f64;
    assert!(within(peak, 10.0, 0.001), "the peak is {peak}× SDR white");
}

#[test]
fn ac_hdr_002_4_png_and_avif_get_their_own_content_light_level() {
    let s = open("lr/sample.avif");
    let dir = temp();
    for f in [Format::Png, Format::Avif] {
        // Lossless: a lossy AV1 decode overshoots the brightest pixel
        // (AC-HDR-002.4, owner decision).
        let o = lossless(&format!("{}-pq", f.key()), f, HdrHandling::Pq);
        let (path, r) = result_of(&s, &o, dir.path());
        let (cll, fall) = clli(&path);
        let (cll, fall) = (
            cll.unwrap_or_else(|| panic!("{f}: no MaxCLL")) as f64,
            fall.unwrap_or_else(|| panic!("{f}: no MaxFALL")) as f64,
        );
        let (want_cll, want_fall) = decoded_levels(&path, &r);
        assert!(
            within(cll, want_cll, 0.02),
            "{f}: MaxCLL {cll}, the pixels say {want_cll}"
        );
        assert!(
            within(fall, want_fall, 0.02),
            "{f}: MaxFALL {fall}, the pixels say {want_fall}"
        );
        assert!(fall <= cll, "{f}: MaxFALL {fall} above MaxCLL {cll}");

        let o = with_hdr(&format!("{}-hlg", f.key()), f, HdrHandling::Hlg);
        let (path, _) = result_of(&s, &o, dir.path());
        let (cll, _) = clli(&path);
        let cll = cll.unwrap_or_else(|| panic!("{f} HLG: no MaxCLL"));
        assert!(cll <= 1000, "{f} HLG: MaxCLL {cll} is above 1000 nits");
    }
}

#[test]
fn ac_hdr_002_4_an_sdr_result_of_an_sdr_source_has_no_content_light_level() {
    // The SDR result of an HDR source waits for tone mapping (task 5).
    let s = open("android2.jpg");
    let dir = temp();
    for f in [Format::Png, Format::Avif] {
        let (path, _) = result_of(&s, &output(f.key(), f), dir.path());
        assert_eq!(clli(&path), (None, None), "{f}");
    }
}

#[test]
fn ac_hdr_002_4_the_sources_content_light_level_is_never_copied() {
    // S7 has a cLLI chunk. Its result is smaller, so the light levels
    // change.
    let s = open("fh.png");
    let source_cll = vips::int(&s.image, CLL).expect("S7 has a cLLI chunk");
    let mut o = with_hdr("pq", Format::Png, HdrHandling::Pq);
    o.fit = Fit::LongEdge(500);
    let dir = temp();
    let (path, r) = result_of(&s, &o, dir.path());
    let (cll, _) = clli(&path);
    let cll = cll.expect("the result has a MaxCLL") as f64;
    let (want, _) = decoded_levels(&path, &r);
    println!("S7's MaxCLL {source_cll}, the result's {cll}, its pixels say {want}");
    assert!(
        within(cll, want, 0.02),
        "MaxCLL {cll} (the source says {source_cll}), the pixels say {want}"
    );
}

#[test]
fn ac_hdr_002_5_the_jpeg_xl_intensity_target_follows_the_transfer_function() {
    let s = open("lr/sample.avif");
    let dir = temp();
    let read = |path: &Path| {
        let bytes = std::fs::read(path).unwrap();
        jxl::intensity_target(&bytes)
            .unwrap()
            .expect("the JPEG XL has an intensity target")
    };

    let o = lossless("pq", Format::JpegXl, HdrHandling::Pq);
    let (path, r) = result_of(&s, &o, dir.path());
    let (max_cll, max_fall) = decoded_levels(&path, &r);
    let want = light::intensity_target(HdrTransfer::Pq, &LightLevels { max_cll, max_fall });
    let got = read(&path);
    assert!(
        within(got, want, 0.002),
        "PQ: the intensity target is {got}, MaxCLL is {max_cll}"
    );
    assert!(got >= colour::SDR_WHITE_NITS);

    let o = lossless("hlg", Format::JpegXl, HdrHandling::Hlg);
    let (path, _) = result_of(&s, &o, dir.path());
    assert_eq!(read(&path), 1000.0);
}
