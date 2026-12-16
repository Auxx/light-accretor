//! Making gain map JPEGs (REQ-HDR-004, AC-HDR-001.1's JPEG case).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::common::*;
use light_accretor::check::{self, Class, Clip, Reference};
use light_accretor::colour::icc::{self, Standard};
use light_accretor::colour::{self, BT709, DISPLAY_P3};
use light_accretor::encode::Resolved;
use light_accretor::hdr::peak;
use light_accretor::process;
use light_accretor::settings::{Format, HdrHandling, Output, PrimariesSetting};
use light_accretor::source::{self, Source, Working};
use light_accretor::vips;
use rs_vips::VipsImage;

const SAMPLES: [(&str, &str); 6] = [
    ("S1", "resolve/pq.png"),
    ("S2", "resolve/hlg.png"),
    ("S3", "lr/sample.avif"),
    ("S4", "lr/sample.jxl"),
    ("S7", "fh.png"),
    ("S13", "lr/sample-large.jxl"),
];

/// The Gain map class (references: max 5, mean 1.0; samples: mean 5.5).
const REFERENCE_CLASS: Class = Class::Custom {
    max: Some(5.0),
    mean: 1.0,
};
const SAMPLE_CLASS: Class = Class::Custom {
    max: None,
    mean: 5.5,
};

/// A gain map JPEG output with the default knee, 0.75.
fn gm_output(name: &str) -> Output {
    let mut o = output(name, Format::Jpeg);
    o.hdr = Some(HdrHandling::GainMap);
    o.knee = 0.75;
    o
}

fn results_dir() -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("making-gain-maps");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A sample written as a gain map JPEG.
struct Made {
    path: PathBuf,
    resolved: Resolved,
    output: Output,
    peak: f64,
}

/// S13 is 36 MP: its pixel comparisons run one at a time.
static HEAVY: Mutex<()> = Mutex::new(());

/// Every sample is written once per test run; the tests share the result.
fn made(file: &str) -> Arc<Made> {
    static CACHE: Mutex<Option<HashMap<String, Arc<Made>>>> = Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let cache = cache.get_or_insert_with(HashMap::new);
    if let Some(m) = cache.get(file) {
        return m.clone();
    }
    let s = open(file);
    let w = s.decode().unwrap();
    // A name per sample: libvips caches loads by file name.
    let o = gm_output(&format!("gm-{}", file.replace('/', "-")));
    let r = write(&s, &w, &o, &results_dir());
    let peak = peak::of_source(&s, &w).unwrap().value;
    let m = Arc::new(Made {
        path: r.path,
        resolved: r.resolved,
        output: o,
        peak,
    });
    cache.insert(file.to_string(), m.clone());
    m
}

fn load(path: &Path) -> VipsImage {
    init();
    VipsImage::new_from_file(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Runs `f` on every pixel of `data` on all cores.
fn map_pixels(data: &mut [f32], f: impl Fn(&mut [f32; 3]) + Sync) {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let per = (data.len() / 3).div_ceil(threads).max(1) * 3;
    std::thread::scope(|s| {
        for part in data.chunks_mut(per) {
            let f = &f;
            s.spawn(move || part.as_chunks_mut::<3>().0.iter_mut().for_each(f));
        }
    });
}

/// The source clipped to Display P3: converted, negatives to 0, converted
/// back, in linear BT.709 (the Gain map class's expected image).
fn clipped_to_p3(mut data: Vec<f32>) -> Vec<f32> {
    let to = colour::convert(&BT709, &DISPLAY_P3);
    let back = colour::convert(&DISPLAY_P3, &BT709);
    map_pixels(&mut data, |px| {
        let p3 = colour::mul(&to, [px[0] as f64, px[1] as f64, px[2] as f64]).map(|v| v.max(0.0));
        let b = colour::mul(&back, p3);
        px.copy_from_slice(&[b[0] as f32, b[1] as f32, b[2] as f32]);
    });
    data
}

/// The largest max(R,G,B).
fn brightest(data: &[f32]) -> f64 {
    data.as_chunks::<3>()
        .0
        .iter()
        .map(|p| p[0].max(p[1]).max(p[2]))
        .fold(0.0f32, f32::max) as f64
}

/// The HDR rendition of a gain map JPEG, as viewers show it (bilinear
/// upsampling of the gain map).
fn rendition(path: &Path) -> Vec<f32> {
    vips::floats(&load(path).UHDR2scRGB().unwrap()).unwrap()
}

/// The base image decoded as a plain JPEG.
fn base_image(path: &Path) -> Working {
    init();
    // `jpegload` rather than `uhdrload`: the base image alone.
    let plain = VipsImage::jpegload(path.to_str().unwrap()).unwrap();
    let e = source::recognise(&plain, "jpegload").unwrap();
    source::decode(&plain, &e).unwrap()
}

fn max_boosts(image: &VipsImage) -> Vec<f64> {
    image.get_array_double("gainmap-max-content-boost").unwrap()
}

fn icc_standard(image: &VipsImage) -> Option<Standard> {
    icc::parse(&vips::blob(image, "icc-profile-data")?)?.standard()
}

// ---------------------------------------------------------------- REQ-HDR-001

#[test]
fn ac_hdr_001_1_s3_as_jpeg_is_a_gain_map_jpeg() {
    let s = open("lr/sample.avif");
    let w = s.decode().unwrap();
    let dir = results_dir();
    let r = write(&s, &w, &output("default-jpeg", Format::Jpeg), &dir);
    assert!(r.resolved.gain_map, "{:?}", r.resolved);
    let loaded = Source::open(&r.path).unwrap();
    assert_eq!(loaded.loader, "uhdrload");
    assert!(loaded.encoding.gain_map, "{:?}", loaded.encoding);
}

// ---------------------------------------------------------------- REQ-HDR-004

#[test]
fn ac_hdr_004_1_the_gain_map_has_3_bands_at_the_images_size() {
    for (id, file) in SAMPLES {
        let m = made(file);
        assert!(m.resolved.gain_map, "{id}");
        let image = load(&m.path);
        let map = image
            .get_gainmap()
            .unwrap_or_else(|| panic!("{id}: no gain map"));
        assert_eq!(map.get_bands(), 3, "{id}");
        assert_eq!(
            (map.get_width(), map.get_height()),
            (image.get_width(), image.get_height()),
            "{id}"
        );
    }
}

#[test]
fn ac_hdr_004_1_the_base_image_carries_the_cores_display_p3_profile() {
    for (id, file) in SAMPLES {
        let image = load(&made(file).path);
        let profile = vips::blob(&image, "icc-profile-data")
            .unwrap_or_else(|| panic!("{id}: no ICC profile"));
        assert_eq!(profile, icc::write(Standard::DisplayP3), "{id}");
    }
}

#[test]
fn ac_hdr_004_1_the_capacity_is_the_largest_boost_and_not_the_default() {
    for (id, file) in SAMPLES {
        let image = load(&made(file).path);
        let capacity = vips::double(&image, "gainmap-hdr-capacity-max").unwrap();
        let boosts = max_boosts(&image);
        let largest = boosts.iter().cloned().fold(0.0, f64::max);
        assert!(
            (capacity - largest).abs() <= largest * 1e-6,
            "{id}: capacity {capacity}, largest boost {largest} ({boosts:?})"
        );
        assert!(
            (capacity - 49.26).abs() > 0.01,
            "{id}: the capacity is the 49.26 of the default"
        );
        if id == "S3" {
            assert!(
                (3.0..=4.5).contains(&capacity),
                "S3: capacity {capacity} is not between 3 and 4.5"
            );
        }
    }
}

#[test]
fn ac_hdr_004_2_the_samples_hdr_renditions_pass_the_gain_map_check() {
    for (id, file) in SAMPLES {
        let _heavy = (id == "S13").then(|| HEAVY.lock().unwrap_or_else(|e| e.into_inner()));
        let m = made(file);
        let s = open(file);
        let w = s.decode().unwrap();
        let width = w.width() as usize;
        let want = clipped_to_p3(floats(&w));
        let got = rendition(&m.path);
        let st = stats(&want, &got, width);
        println!(
            "{id}: {st}; brightest {:.3} of the source's",
            brightest(&got) / brightest(&want)
        );
        assert!(
            SAMPLE_CLASS.passes(&st),
            "{id}: {st} is outside the Gain map limit (mean 5.5)"
        );
        let (kept, source) = (brightest(&got), brightest(&want));
        assert!(
            kept >= 0.9 * source,
            "{id}: the rendition's brightest value is {kept}, the source's {source}"
        );
    }
}

#[test]
fn ac_hdr_004_2_the_references_hdr_renditions_pass_the_gain_map_check() {
    let dir = results_dir();
    for name in ["ramp", "patches", "highlights"] {
        let r = check::reference(name).unwrap();
        let (path, _) = write_hdr_reference(&r, &gm_output(&format!("gm-{name}")), &dir);
        let want = clipped_to_p3(r.data.clone());
        let got = rendition(&path);
        let st = stats(&want, &got, r.width);
        println!("{name}: {st}");
        assert!(
            REFERENCE_CLASS.passes(&st),
            "{name}: {st} is outside the Gain map limit (max 5, mean 1.0)"
        );
    }
}

/// A reference written as the HDR source it stands for (the check's HDR
/// encoding), whatever the output writes.
fn write_hdr_reference(r: &Reference, output: &Output, dir: &Path) -> (PathBuf, Resolved) {
    write_hdr_working(&r.name, &r.to_working().unwrap(), output, dir)
}

fn write_hdr_working(
    name: &str,
    working: &Working,
    output: &Output,
    dir: &Path,
) -> (PathBuf, Resolved) {
    let (bytes, resolved, _) =
        process::encode_working(&check::hdr_reference_encoding(), working, output)
            .unwrap_or_else(|e| panic!("{name} → {}: {e}", output.name));
    let path = dir.join(format!("{name}-{}.jpg", output.name));
    process::write_atomically(&path, &bytes).unwrap();
    (path, resolved)
}

#[test]
fn ac_hdr_004_3_the_base_images_pass_the_tone_mapped_check() {
    for (id, file) in SAMPLES {
        let _heavy = (id == "S13").then(|| HEAVY.lock().unwrap_or_else(|e| e.into_inner()));
        let m = made(file);
        let s = open(file);
        let w = s.decode().unwrap();
        // The source tone-mapped into Display P3 with the knee 0.75.
        let expected = check::expected_tone_mapped(&w, &m.output, &m.resolved, m.peak).unwrap();
        let base = base_image(&m.path);
        let got = vips::floats(&base.rgb).unwrap();
        let stats = check::compare::compare(
            &expected.reference.data,
            &got,
            expected.reference.width,
            &Clip::of(&m.resolved.target),
            expected.alpha.as_deref(),
        )
        .unwrap();
        println!("{id} base: {stats}");
        assert!(
            Class::Lossy.passes(&stats),
            "{id}: {stats} is outside the Lossy limit ({})",
            Class::Lossy.limit_text()
        );
    }
}

#[test]
fn ac_hdr_004_4_the_primaries_setting_does_not_change_the_base_image() {
    let s = open("lr/sample.avif");
    let w = s.decode().unwrap();
    let mut o = gm_output("gm-srgb-setting");
    o.primaries = PrimariesSetting::Srgb;
    let r = write(&s, &w, &o, &results_dir());
    let image = load(&r.path);
    assert_eq!(icc_standard(&image), Some(Standard::DisplayP3));
    assert!(image.get_gainmap().is_some());
}

#[test]
fn ac_hdr_004_5_transparency_is_flattened_onto_the_background() {
    let s = open("settings.png");
    let w = s.decode().unwrap();
    let alpha = w.alpha.clone().expect("S14 has transparency");
    let corner = alpha.getpoint(0, 0).unwrap()[0];
    assert!(corner < 0.01, "S14's corner is not transparent: {corner}");
    // An HDR source: S14 at 4× SDR white, its alpha kept.
    let hdr = Working {
        rgb: vips::with_interpretation(
            &w.rgb.linear(&[4.0], &[0.0]).unwrap(),
            rs_vips::enums::Interpretation::Scrgb,
        )
        .unwrap(),
        alpha: Some(alpha),
    };
    let mut o = gm_output("gm-s14");
    o.background = [255, 255, 255];
    let (path, resolved) = write_hdr_working("s14", &hdr, &o, &results_dir());
    assert!(resolved.gain_map);
    init();
    let plain = VipsImage::jpegload(path.to_str().unwrap()).unwrap();
    let px = plain.getpoint(0, 0).unwrap();
    assert!(
        px.iter().all(|v| (v - 255.0).abs() <= 1.0),
        "the base image's corner is {px:?}, not white"
    );
}
