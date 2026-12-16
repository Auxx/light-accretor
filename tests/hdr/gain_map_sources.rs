//! Gain map JPEG sources (REQ-HDR-005): the ISO 21496-1 weight and the
//! core's own gain map application, against libvips' `UHDR2scRGB`.

use crate::common::*;
use light_accretor::colour::{self, BT709, DISPLAY_P3};
use light_accretor::hdr::gainmap::{self, GainMapMeta};
use light_accretor::{source, vips};
use rs_vips::VipsImage;
use rs_vips::enums::BandFormat;

/// The ISO 21496-1 weight, written out here (not the core's code): the
/// display headroom in log2 between the capacity's minimum (at least 1) and
/// its maximum, clamped to 0..1; 1 when the maximum isn't above the minimum.
fn expected_weight(cap_min: f64, cap_max: f64, headroom: f64) -> f64 {
    let lo = cap_min.max(1.0).log2();
    let hi = cap_max.log2();
    if cap_max <= cap_min {
        return 1.0;
    }
    ((headroom.log2() - lo) / (hi - lo)).clamp(0.0, 1.0)
}

fn meta_with_capacity(cap_min: f64, cap_max: f64) -> GainMapMeta {
    GainMapMeta {
        min_content_boost: [1.0; 3],
        max_content_boost: [4.0; 3],
        gamma: [1.0; 3],
        offset_sdr: [1.0 / 64.0; 3],
        offset_hdr: [1.0 / 64.0; 3],
        hdr_capacity_min: cap_min,
        hdr_capacity_max: cap_max,
        use_base_colour_space: true,
    }
}

fn assert_close(what: &str, got: f64, want: f64) {
    assert!((got - want).abs() < 1e-9, "{what}: {got}, expected {want}");
}

/// Checks the weight at headroom 1, at the full boost and halfway in log2.
fn check_weights(what: &str, meta: &GainMapMeta) {
    let (lo, hi) = (meta.hdr_capacity_min, meta.hdr_capacity_max);
    let floor = lo.max(1.0);
    let halfway = (floor * hi).sqrt();
    for (name, h) in [
        ("headroom 1", 1.0),
        ("full boost", hi),
        ("halfway", halfway),
    ] {
        assert_close(
            &format!("{what}, {name}"),
            gainmap::weight(meta, h),
            expected_weight(lo, hi, h),
        );
    }
    // The formula itself, worked out: 0 at SDR when the minimum is 1, 1 at
    // the full boost, 0.5 halfway.
    if lo <= 1.0 {
        assert_close(what, expected_weight(lo, hi, 1.0), 0.0);
    }
    assert_close(what, expected_weight(lo, hi, hi), 1.0);
    assert_close(what, expected_weight(lo, hi, halfway), 0.5);
}

#[test]
fn gain_map_weight_is_0_at_sdr_1_at_full_boost_half_halfway() {
    // Capacity 1 to 4: headroom 1 → 0, 4 → 1, 2 (halfway in log2) → 0.5.
    let meta = meta_with_capacity(1.0, 4.0);
    check_weights("hand-built 1–4", &meta);
    assert_close("2×", gainmap::weight(&meta, 2.0), 0.5);
    // A minimum above 1 moves the start: capacity 2 to 8, halfway is 4.
    check_weights("hand-built 2–8", &meta_with_capacity(2.0, 8.0));
    // The weight is clamped to 0..1.
    assert_close("below", gainmap::weight(&meta, 0.5), 0.0);
    assert_close("above", gainmap::weight(&meta, 16.0), 1.0);
}

#[test]
fn gain_map_weight_is_1_when_the_capacity_has_no_range() {
    let meta = meta_with_capacity(4.0, 4.0);
    for h in [1.0, 2.0, 4.0, 8.0] {
        assert_close("no range", gainmap::weight(&meta, h), 1.0);
    }
}

#[test]
fn gain_map_weight_follows_the_real_metadata_of_s5_and_s8() {
    for file in ["lr/sample.jpg", "android.jpg"] {
        let s = open(file);
        let meta = GainMapMeta::read(&s.image).unwrap_or_else(|e| panic!("{file}: {e}"));
        assert!(
            meta.hdr_capacity_max > 1.0,
            "{file}: capacity max {}",
            meta.hdr_capacity_max
        );
        check_weights(file, &meta);
    }
}

/// The gain map's bytes as uchar, with its size and bands.
fn gain_map_bytes(image: &VipsImage) -> (Vec<u8>, usize, usize, usize) {
    let gm = image.get_gainmap().expect("a gain map");
    let gm = if gm.get_format().unwrap() == BandFormat::Uchar {
        gm.copy().unwrap()
    } else {
        gm.cast(BandFormat::Uchar).unwrap()
    };
    (
        gm.write_to_memory(),
        gm.get_width() as usize,
        gm.get_height() as usize,
        gm.get_bands() as usize,
    )
}

fn mul_pixels(pixels: &[f32], m: &colour::Mat) -> Vec<f32> {
    pixels
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|p| {
            let v = colour::mul(m, [p[0] as f64, p[1] as f64, p[2] as f64]);
            [v[0] as f32, v[1] as f32, v[2] as f32]
        })
        .collect()
}

/// The core's gain map application at full boost against `UHDR2scRGB`.
fn check_applied(file: &str) {
    let s = open(file);
    let meta = GainMapMeta::read(&s.image).unwrap_or_else(|e| panic!("{file}: {e}"));
    let (map, mw, mh, bands) = gain_map_bytes(&s.image);
    let (w, h) = (s.image.get_width() as usize, s.image.get_height() as usize);

    // The base image, as linear BT.709 → the base's own primaries (Display
    // P3 for S5 and S8).
    let base = floats(&source::decode(&s.image, &s.encoding).unwrap());
    let to_p3 = colour::convert(&BT709, &DISPLAY_P3);
    let back = colour::convert(&DISPLAY_P3, &BT709);
    let applied = gainmap::apply(
        &mul_pixels(&base, &to_p3),
        w,
        h,
        &map,
        mw,
        mh,
        bands,
        &meta,
        gainmap::weight(&meta, meta.hdr_capacity_max),
    );
    let mine = mul_pixels(&applied, &back);

    let reference = vips::floats(&s.image.UHDR2scRGB().unwrap()).unwrap();
    let st = stats(&mine, &reference, w);
    let msg = format!("{file}: {st}");
    // The Gain map applied class (hdr.md): ΔE ITP max 0.5, mean 0.1.
    assert!(st.max <= 0.5, "max over 0.5: {msg}");
    assert!(st.mean <= 0.1, "mean over 0.1: {msg}");
}

#[test]
fn ac_hdr_005_1_gain_map_application_matches_uhdr2scrgb_on_s5() {
    check_applied("lr/sample.jpg");
}

#[test]
fn ac_hdr_005_1_gain_map_application_matches_uhdr2scrgb_on_s8() {
    check_applied("android.jpg");
}
