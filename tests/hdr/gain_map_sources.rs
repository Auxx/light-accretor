//! Gain map JPEG sources (REQ-HDR-005 to 007): the ISO 21496-1 weight, the
//! core's own gain map application against libvips' `UHDR2scRGB`, and the
//! results made from them.

use crate::common::*;
use light_accretor::check::{self, Class};
use light_accretor::colour::{self, BT709, DISPLAY_P3};
use light_accretor::encode::{Resolved, Target};
use light_accretor::hdr::gainmap::{self, GainMapMeta};
use light_accretor::settings::{BitDepth, Format, HdrHandling, Output};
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
    // P3 for S5 and S8). UHDR2scRGB decodes the base through its ICC profile
    // (lcms, which is 1–4% off in the darkest values: S5 code 12 is 0.00380,
    // not the exact 0.00363), while the core's own decode is exact. To
    // test the gain map application alone, this test decodes the base the
    // way UHDR2scRGB does; with the exact decode the same check gives max
    // 1.42 / mean 0.19 (S5) and max 2.50 / mean 0.29 (S8).
    let mut like_uhdr = s.encoding.clone();
    like_uhdr.cicp = None;
    like_uhdr.step = source::Step::Icc;
    let base = floats(&source::decode(&s.image, &like_uhdr).unwrap());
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

// ---------------------------------------------------------------- results

const SOURCES: [&str; 2] = ["lr/sample.jpg", "android.jpg"];

/// A lossless output; `depth` of 0 leaves the bit depth to the format.
fn lossless(name: &str, format: Format, hdr: HdrHandling, depth: u8) -> Output {
    let mut o = Output::new(name, format);
    o.hdr = Some(hdr);
    o.lossless = true;
    if depth > 0 {
        o.bit_depth = BitDepth::Bits(depth);
    }
    o
}

/// The core's own HDR rendition of a source (REQ-HDR-005), as an expected
/// image sized as the output says.
fn rendition_of(s: &source::Source, o: &Output) -> check::Expected {
    let working = gainmap::rendition(s).unwrap_or_else(|e| panic!("{}: {e}", s.path.display()));
    check::expected(&working, o).unwrap()
}

/// The largest luminance (0.2126 R + 0.7152 G + 0.0722 B, linear BT.709) of a
/// decoded result, in nits: how the spike measured the peaks of S5 and S8.
fn luminance_peak_nits(path: &std::path::Path) -> f64 {
    let d = check::decode_result(path).unwrap();
    d.rgb
        .as_chunks::<3>()
        .0
        .iter()
        .map(|p| 0.2126 * p[0] as f64 + 0.7152 * p[1] as f64 + 0.0722 * p[2] as f64)
        .fold(0.0, f64::max)
        * colour::SDR_WHITE_NITS
}

/// The largest max(R,G,B) of a decoded result in its own primaries, in nits.
fn peak_nits(path: &std::path::Path, r: &Resolved) -> f64 {
    let Target::Hdr { primaries, .. } = &r.target else {
        panic!("not an HDR result: {:?}", r.target);
    };
    let m = colour::convert(&BT709, &primaries.primaries());
    let d = check::decode_result(path).unwrap();
    d.rgb
        .as_chunks::<3>()
        .0
        .iter()
        .map(|p| {
            let c = colour::mul(&m, [p[0] as f64, p[1] as f64, p[2] as f64]);
            c[0].max(c[1]).max(c[2])
        })
        .fold(0.0, f64::max)
        * colour::SDR_WHITE_NITS
}

#[test]
fn ac_hdr_005_2_s5_and_s8_as_lossless_pq_jpeg_xl_are_exact_and_peak_where_the_boost_says() {
    let dir = temp();
    for (file, want_nits) in [("lr/sample.jpg", 709.0), ("android.jpg", 1018.0)] {
        let s = open(file);
        let o = lossless("pq", Format::JpegXl, HdrHandling::Pq, 0);
        let p = write(&s, &s.decode().unwrap(), &o, dir.path());
        assert_eq!(p.resolved.depth, 16, "{file}");
        let expected = rendition_of(&s, &o);
        assert_passes(file, &p.path, &p.resolved, &expected, Class::Exact);
        let peak = luminance_peak_nits(&p.path);
        assert!(
            (peak - want_nits).abs() <= want_nits * 0.02,
            "{file}: the peak is {peak:.0} nits, expected {want_nits} (within 2%)"
        );
    }
}

#[test]
fn ac_hdr_005_3_s8_as_lossless_12_bit_hlg_avif_matches_the_rendition_clipped_at_1000_nits() {
    let s = open("android.jpg");
    let dir = temp();
    let o = lossless("hlg", Format::Avif, HdrHandling::Hlg, 12);
    let p = write(&s, &s.decode().unwrap(), &o, dir.path());
    assert_eq!(p.resolved.depth, 12);
    // The check clips the expected image at 1000 nits for an HLG result.
    let expected = rendition_of(&s, &o);
    let class = class(&p.resolved, &s.encoding, false);
    assert!(matches!(class, Class::Bit12), "{class:?}");
    assert_passes("S8 HLG AVIF", &p.path, &p.resolved, &expected, class);
    // The rendition does go above SDR white: the result isn't the base image.
    let peak = peak_nits(&p.path, &p.resolved);
    assert!(peak > 2.0 * colour::SDR_WHITE_NITS, "peak {peak:.0} nits");
}

#[test]
fn ac_hdr_005_4_no_pq_or_hlg_result_carries_a_gain_map() {
    let dir = temp();
    for file in SOURCES {
        let s = open(file);
        let w = s.decode().unwrap();
        for (name, format, hdr, depth) in [
            ("pq-jxl", Format::JpegXl, HdrHandling::Pq, 0),
            ("hlg-jxl", Format::JpegXl, HdrHandling::Hlg, 0),
            ("pq-avif", Format::Avif, HdrHandling::Pq, 12),
            ("hlg-avif", Format::Avif, HdrHandling::Hlg, 10),
            ("pq-png", Format::Png, HdrHandling::Pq, 0),
        ] {
            let o = lossless(name, format, hdr, depth);
            let p = write(&s, &w, &o, dir.path());
            let loaded = source::Source::open(&p.path).unwrap();
            let what = format!("{file} as {name}");
            assert_ne!(loaded.loader, "uhdrload", "{what}");
            let fields = vips::fields(&loaded.image);
            let gm: Vec<_> = fields.iter().filter(|f| f.starts_with("gainmap")).collect();
            assert!(gm.is_empty(), "{what} has {gm:?}");
            assert!(
                loaded.image.get_gainmap().is_none(),
                "{what} has a gain map"
            );
            // It is a real HDR result: it goes above SDR white.
            let peak = peak_nits(&p.path, &p.resolved);
            assert!(
                peak > 1.5 * colour::SDR_WHITE_NITS,
                "{what}: {peak:.0} nits"
            );
        }
    }
}

/// The base image of a gain map JPEG source decoded as an SDR source:
/// `jpegload` ignores the gain map (REQ-HDR-007).
fn base_decoded_as_sdr(file: &str) -> check::Expected {
    init();
    let path = sample(file);
    let image = rs_vips::VipsImage::jpegload(path.to_str().unwrap()).unwrap();
    let encoding = source::recognise(&image, "jpegload").unwrap();
    assert_eq!(
        encoding.kept,
        source::Kept::Standard(light_accretor::colour::icc::Standard::DisplayP3),
        "{file}'s base image is Display P3"
    );
    let working = source::decode(&image.autorot().unwrap(), &encoding).unwrap();
    check::Expected {
        reference: check::Reference::from_working("base", &working).unwrap(),
        alpha: None,
    }
}

#[test]
fn ac_hdr_007_1_sdr_png_results_match_the_base_image() {
    let dir = temp();
    for file in SOURCES {
        let s = open(file);
        let o = lossless("sdr", Format::Png, HdrHandling::Sdr, 8);
        let p = write(&s, &s.decode().unwrap(), &o, dir.path());
        assert_eq!(p.resolved.depth, 8, "{file}");
        assert_eq!(
            p.resolved.tone_map, None,
            "{file}: the base image isn't tone-mapped"
        );
        assert_eq!(
            p.resolved.target,
            Target::Sdr {
                primaries: light_accretor::colour::icc::Standard::DisplayP3
            },
            "{file}: the primaries are kept"
        );
        assert_passes(
            file,
            &p.path,
            &p.resolved,
            &base_decoded_as_sdr(file),
            Class::Bit8,
        );
    }
}

#[test]
fn ac_hdr_007_2_an_sdr_jpeg_result_has_no_gain_map_and_no_hdrgm_xmp() {
    let s = open("lr/sample.jpg");
    let dir = temp();
    let mut o = Output::new("sdr-jpeg", Format::Jpeg);
    o.hdr = Some(HdrHandling::Sdr);
    let p = write(&s, &s.decode().unwrap(), &o, dir.path());
    assert_eq!(
        p.resolved.tone_map, None,
        "the base image isn't tone-mapped"
    );
    let loaded = source::Source::open(&p.path).unwrap();
    assert_eq!(loaded.loader, "jpegload", "the JPEG has a gain map");
    assert!(
        vips::fields(&loaded.image)
            .iter()
            .all(|f| !f.starts_with("gainmap")),
        "gainmap fields in the result"
    );
    let bytes = std::fs::read(&p.path).unwrap();
    assert!(
        !bytes.windows(5).any(|w| w == b"hdrgm"),
        "the result's XMP names hdrgm"
    );
}

/// libvips decodes a gain map JPEG's base image through `jpegload_buffer`,
/// which rewrites `vips-loader` on the image it caches for the file name: a
/// second `Source::open` of the same file must still say `uhdrload`.
#[test]
fn a_gain_map_jpeg_opens_again_after_its_pixels_were_decoded() {
    let s = open("lr/sample.jpg");
    vips::floats(&s.image.UHDR2scRGB().unwrap()).unwrap();
    let again = source::Source::open(&sample("lr/sample.jpg")).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(again.loader, "uhdrload");
}

// ------------------------------------------------- gain map JPEG → gain map JPEG

/// A gain map JPEG output at the source's own size.
fn gain_map_output(name: &str) -> Output {
    let mut o = Output::new(name, Format::Jpeg);
    o.hdr = Some(HdrHandling::GainMap);
    o
}

fn hdr_floats(image: &VipsImage) -> Vec<f32> {
    vips::floats(&image.UHDR2scRGB().unwrap()).unwrap()
}

#[test]
fn ac_hdr_006_1_s5_and_s8_as_gain_map_jpegs_at_their_own_size_keep_their_gain_map() {
    let dir = temp();
    for file in SOURCES {
        let s = open(file);
        let o = gain_map_output("same");
        let p = write(&s, &s.decode().unwrap(), &o, dir.path());
        assert!(p.resolved.gain_map, "{file}");
        assert_eq!(p.resolved.tone_map, None, "{file}: nothing is tone-mapped");
        let result = VipsImage::new_from_file(p.path.to_str().unwrap()).unwrap();
        assert!(result.get_gainmap().is_some(), "{file}: no gain map");
        let (w, h) = (s.image.get_width(), s.image.get_height());
        assert_eq!((result.get_width(), result.get_height()), (w, h), "{file}");
        let st = stats(&hdr_floats(&result), &hdr_floats(&s.image), w as usize);
        println!("AC-HDR-006.1 {file}: {st}");
        // The Gain map kept class (hdr.md): mean 4.0.
        assert!(st.mean <= 4.0, "{file}: mean over 4.0: {st}");
    }
}

#[test]
fn ac_hdr_006_2_the_gain_map_keeps_its_bands_size_and_boost() {
    let dir = temp();
    // (file, bands, whether the gain map is at the image's full size)
    for (file, bands, full) in [("lr/sample.jpg", 3, true), ("android.jpg", 1, false)] {
        let s = open(file);
        let p = write(
            &s,
            &s.decode().unwrap(),
            &gain_map_output("same"),
            dir.path(),
        );
        let result = VipsImage::new_from_file(p.path.to_str().unwrap()).unwrap();
        let gm = result
            .get_gainmap()
            .unwrap_or_else(|| panic!("{file}: no gain map"));
        let own_gm = s.image.get_gainmap().unwrap();
        // The gain map keeps the source's own size, which is about the
        // image's size over its scale factor (S8: 505×505 for 2272×2274).
        assert_eq!(
            (gm.get_width(), gm.get_height()),
            (own_gm.get_width(), own_gm.get_height()),
            "{file}: the gain map's size"
        );
        assert_eq!(gm.get_bands(), bands, "{file}: bands");
        if full {
            assert_eq!(
                (gm.get_width(), gm.get_height()),
                (result.get_width(), result.get_height()),
                "{file}: the gain map isn't at full size"
            );
        }
        let own = GainMapMeta::read(&s.image).unwrap();
        let kept = GainMapMeta::read(&result).unwrap();
        for c in 0..3 {
            assert!(
                (kept.max_content_boost[c] - own.max_content_boost[c]).abs()
                    <= 1e-3 * own.max_content_boost[c],
                "{file}: max-content-boost {:?}, expected {:?}",
                kept.max_content_boost,
                own.max_content_boost
            );
        }
        assert!(
            (kept.hdr_capacity_max - own.hdr_capacity_max).abs() <= 1e-3 * own.hdr_capacity_max,
            "{file}: hdr-capacity-max {}, expected {}",
            kept.hdr_capacity_max,
            own.hdr_capacity_max
        );
    }
}
