//! The libvips smoke test (AC-REL-001.3): the libvips that the runner
//! provides loads, is the pinned version, and saves and loads every supported
//! format, SDR and HDR where the format allows, and gain map JPEGs.
//!
//! Each image goes through the same steps: a small scRGB gradient is encoded
//! (sRGB for SDR, CICP for HDR), saved to a buffer, loaded back and decoded to
//! scRGB again; its size, colour encoding and average must survive.

use std::sync::Once;

// The core library carries build.rs's link flags (glib and gobject on
// Windows, RV-1), which rs-vips alone doesn't link.
use light_accretor as _;

use rs_vips::enums::{BandFormat, ForeignHeifCompression, ForeignHeifEncoder, Interpretation};
use rs_vips::voption::{Setter, VOption};
use rs_vips::{Vips, VipsImage};

const WIDTH: i32 = 64;
const HEIGHT: i32 = 32;

// CICP code points (ITU-T H.273).
const BT2020: i32 = 9;
const PQ: i32 = 16;
const HLG: i32 = 18;
const MATRIX_BT2020_NCL: i32 = 9;

fn init() {
    static INIT: Once = Once::new();
    INIT.call_once(|| Vips::init("light-accretor-tests").expect("vips_init failed"));
}

/// A gradient in scRGB (1.0 = SDR white) that rises to `peak` from left to
/// right, with different curves per channel.
fn gradient(peak: f32) -> VipsImage {
    let mut data = Vec::with_capacity((WIDTH * HEIGHT * 3) as usize);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let t = x as f32 / (WIDTH - 1) as f32;
            let s = y as f32 / (HEIGHT - 1) as f32;
            data.extend([peak * t, peak * t * t, peak * (0.25 + 0.75 * s) * t]);
        }
    }
    let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
    VipsImage::new_from_memory_copy(&bytes, WIDTH, HEIGHT, 3, BandFormat::Float)
        .unwrap()
        .copy_with_opts(VOption::new().set("interpretation", Interpretation::Scrgb as i32))
        .unwrap()
}

fn int(image: &VipsImage, name: &str) -> Option<i32> {
    match image.get_typeof(name) {
        Ok(t) if t != 0 => image.get_int(name).ok(),
        _ => None,
    }
}

/// An SDR image: the gradient up to SDR white, encoded as 8-bit sRGB.
fn sdr() -> (VipsImage, VipsImage) {
    let source = gradient(1.0);
    let encoded = source.scRGB2sRGB().unwrap();
    (source, encoded)
}

/// An HDR image: the gradient up to 4× SDR white, encoded with BT.2020 and
/// the given transfer function at `depth` bits.
fn hdr(transfer: i32, depth: i32, matrix: Option<i32>) -> (VipsImage, VipsImage) {
    let source = gradient(4.0);
    let mut encoded = source
        .scRGB2CICP_with_opts(
            VOption::new()
                .set("colour_primaries", BT2020)
                .set("transfer_characteristics", transfer)
                .set("depth", depth),
        )
        .unwrap();
    if let Some(m) = matrix {
        // Lossy AVIF is coded as YCbCr only with this set (LV-8, D-1.5).
        encoded = encoded.copy().unwrap();
        encoded.set_int("cicp-matrix-coefficients", m).unwrap();
    }
    (source, encoded)
}

/// Loads `bytes`, checks its size and colour encoding, decodes it to scRGB
/// and compares its average with the source's.
fn check(what: &str, bytes: &[u8], source: &VipsImage, cicp: Option<(i32, i32)>, tolerance: f64) {
    let loaded =
        VipsImage::new_from_buffer(bytes, "").unwrap_or_else(|e| panic!("{what}: load: {e}"));
    assert_eq!(
        (loaded.get_width(), loaded.get_height()),
        (WIDTH, HEIGHT),
        "{what}: size"
    );
    let decoded = match cicp {
        Some((primaries, transfer)) => {
            assert_eq!(
                int(&loaded, "cicp-colour-primaries"),
                Some(primaries),
                "{what}: colour primaries"
            );
            assert_eq!(
                int(&loaded, "cicp-transfer-characteristics"),
                Some(transfer),
                "{what}: transfer function"
            );
            loaded.CICP2scRGB()
        }
        None => {
            assert_eq!(
                loaded.get_interpretation().unwrap(),
                Interpretation::Srgb,
                "{what}: interpretation"
            );
            assert_eq!(
                loaded.get_format().unwrap(),
                BandFormat::Uchar,
                "{what}: band format"
            );
            loaded.sRGB2scRGB()
        }
    }
    .unwrap_or_else(|e| panic!("{what}: decode: {e}"));
    let (got, want) = (decoded.avg().unwrap(), source.avg().unwrap());
    assert!(
        (got - want).abs() <= tolerance * want,
        "{what}: average {got:.4} differs from the source's {want:.4} by more than {:.0}%",
        tolerance * 100.0
    );
}

fn heif_options(bitdepth: i32) -> VOption<'static> {
    VOption::new()
        .set("compression", ForeignHeifCompression::Av1 as i32)
        .set("encoder", ForeignHeifEncoder::Aom as i32)
        .set("bitdepth", bitdepth)
        .set("Q", 80)
}

#[test]
fn ac_rel_001_3_libvips_is_the_pinned_version() {
    init();
    let pins: toml::Table = include_str!("../third_party/libvips.toml").parse().unwrap();
    let pinned = pins["linux"]["vips"]["version"].as_str().unwrap();
    let version = Vips::version_string().unwrap();
    // The version string may carry the build date after a dash.
    assert_eq!(
        version.split('-').next().unwrap(),
        pinned,
        "libvips {version}"
    );
}

#[test]
fn ac_rel_001_3_png_round_trip() {
    init();
    let (source, encoded) = sdr();
    let bytes = encoded
        .pngsave_buffer_with_opts(VOption::new().set("bitdepth", 8))
        .unwrap();
    check("SDR PNG", &bytes, &source, None, 0.02);

    let (source, encoded) = hdr(PQ, 16, None);
    let bytes = encoded
        .pngsave_buffer_with_opts(VOption::new().set("bitdepth", 16))
        .unwrap();
    check("HDR PNG (PQ)", &bytes, &source, Some((BT2020, PQ)), 0.01);
}

#[test]
fn ac_rel_001_3_jpeg_round_trip() {
    init();
    let (source, encoded) = sdr();
    let bytes = encoded
        .jpegsave_buffer_with_opts(VOption::new().set("Q", 90))
        .unwrap();
    check("JPEG", &bytes, &source, None, 0.03);
}

#[test]
fn ac_rel_001_3_webp_round_trip() {
    init();
    let (source, encoded) = sdr();
    let bytes = encoded
        .webpsave_buffer_with_opts(VOption::new().set("Q", 90))
        .unwrap();
    check("WebP", &bytes, &source, None, 0.03);
}

#[test]
fn ac_rel_001_3_avif_round_trip() {
    init();
    let (source, encoded) = sdr();
    let bytes = encoded.heifsave_buffer_with_opts(heif_options(8)).unwrap();
    check("SDR AVIF", &bytes, &source, None, 0.03);

    let (source, encoded) = hdr(HLG, 16, Some(MATRIX_BT2020_NCL));
    let bytes = encoded.heifsave_buffer_with_opts(heif_options(10)).unwrap();
    check(
        "HDR AVIF (HLG, 10 bit)",
        &bytes,
        &source,
        Some((BT2020, HLG)),
        0.03,
    );
}

#[test]
fn ac_rel_001_3_jpeg_xl_round_trip() {
    init();
    // Lossy SDR JPEG XL: broken by libjxl 0.11 (LV-23).
    let (source, encoded) = sdr();
    let bytes = encoded
        .jxlsave_buffer_with_opts(VOption::new().set("Q", 90).set("lossless", false))
        .unwrap();
    check("lossy SDR JPEG XL", &bytes, &source, None, 0.03);

    // HDR JPEG XL is saved at 16 bit (LV-1, D-1.5).
    let (source, encoded) = hdr(PQ, 16, None);
    let bytes = encoded
        .jxlsave_buffer_with_opts(
            VOption::new()
                .set("Q", 90)
                .set("lossless", false)
                .set("bitdepth", 16),
        )
        .unwrap();
    check(
        "lossy HDR JPEG XL (PQ)",
        &bytes,
        &source,
        Some((BT2020, PQ)),
        0.03,
    );
}

#[test]
fn ac_rel_001_3_gain_map_jpeg_round_trip() {
    init();
    let source = gradient(4.0);
    let bytes = source
        .uhdrsave_buffer_with_opts(VOption::new().set("Q", 90))
        .unwrap();
    let loaded = VipsImage::new_from_buffer(&bytes, "").unwrap();
    assert_eq!(
        (loaded.get_width(), loaded.get_height()),
        (WIDTH, HEIGHT),
        "size"
    );
    assert!(
        loaded.get_gainmap().is_some(),
        "the gain map JPEG loads without its gain map"
    );
    // The HDR rendition goes above SDR white; the base image doesn't.
    let hdr = loaded.UHDR2scRGB().unwrap();
    assert!(
        hdr.max().unwrap() > 1.5,
        "the HDR rendition peaks at {}",
        hdr.max().unwrap()
    );
}
