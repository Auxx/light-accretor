//! REQ-SIZE: sizing (docs/requirements/sizing.md). Tests are named after
//! the acceptance criteria they prove.
//!
//! Waiting for part 2b, task 4: AC-SIZE-006.1 to 006.3 (resizing gain map
//! JPEGs into gain map JPEGs).

mod common;

use common::*;
use light_accretor::check::{self, Class, refs};
use light_accretor::hdr::gainmap;
use light_accretor::settings::{Anchor, BitDepth, Fit, Format, HdrHandling, Output};
use light_accretor::sizing::{self, plan};
use light_accretor::source::Working;
use light_accretor::{Error, process, vips};
use rs_vips::VipsImage;
use rs_vips::enums::{Interpretation, Kernel};
use rs_vips::voption::{Setter, VOption};

fn working(data: &[f32], w: usize, h: usize, alpha: Option<&[f32]>) -> Working {
    init();
    Working {
        rgb: vips::from_floats(data, w, h, 3, Interpretation::Scrgb).unwrap(),
        alpha: alpha.map(|a| vips::from_floats(a, w, h, 1, Interpretation::Multiband).unwrap()),
    }
}

fn sized(w: &Working, fit: Fit, anchor: Anchor) -> Working {
    let p = plan(w.width() as u32, w.height() as u32, fit, anchor);
    let out = sizing::apply(w, &p).unwrap();
    assert_eq!(
        (out.width() as u32, out.height() as u32),
        p.size(),
        "the image has the planned size"
    );
    out
}

fn bx(w: Option<u32>, h: Option<u32>) -> Fit {
    Fit::Box {
        width: w,
        height: h,
    }
}

fn fill(width: u32, height: u32) -> Fit {
    Fit::Fill { width, height }
}

// ---------------------------------------------------------------- REQ-SIZE-001

#[test]
fn ac_size_001_1_no_fit_keeps_the_size() {
    let dir = temp();
    for (file, format, size) in [
        ("android2.jpg", Format::Jpeg, (3072, 4080)),
        ("fh.png", Format::Png, (3840, 2160)),
    ] {
        let s = open(file);
        let mut o = output("none", format);
        if format == Format::Png {
            o.hdr = Some(HdrHandling::Pq);
        }
        o.effort = format.effort_range().map(|(lo, _, _)| lo);
        let r = write(&s, &s.decode().unwrap(), &o, dir.path());
        let img = VipsImage::new_from_file(r.path.to_str().unwrap()).unwrap();
        assert_eq!((img.get_width(), img.get_height()), size, "{file}");
    }
}

#[test]
fn ac_size_001_2_bad_fits_are_errors_and_write_nothing() {
    let pairs = |list: &[(&str, &str)]| -> Vec<(String, String)> {
        list.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    };
    for (list, key) in [
        (&[("fit", "box")][..], "width"),
        (&[("fit", "fill"), ("width", "500")][..], "height"),
        (&[("fit", "long-edge"), ("long-edge", "0")][..], "long-edge"),
        (&[("fit", "percent"), ("percent", "0")][..], "percent"),
        (&[("fit", "percent"), ("percent", "101")][..], "percent"),
    ] {
        let mut all = pairs(&[("format", "png")]);
        all.extend(pairs(list));
        let e = Output::from_pairs("o", &all).unwrap_err().to_string();
        assert!(e.contains(key), "{list:?}: {e}");
    }
    // The core itself refuses them too, before writing anything.
    let s = open("settings.png");
    let w = s.decode().unwrap();
    let dir = temp();
    for fit in [
        bx(None, None),
        Fit::LongEdge(0),
        Fit::Percent(0),
        Fit::Percent(101),
    ] {
        let mut o = output("bad", Format::Png);
        o.fit = fit;
        let path = dir.path().join("bad.png");
        let e = process::process_output(&s, &w, &o, &path).unwrap_err();
        assert!(matches!(e, Error::Setting { .. }), "{fit:?}: {e}");
        assert!(!path.exists());
    }
}

// ---------------------------------------------------------------- REQ-SIZE-002

#[test]
fn ac_size_002_1_result_sizes() {
    // (fit, S7, S10 rotated, S14, S14 cropped to 24×12)
    type Row = (Fit, [(u32, u32); 4]);
    let table: [Row; 11] = [
        (
            bx(Some(1000), Some(1000)),
            [(1000, 563), (1000, 753), (24, 24), (24, 12)],
        ),
        (
            Fit::LongEdge(1000),
            [(1000, 563), (1000, 753), (24, 24), (24, 12)],
        ),
        (Fit::Percent(25), [(960, 540), (1020, 768), (6, 6), (6, 3)]),
        (fill(500, 500), [(500, 500), (500, 500), (24, 24), (24, 12)]),
        (
            bx(Some(1000), None),
            [(1000, 563), (1000, 753), (24, 24), (24, 12)],
        ),
        (
            bx(None, Some(500)),
            [(889, 500), (664, 500), (24, 24), (24, 12)],
        ),
        (
            Fit::LongEdge(5000),
            [(3840, 2160), (4080, 3072), (24, 24), (24, 12)],
        ),
        (
            fill(1000, 300),
            [(1000, 300), (1000, 300), (24, 24), (24, 12)],
        ),
        (fill(12, 12), [(12, 12), (12, 12), (12, 12), (12, 12)]),
        (fill(20, 500), [(20, 500), (20, 500), (20, 24), (20, 12)]),
        (Fit::None, [(3840, 2160), (4080, 3072), (24, 24), (24, 12)]),
    ];
    let s10 = open("generated/android2-rotated.jpg");
    let upright = s10.upright_size();
    assert_eq!(upright, (4080, 3072));
    let sources = [
        (3840, 2160),
        (upright.0 as u32, upright.1 as u32),
        (24, 24),
        (24, 12),
    ];
    for (fit, sizes) in table {
        for ((w, h), want) in sources.iter().zip(sizes) {
            assert_eq!(
                plan(*w, *h, fit, Anchor::Centre).size(),
                want,
                "{fit:?} on {w}×{h}"
            );
        }
    }
    // The pipeline gives the planned sizes on S14 and its 24×12 crop.
    let s14 = open("settings.png").decode().unwrap();
    let crop = Working {
        rgb: s14.rgb.extract_area(0, 6, 24, 12).unwrap(),
        alpha: s14
            .alpha
            .as_ref()
            .map(|a| a.extract_area(0, 6, 24, 12).unwrap()),
    };
    for (fit, sizes) in table {
        for (w, want) in [(&s14, sizes[2]), (&crop, sizes[3])] {
            let out = sized(w, fit, Anchor::Centre);
            assert_eq!((out.width() as u32, out.height() as u32), want, "{fit:?}");
        }
    }
}

#[test]
fn ac_size_002_2_no_resampling_at_scale_1() {
    let s = open("fh.png");
    let w = s.decode().unwrap();
    let dir = temp();
    for (name, fit) in [("none", Fit::None), ("big-box", bx(Some(5000), Some(5000)))] {
        let mut o = output(name, Format::Png);
        o.fit = fit;
        o.hdr = Some(HdrHandling::Pq);
        o.effort = Some(1);
        let r = write(&s, &w, &o, dir.path());
        assert_eq!((r.width, r.height), (3840, 2160));
        assert_passes(
            name,
            &r.path,
            &r.resolved,
            &check::expected(&w, &o).unwrap(),
            Class::Exact,
        );
    }
}

#[test]
fn ac_size_002_3_never_enlarges_a_fill() {
    for ((w, h), want) in [((1000, 300), (500, 300)), ((300, 200), (300, 200))] {
        let data = vec![0.5f32; w * h * 3];
        let out = sized(&working(&data, w, h, None), fill(500, 500), Anchor::Centre);
        assert_eq!((out.width() as u32, out.height() as u32), want, "{w}×{h}");
    }
}

// ---------------------------------------------------------------- REQ-SIZE-003

fn ramp(w: usize, h: usize, horizontal: bool) -> Working {
    let mut data = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        for x in 0..w {
            let v = if horizontal {
                x as f32 / (w - 1) as f32
            } else {
                y as f32 / (h - 1) as f32
            };
            data.extend_from_slice(&[v; 3]);
        }
    }
    working(&data, w, h, None)
}

fn pixels(w: &Working) -> Vec<f32> {
    vips::floats(&w.rgb).unwrap()
}

#[test]
fn ac_size_003_1_horizontal_anchors() {
    let r = ramp(2000, 1000, true);
    let scaled = pixels(&sized(&r, Fit::Percent(50), Anchor::Centre));
    for (anchor, x0) in [
        (Anchor::Left, 0),
        (Anchor::Centre, 250),
        (Anchor::Right, 500),
    ] {
        let out = pixels(&sized(&r, fill(500, 500), anchor));
        for y in 0..500 {
            let got = out[3 * (y * 500)];
            let want = scaled[3 * (y * 1000 + x0)];
            assert!(
                (got - want).abs() < 1e-6,
                "{anchor:?} row {y}: {got} vs {want}"
            );
        }
    }
}

#[test]
fn ac_size_003_2_vertical_anchors() {
    let r = ramp(1000, 2000, false);
    let scaled = pixels(&sized(&r, Fit::Percent(50), Anchor::Centre));
    for (anchor, y0) in [
        (Anchor::Top, 0),
        (Anchor::Centre, 250),
        (Anchor::Bottom, 500),
    ] {
        let out = pixels(&sized(&r, fill(500, 500), anchor));
        for x in 0..500 {
            let got = out[3 * x];
            let want = scaled[3 * (y0 * 500 + x)];
            assert!(
                (got - want).abs() < 1e-6,
                "{anchor:?} column {x}: {got} vs {want}"
            );
        }
    }
}

#[test]
fn ac_size_003_3_the_uncropped_side_doesnt_matter() {
    let r = ramp(2000, 1000, true);
    use Anchor::*;
    for group in [
        [TopLeft, Left, BottomLeft],
        [Top, Centre, Bottom],
        [TopRight, Right, BottomRight],
    ] {
        let results: Vec<Vec<f32>> = group
            .iter()
            .map(|a| pixels(&sized(&r, fill(500, 500), *a)))
            .collect();
        assert!(
            results[0] == results[1] && results[1] == results[2],
            "{group:?}"
        );
    }
}

// ---------------------------------------------------------------- REQ-SIZE-004

#[test]
fn ac_size_004_1_highlights_survive_without_rings() {
    init();
    let r = refs::highlights();
    let w = r.to_working().unwrap();
    for p in [50, 30] {
        let out = pixels(&sized(&w, Fit::Percent(p), Anchor::Centre));
        let min = out.iter().copied().fold(f32::MAX, f32::min);
        let max = out.iter().copied().fold(f32::MIN, f32::max);
        assert!(min >= 0.05, "{p}%: the darkest pixel is {min}");
        assert!(max >= 9.0, "{p}%: the brightest pixel is {max}");
    }
}

/// Each quadrant's average of the detail reference (first channel), with a
/// margin at the quadrant borders.
fn quadrants(data: &[f32], w: usize, h: usize) -> [f64; 4] {
    let mean = |qx: usize, qy: usize| {
        let (mx, my) = (w / 16, h / 16);
        let (x0, y0) = (qx * w / 2 + mx, qy * h / 2 + my);
        let (x1, y1) = (x0 + w / 2 - 2 * mx, y0 + h / 2 - 2 * my);
        let mut s = 0.0;
        for y in y0..y1 {
            for x in x0..x1 {
                s += data[3 * (y * w + x)] as f64;
            }
        }
        s / ((x1 - x0) * (y1 - y0)) as f64
    };
    [mean(0, 0), mean(1, 0), mean(0, 1), mean(1, 1)]
}

#[test]
fn ac_size_004_2_fine_detail_keeps_its_brightness() {
    init();
    let r = refs::detail();
    let want = quadrants(&r.data, r.width, r.height);
    let w = r.to_working().unwrap();
    for p in [50.0, 30.0, 12.5] {
        let fit = Fit::Box {
            width: Some((512.0 * p / 100.0) as u32),
            height: None,
        };
        let out = sized(&w, fit, Anchor::Centre);
        let data = pixels(&out);
        assert!(data.iter().all(|v| v.is_finite()), "{p}%: NaN or infinity");
        let got = quadrants(&data, out.width() as usize, out.height() as usize);
        for q in 0..4 {
            let err = (got[q] - want[q]).abs() / want[q];
            assert!(
                err <= 0.005,
                "{p}%: quadrant {q} is off by {:.2}%",
                100.0 * err
            );
        }
    }
}

#[test]
fn ac_size_004_3_s7_keeps_its_highlights() {
    let s = open("fh.png");
    let mut o = output("pq", Format::Png);
    o.fit = Fit::LongEdge(1000);
    o.hdr = Some(HdrHandling::Pq);
    let dir = temp();
    let r = write(&s, &s.decode().unwrap(), &o, dir.path());
    let d = check::decode_result(&r.path).unwrap();
    let peak = d
        .rgb
        .as_chunks::<3>()
        .0
        .iter()
        .map(|p| p[0].max(p[1]).max(p[2]))
        .fold(0.0f32, f32::max);
    assert!(peak > 2.0, "peak {peak}× SDR white");
}

#[test]
fn ac_size_004_4_resizing_pq_values_would_lose_brightness() {
    init();
    let r = refs::detail();
    let w = r.to_working().unwrap();
    let pq = w
        .rgb
        .scRGB2CICP_with_opts(
            VOption::new()
                .set("colour_primaries", 9)
                .set("transfer_characteristics", 16)
                .set("depth", 16),
        )
        .unwrap();
    let small = pq
        .resize_with_opts(0.5, VOption::new().set("kernel", Kernel::Mitchell as i32))
        .unwrap();
    let decoded = light_accretor::source::decode(&small, &open("fh.png").encoding).unwrap();
    let data = pixels(&decoded);
    let got = quadrants(&data, decoded.width() as usize, decoded.height() as usize);
    let want = quadrants(&r.data, r.width, r.height);
    let worst = (0..4)
        .map(|q| (want[q] - got[q]) / want[q])
        .fold(0.0, f64::max);
    assert!(
        worst > 0.2,
        "resizing PQ values lost only {:.1}%",
        100.0 * worst
    );
}

// ---------------------------------------------------------------- REQ-SIZE-005

#[test]
fn ac_size_005_1_transparent_colour_doesnt_bleed() {
    let (w, h) = (64, 64);
    let mut data = Vec::with_capacity(w * h * 3);
    let mut alpha = Vec::with_capacity(w * h);
    for _ in 0..h {
        for x in 0..w {
            let left = x < w / 2;
            data.extend_from_slice(if left {
                &[1.0, 0.0, 0.0]
            } else {
                &[0.0, 1.0, 0.0]
            });
            alpha.push(if left { 1.0 } else { 0.0 });
        }
    }
    let out = sized(
        &working(&data, w, h, Some(&alpha)),
        Fit::Percent(50),
        Anchor::Centre,
    );
    let rgb = pixels(&out);
    let a = vips::floats(out.alpha.as_ref().unwrap()).unwrap();
    for (i, a) in a.iter().enumerate() {
        if *a >= 1.0 / 255.0 {
            let (r, g) = (rgb[3 * i], rgb[3 * i + 1]);
            assert!(g <= 0.01 * r, "pixel {i}: alpha {a}, red {r}, green {g}");
        }
    }
}

#[test]
fn ac_size_005_2_s14_keeps_its_alpha_shape() {
    let s = open("settings.png");
    let mut o = output("png-25", Format::Png);
    o.fit = Fit::Percent(25);
    let dir = temp();
    let r = write(&s, &s.decode().unwrap(), &o, dir.path());
    let img = VipsImage::new_from_file(r.path.to_str().unwrap()).unwrap();
    assert_eq!(
        (img.get_width(), img.get_height(), img.get_bands()),
        (6, 6, 4)
    );
    let px = img.write_to_memory();
    // Mitchell reaches the gear's teeth from the corners at 25%, which
    // leaves at most a trace of alpha there.
    for (x, y) in [(0, 0), (5, 0), (0, 5), (5, 5)] {
        let a = px[4 * (y * 6 + x) + 3];
        assert!(a <= 2, "corner {x},{y} has alpha {a}");
    }
    for p in px.as_chunks::<4>().0.iter().filter(|p| p[3] > 0) {
        assert!(
            p[..3].iter().all(|v| *v <= 2),
            "an icon pixel isn't black: {p:?}"
        );
    }
}

// ---------------------------------------------------------------- REQ-SIZE-006

#[test]
fn ac_size_006_4_other_results_of_a_gain_map_jpeg_resize_its_rendition_with_mitchell() {
    let s = open("lr/sample.jpg");
    let mut o = output("pq-400", Format::Avif);
    o.hdr = Some(HdrHandling::Pq);
    o.lossless = true;
    o.bit_depth = BitDepth::Bits(12);
    o.fit = Fit::Box {
        width: Some(400),
        height: Some(400),
    };
    let dir = temp();
    let r = write(&s, &s.decode().unwrap(), &o, dir.path());
    assert_eq!((r.width, r.height), (400, 225));
    assert_eq!(r.resolved.depth, 12);

    // The core's own HDR rendition at full boost, resized by `resize` and
    // mitchell (not `thumbnail_image`'s lanczos3).
    let rendition = gainmap::rendition(&s).unwrap();
    let expected = check::expected(&rendition, &o).unwrap();
    assert_eq!(
        (expected.reference.width, expected.reference.height),
        (400, 225)
    );
    let class = class(&r.resolved, &s.encoding, true);
    assert!(matches!(class, Class::Bit12), "{class:?}");
    assert_passes(
        "S5 as PQ AVIF at 400×400",
        &r.path,
        &r.resolved,
        &expected,
        class,
    );
}

/// What `gain_map_result` found; `_dir` keeps the result file in place.
struct GainMapResult {
    _dir: tempfile::TempDir,
    result: VipsImage,
    source: VipsImage,
    written: (u32, u32),
    expected: VipsImage,
}

/// Writes `file` as a gain map JPEG with `fit` and `anchor`; the result, the
/// planned size and the source's HDR rendition (`UHDR2scRGB`) resized and
/// cropped the same way, as the feasibility check measured it.
fn gain_map_result(file: &str, fit: Fit, anchor: Anchor) -> GainMapResult {
    let s = open(file);
    let mut o = output("gm", Format::Jpeg);
    o.hdr = Some(HdrHandling::GainMap);
    o.fit = fit;
    o.anchor = anchor;
    let dir = temp();
    let p = write(&s, &s.decode().unwrap(), &o, dir.path());
    assert!(p.resolved.gain_map, "{file}");
    let result = VipsImage::new_from_file(p.path.to_str().unwrap()).unwrap();
    let (w, h) = (s.image.get_width(), s.image.get_height());
    let pl = plan(w as u32, h as u32, fit, anchor);
    let hdr = s.image.UHDR2scRGB().unwrap();
    let mut expected = hdr
        .resize_with_opts(
            pl.scaled.0 as f64 / w as f64,
            VOption::new().set("vscale", pl.scaled.1 as f64 / h as f64),
        )
        .unwrap();
    assert_eq!(
        (expected.get_width() as u32, expected.get_height() as u32),
        pl.scaled
    );
    if let Some((x, y, cw, ch)) = pl.crop {
        expected = expected
            .extract_area(x as i32, y as i32, cw as i32, ch as i32)
            .unwrap();
    }
    GainMapResult {
        _dir: dir,
        result,
        source: s.image.copy().unwrap(),
        written: (p.width, p.height),
        expected,
    }
}

fn box_400() -> Fit {
    bx(Some(400), Some(400))
}

#[test]
fn ac_size_006_1_gain_map_jpegs_are_resized_with_their_gain_maps() {
    for (file, size, gm_size) in [
        ("lr/sample.jpg", (400, 225), (400, 225)),
        ("android.jpg", (400, 400), (89, 89)),
    ] {
        let GainMapResult {
            result,
            source,
            written,
            ..
        } = gain_map_result(file, box_400(), Anchor::Centre);
        assert_eq!(written, size, "{file}: planned size");
        assert_eq!(
            (result.get_width() as u32, result.get_height() as u32),
            size,
            "{file}"
        );
        let gm = result
            .get_gainmap()
            .unwrap_or_else(|| panic!("{file}: no gain map"));
        let (gw, gh) = (gm.get_width(), gm.get_height());
        assert!(
            (gw - gm_size.0).abs() <= 1 && (gh - gm_size.1).abs() <= 1,
            "{file}: the gain map is {gw}×{gh}, expected {gm_size:?} within a pixel"
        );
        // The same factor as the image, within a pixel.
        let own = source.get_gainmap().unwrap();
        let f = result.get_width() as f64 / source.get_width() as f64;
        assert!(
            (gw as f64 - own.get_width() as f64 * f).abs() <= 1.0,
            "{file}: {gw} for {} × {f}",
            own.get_width()
        );
    }
}

fn assert_hdr_matches(what: &str, result: &VipsImage, expected: &VipsImage, limit: f64) {
    let (w, h) = (result.get_width(), result.get_height());
    assert_eq!(
        (expected.get_width(), expected.get_height()),
        (w, h),
        "{what}"
    );
    let st = stats(
        &vips::floats(&result.UHDR2scRGB().unwrap()).unwrap(),
        &vips::floats(expected).unwrap(),
        w as usize,
    );
    println!("{what}: {st}");
    assert!(st.mean <= limit, "{what}: mean over {limit}: {st}");
}

#[test]
fn ac_size_006_2_the_hdr_rendition_of_a_resized_gain_map_jpeg_matches_the_sources_resized() {
    for file in ["lr/sample.jpg", "android.jpg"] {
        let GainMapResult {
            result, expected, ..
        } = gain_map_result(file, box_400(), Anchor::Centre);
        assert_hdr_matches(&format!("AC-SIZE-006.2 {file}"), &result, &expected, 6.5);
    }
}

#[test]
fn ac_size_006_3_a_filled_gain_map_jpeg_is_cropped_with_its_gain_map() {
    for anchor in [Anchor::Left, Anchor::Centre, Anchor::Right] {
        let GainMapResult {
            result,
            written,
            expected,
            ..
        } = gain_map_result("lr/sample.jpg", fill(300, 300), anchor);
        assert_eq!(written, (300, 300), "{anchor:?}");
        assert_hdr_matches(
            &format!("AC-SIZE-006.3 S5 {anchor:?}"),
            &result,
            &expected,
            6.5,
        );
    }
}
