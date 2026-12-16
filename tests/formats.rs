//! REQ-FMT: formats and colour (docs/requirements/formats.md). Tests are
//! named after the acceptance criteria they prove.
//!
//! Waiting for part 2 (REQ-HDR): AC-FMT-005.6 (SDR JPEG results of HDR
//! sources need tone mapping), and the JPEG and WebP halves of AC-FMT-008.2
//! and AC-FMT-008.6, whose S7 results are tone-mapped.

mod common;

use std::path::Path;

use common::*;
use light_accretor::check::{self, Class, Clip, refs};
use light_accretor::colour::icc::{self, Standard};
use light_accretor::colour::{self, BT709, BT2020};
use light_accretor::encode::{self, HdrTransfer, Opt, Target};
use light_accretor::settings::{BitDepth, Fit, Format, HdrHandling, Output, PrimariesSetting};
use light_accretor::source::{ColourPrimaries, Source, Step, Transfer};
use light_accretor::{Error, process, vips};
use rs_vips::VipsImage;
use rs_vips::enums::{BandFormat, Interpretation};
use rs_vips::voption::{Setter, VOption};

// ---------------------------------------------------------------- fixtures

/// A 1×1 grey TIFF, written by hand (the Linux build has no tiffsave).
fn tiff() -> Vec<u8> {
    let mut t = b"II*\0\x08\0\0\0".to_vec();
    let entries: [(u16, u16, u32); 9] = [
        (256, 3, 1),   // ImageWidth
        (257, 3, 1),   // ImageLength
        (258, 3, 8),   // BitsPerSample
        (259, 3, 1),   // Compression: none
        (262, 3, 1),   // Photometric: BlackIsZero
        (273, 4, 122), // StripOffsets
        (277, 3, 1),   // SamplesPerPixel
        (278, 3, 1),   // RowsPerStrip
        (279, 4, 1),   // StripByteCounts
    ];
    t.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    for (tag, kind, value) in entries {
        t.extend_from_slice(&tag.to_le_bytes());
        t.extend_from_slice(&kind.to_le_bytes());
        t.extend_from_slice(&1u32.to_le_bytes());
        t.extend_from_slice(&value.to_le_bytes());
    }
    t.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(t.len(), 122);
    t.push(128);
    t
}

const GIF: &[u8] = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\xff\xff\xff\x00\x00\x00!\xf9\x04\x01\x00\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;";

const HEIC: &[u8] = b"\0\0\0\x18ftypheic\0\0\0\0mif1heic\0\0\0\x08free";

/// An image from interleaved bytes.
fn image(data: &[u8], w: i32, h: i32, bands: i32) -> VipsImage {
    VipsImage::new_from_memory_copy(data, w, h, bands, BandFormat::Uchar).unwrap()
}

fn write_file(dir: &Path, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, bytes).unwrap();
    p
}

fn not_supported(path: &Path) -> String {
    match Source::open(path) {
        Err(Error::NotSupported(reason)) => reason,
        Err(e) => panic!("{}: {e}, expected not supported", path.display()),
        Ok(s) => panic!("{}: accepted by {}", path.display(), s.loader),
    }
}

/// The libvips `ushort` pixels of an image, scaled to 0–1 the way the file
/// means them (10-bit AVIF is stored shifted by 6).
fn signal(img: &VipsImage, bits: u32) -> Vec<f64> {
    let shift = 16 - bits;
    let max = ((1u32 << bits) - 1) as f64;
    vips::ushorts(img)
        .unwrap()
        .into_iter()
        .map(|v| (v >> shift) as f64 / max)
        .collect()
}

/// The core's own decode of PQ or HLG BT.2020 signal, independent of
/// libvips: linear BT.709 floats.
fn own_decode(signal: &[f64], transfer: HdrTransfer) -> Vec<f32> {
    let m = colour::convert(&BT2020, &BT709);
    let lum = colour::luminance(&BT2020);
    signal
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|e| {
            let e = [e[0], e[1], e[2]];
            let lin = match transfer {
                HdrTransfer::Pq => e.map(|v| colour::pq_decode(v) / colour::SDR_WHITE_NITS),
                HdrTransfer::Hlg => colour::hlg_ootf(e.map(colour::hlg_inverse_oetf), lum),
            };
            colour::mul(&m, lin).map(|v| v as f32)
        })
        .collect()
}

/// AC-FMT-003.3's limit: S12 DaVinci WG against S4.
const DWG_LIMIT: Class = Class::Custom {
    max: Some(0.1),
    mean: 0.03,
};

fn exact(s: &check::Stats) -> bool {
    Class::Exact.passes(s)
}

/// Writes a source with an output, returning the result's path and how
/// it was resolved.
fn result_of(
    source: &Source,
    output: &Output,
    dir: &Path,
) -> (std::path::PathBuf, encode::Resolved) {
    let w = source.decode().unwrap();
    let r = write(source, &w, output, dir);
    (r.path, r.resolved)
}

fn tags(path: &Path, format: Format) -> check::Tags {
    check::tags::read(path, format).unwrap()
}

// ---------------------------------------------------------------- REQ-FMT-001

#[test]
fn ac_fmt_001_1_every_sample_opens_with_its_loader() {
    init();
    let loaders = [
        ("resolve/pq.png", "pngload"),
        ("resolve/hlg.png", "pngload"),
        ("lr/sample.avif", "heifload"),
        ("lr/sample.jxl", "jxlload"),
        ("lr/sample.jpg", "uhdrload"),
        ("lr/sample-sdr.jpg", "jpegload"),
        ("fh.png", "pngload"),
        ("android.jpg", "uhdrload"),
        ("android2.jpg", "jpegload"),
        ("generated/android2-rotated.jpg", "jpegload"),
        ("lr/sample-sdr2.jpg", "jpegload"),
        ("generated/prophoto-sdr.jxl", "jxlload"),
        ("generated/davinci-wg-pq.jxl", "jxlload"),
        ("lr/sample-large.jxl", "jxlload"),
        ("settings.png", "pngload"),
    ];
    for (file, loader) in loaders {
        assert_eq!(open(file).loader, loader, "{file}");
    }
    // A WebP made by the core's own webpsave.
    let dir = temp();
    let s = open("settings.png");
    let (path, _) = result_of(&s, &output("webp", Format::Webp), dir.path());
    assert_eq!(Source::open(&path).unwrap().loader, "webpload");
}

#[test]
fn ac_fmt_001_2_content_decides_not_the_extension() {
    init();
    let dir = temp();
    let png_named_jpg = dir.path().join("settings.jpg");
    std::fs::copy(sample("settings.png"), &png_named_jpg).unwrap();
    assert_eq!(Source::open(&png_named_jpg).unwrap().loader, "pngload");
    // S10 copied to android2.png is read as a JPEG (a small part of it is
    // enough to tell: the header).
    let jpeg_named_png = dir.path().join("android2.png");
    std::fs::copy(sample("android2.jpg"), &jpeg_named_png).unwrap();
    assert_eq!(Source::open(&jpeg_named_png).unwrap().loader, "jpegload");
    let text_named_png = write_file(dir.path(), "notes.png", b"just some text, not a picture");
    assert!(not_supported(&text_named_png).contains("not an image in a supported format"));
}

#[test]
fn ac_fmt_001_3_unsupported_files_say_why() {
    init();
    let dir = temp();
    let cases = [
        ("photo.heic", HEIC, "HEIF (HEVC)"),
        ("scan.tif", &tiff()[..], "TIFF"),
        ("anim.gif", GIF, "GIF"),
        (
            "bad.jpg",
            b"hello, this is text",
            "not an image in a supported format",
        ),
    ];
    for (name, bytes, reason) in cases {
        let path = write_file(dir.path(), name, bytes);
        let got = not_supported(&path);
        assert!(got.contains(reason), "{name}: {got}");
    }
}

#[test]
fn ac_fmt_001_4_other_loaders_are_blocked() {
    init();
    let dir = temp();
    let path = write_file(dir.path(), "scan.tif", &tiff());
    let name = path.to_str().unwrap();
    assert_eq!(
        vips::find_loader(name),
        None,
        "a loader would open the TIFF"
    );
    assert!(
        VipsImage::new_from_file(name).is_err(),
        "libvips opened the TIFF through the core"
    );
    rs_vips::Vips::error_clear();
}

#[test]
fn ac_fmt_001_5_only_the_first_frame_is_processed() {
    init();
    let dir = temp();
    // Two 16×16 frames: red, then green.
    let mut data = Vec::new();
    for colour in [[255u8, 0, 0], [0, 255, 0]] {
        for _ in 0..16 * 16 {
            data.extend_from_slice(&colour);
        }
    }
    let mut frames =
        vips::with_interpretation(&image(&data, 16, 32, 3), Interpretation::Srgb).unwrap();
    frames.set_int("page-height", 16).unwrap();
    let bytes = frames
        .webpsave_buffer_with_opts(VOption::new().set("lossless", true))
        .unwrap();
    let path = write_file(dir.path(), "anim.webp", &bytes);
    let s = Source::open(&path).unwrap();
    let (result, _) = result_of(&s, &output("png", Format::Png), dir.path());
    let r = VipsImage::new_from_file(result.to_str().unwrap()).unwrap();
    assert_eq!((r.get_width(), r.get_height()), (16, 16));
    let px = r.getpoint(8, 8).unwrap();
    assert!(
        px[0] > 250.0 && px[1] < 5.0,
        "the first frame is red, got {px:?}"
    );
}

#[test]
fn ac_fmt_001_6_greyscale_and_cmyk_become_rgb() {
    init();
    let dir = temp();
    let ramp: Vec<u8> = (0..64u32)
        .flat_map(|_| (0..64u32).map(|x| (x * 4) as u8))
        .collect();
    let grey = vips::with_interpretation(&image(&ramp, 64, 64, 1), Interpretation::BW).unwrap();
    let grey_path = write_file(dir.path(), "grey.png", &grey.pngsave_buffer().unwrap());
    let cmyk_data: Vec<u8> = (0..64 * 64)
        .flat_map(|i| [(i % 200) as u8, 40, 80, 10])
        .collect();
    let cmyk =
        vips::with_interpretation(&image(&cmyk_data, 64, 64, 4), Interpretation::Cmyk).unwrap();
    let cmyk_path = write_file(dir.path(), "cmyk.jpg", &cmyk.jpegsave_buffer().unwrap());

    for path in [&grey_path, &cmyk_path] {
        let s = Source::open(path).unwrap();
        let (result, _) = result_of(&s, &output("png", Format::Png), dir.path());
        let r = VipsImage::new_from_file(result.to_str().unwrap()).unwrap();
        assert_eq!(r.get_bands(), 3, "{}", path.display());
        if path == &grey_path {
            let px = r.write_to_memory();
            for p in px.as_chunks::<3>().0.iter() {
                let (lo, hi) = (p.iter().min().unwrap(), p.iter().max().unwrap());
                assert!(hi - lo <= 1, "grey pixel {p:?}");
            }
        }
    }
}

#[test]
fn ac_fmt_001_7_a_truncated_file_is_damaged_and_writes_nothing() {
    init();
    let dir = temp();
    let bytes = std::fs::read(sample("android2.jpg")).unwrap();
    let path = write_file(dir.path(), "half.jpg", &bytes[..bytes.len() / 2]);
    let out = dir.path().join("half-png.png");
    let result = Source::open(&path).and_then(|s| {
        let w = s.decode()?;
        process::process_output(&s, &w, &output("png", Format::Png), &out)
    });
    match result {
        Err(Error::Damaged(reason)) => assert!(!reason.is_empty()),
        Err(e) => panic!("expected damaged, got {e}"),
        Ok(_) => panic!("a truncated JPEG was written"),
    }
    let left: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n != "half.jpg")
        .collect();
    assert!(left.is_empty(), "files left behind: {left:?}");
}

// ---------------------------------------------------------------- REQ-FMT-002

#[test]
fn ac_fmt_002_1_samples_are_recognised() {
    use ColourPrimaries as P;
    use Transfer as T;
    let table: [(&str, bool, T, P, Step, bool); 15] = [
        (
            "resolve/pq.png",
            true,
            T::Pq,
            P::Bt2020,
            Step::IccCicpTag,
            false,
        ),
        (
            "resolve/hlg.png",
            true,
            T::Hlg,
            P::Bt2020,
            Step::IccCicpTag,
            false,
        ),
        ("lr/sample.avif", true, T::Pq, P::Bt2020, Step::Cicp, false),
        ("lr/sample.jxl", true, T::Pq, P::Bt2020, Step::Cicp, false),
        (
            "lr/sample.jpg",
            true,
            T::Srgb,
            P::DisplayP3,
            Step::Icc,
            true,
        ),
        (
            "lr/sample-sdr.jpg",
            false,
            T::Profile,
            P::AdobeRgb,
            Step::Icc,
            false,
        ),
        ("fh.png", true, T::Pq, P::Bt2020, Step::Cicp, false),
        ("android.jpg", true, T::Srgb, P::DisplayP3, Step::Icc, true),
        (
            "generated/android2-rotated.jpg",
            false,
            T::Srgb,
            P::Srgb,
            Step::Icc,
            false,
        ),
        (
            "lr/sample-sdr2.jpg",
            false,
            T::Srgb,
            P::DisplayP3,
            Step::Icc,
            false,
        ),
        (
            "generated/prophoto-sdr.jxl",
            false,
            T::Profile,
            P::Custom,
            Step::Icc,
            false,
        ),
        (
            "generated/davinci-wg-pq.jxl",
            true,
            T::Pq,
            P::Custom,
            Step::Icc,
            false,
        ),
        (
            "lr/sample-large.jxl",
            true,
            T::Pq,
            P::Bt2020,
            Step::Cicp,
            false,
        ),
        (
            "settings.png",
            false,
            T::Srgb,
            P::Srgb,
            Step::Default,
            false,
        ),
        ("android2.jpg", false, T::Srgb, P::Srgb, Step::Icc, false),
    ];
    for (file, hdr, transfer, primaries, step, gain_map) in table {
        let e = open(file).encoding;
        assert_eq!(
            (e.is_hdr(), e.transfer, e.primaries, e.step, e.gain_map),
            (hdr, transfer, primaries, step, gain_map),
            "{file}"
        );
    }
    // The standard profiles of S5, S8, S10 and S11, and the custom ones.
    assert_eq!(
        open("lr/sample.jpg").encoding.standard,
        Some(Standard::DisplayP3)
    );
    assert_eq!(
        open("android.jpg").encoding.standard,
        Some(Standard::DisplayP3)
    );
    assert_eq!(open("android2.jpg").encoding.standard, Some(Standard::Srgb));
    assert_eq!(
        open("lr/sample-sdr2.jpg").encoding.standard,
        Some(Standard::DisplayP3)
    );
    assert_eq!(open("lr/sample-sdr.jpg").encoding.standard, None);
    // S12's CICP is 2/2 and 2/16 (LV-4), which recognition skips.
    for (file, t) in [
        ("generated/prophoto-sdr.jxl", 2),
        ("generated/davinci-wg-pq.jxl", 16),
    ] {
        let s = open(file);
        assert_eq!(vips::int(&s.image, "cicp-colour-primaries"), Some(2));
        assert_eq!(
            vips::int(&s.image, "cicp-transfer-characteristics"),
            Some(t)
        );
    }
}

#[test]
fn ac_fmt_002_2_without_its_profile_s1_is_sdr() {
    let s = open("resolve/pq.png");
    let mut copy = vips::copy(&s.image).unwrap();
    vips::remove(&mut copy, "icc-profile-data");
    let bytes = copy
        .pngsave_buffer_with_opts(VOption::new().set("keep", 0).set("bitdepth", 16))
        .unwrap();
    let dir = temp();
    let path = write_file(dir.path(), "pq-no-icc.png", &bytes);
    let e = Source::open(&path).unwrap().encoding;
    assert!(!e.is_hdr());
    assert_eq!(
        (e.transfer, e.primaries, e.step),
        (Transfer::Srgb, ColourPrimaries::Srgb, Step::Default)
    );
}

// ---------------------------------------------------------------- REQ-FMT-003

#[test]
fn ac_fmt_003_1_pq_sources_match_the_cores_own_decode() {
    // (file, bits of the stored signal, crop of the 36 MP S13)
    for (file, bits, crop) in [
        ("lr/sample.avif", 10, None),
        ("lr/sample.jxl", 16, None),
        ("fh.png", 16, None),
        ("lr/sample-large.jxl", 16, Some((3000, 2000, 1024, 1024))),
    ] {
        let s = open(file);
        let mut decoded = s.decode().unwrap().rgb;
        let mut loaded = s.image.copy().unwrap();
        if let Some((x, y, w, h)) = crop {
            decoded = decoded.extract_area(x, y, w, h).unwrap();
            loaded = loaded.extract_area(x, y, w, h).unwrap();
        }
        let ours = own_decode(&signal(&loaded, bits), HdrTransfer::Pq);
        let core = vips::floats(&decoded).unwrap();
        let st = stats(&ours, &core, decoded.get_width() as usize);
        assert!(exact(&st), "{file}: {st}");
    }
}

#[test]
fn ac_fmt_003_2_resolve_pngs_match_the_cores_own_decode() {
    for (file, transfer) in [
        ("resolve/pq.png", HdrTransfer::Pq),
        ("resolve/hlg.png", HdrTransfer::Hlg),
    ] {
        let s = open(file);
        let core = floats(&s.decode().unwrap());
        let ours = own_decode(&signal(&s.image, 16), transfer);
        let st = stats(&ours, &core, s.image.get_width() as usize);
        assert!(exact(&st), "{file}: {st}");
    }
}

#[test]
fn ac_fmt_003_3_davinci_wide_gamut_decodes_like_s4() {
    let dwg = floats(&open("generated/davinci-wg-pq.jxl").decode().unwrap());
    let s4 = floats(&open("lr/sample.jxl").decode().unwrap());
    let st = stats(&s4, &dwg, 800);
    assert!(DWG_LIMIT.passes(&st), "S12 DaVinci WG against S4: {st}");
}

#[test]
fn ac_fmt_003_4_prophoto_decodes_like_s6() {
    let pro = floats(&open("generated/prophoto-sdr.jxl").decode().unwrap());
    let s6 = floats(&open("lr/sample-sdr.jpg").decode().unwrap());
    let st = stats(&s6, &pro, 800);
    // S12 was made from S6 decoded by ffmpeg's JPEG decoder, not libjpeg.
    assert!(
        Class::Icc { deep: false }.passes(&st),
        "S12 ProPhoto against S6: {st}"
    );
}

/// A reference saved as a 32-bit float JPEG XL with PQ or HLG BT.2020.
fn float_jxl(r: &check::Reference, transfer: HdrTransfer, dir: &Path) -> std::path::PathBuf {
    let w = r.to_working().unwrap();
    let encoded = w
        .rgb
        .scRGB2CICP_with_opts(
            VOption::new()
                .set("colour_primaries", 9)
                .set("transfer_characteristics", transfer.cicp())
                .set("depth", 16),
        )
        .unwrap();
    let float = encoded
        .cast(BandFormat::Float)
        .unwrap()
        .linear(&[1.0 / 65535.0], &[0.0])
        .unwrap();
    let mut float = vips::with_interpretation(&float, Interpretation::Scrgb).unwrap();
    for (n, v) in [
        ("cicp-colour-primaries", 9),
        ("cicp-transfer-characteristics", transfer.cicp()),
        ("cicp-matrix-coefficients", 0),
        ("cicp-full-range-flag", 1),
    ] {
        float.set_int(n, v).unwrap();
    }
    let bytes = float
        .jxlsave_buffer_with_opts(VOption::new().set("lossless", true))
        .unwrap();
    write_file(dir, &format!("{}-{transfer:?}-float.jxl", r.name), &bytes)
}

#[test]
fn ac_fmt_003_5_float_pq_and_hlg_jpeg_xl_decode_exactly() {
    init();
    let dir = temp();
    for r in [refs::ramp(), refs::patches()] {
        for transfer in [HdrTransfer::Pq, HdrTransfer::Hlg] {
            let path = float_jxl(&r, transfer, dir.path());
            let s = Source::open(&path).unwrap();
            assert_eq!(s.encoding.bits, 32, "{}: a float JPEG XL", path.display());
            let clip = Clip::of(&Target::Hdr {
                transfer,
                primaries: Standard::Bt2020,
            });
            let got = floats(&s.decode().unwrap());
            let st = check::compare::compare(&r.data, &got, r.width, &clip, None).unwrap();
            assert!(exact(&st), "{} {transfer:?}: {st}", r.name);
            // Without the LV-2 workaround the same file is far off.
            let plain = vips::floats(&s.image.CICP2scRGB().unwrap()).unwrap();
            let st = check::compare::compare(&r.data, &plain, r.width, &clip, None).unwrap();
            assert!(
                st.max > 100.0,
                "{} {transfer:?} without the workaround: {st}",
                r.name
            );
        }
    }
}

// ---------------------------------------------------------------- REQ-FMT-004

#[test]
fn ac_fmt_004_resolve_pngs_are_repaired() {
    let dir = temp();
    for (file, hdr, t) in [
        ("resolve/pq.png", HdrHandling::Pq, 16),
        ("resolve/hlg.png", HdrHandling::Hlg, 18),
    ] {
        let s = open(file);
        let mut o = output("png", Format::Png);
        o.hdr = Some(hdr);
        let w = s.decode().unwrap();
        let r = write(&s, &w, &o, dir.path());
        let t2 = tags(&r.path, Format::Png);
        assert_eq!(t2.cicp, Some([9, t, 0, 1]), "{file}");
        assert!(t2.icc.is_none(), "{file} has an iCCP chunk");
        let expected = check::expected(&w, &o).unwrap();
        assert_passes(file, &r.path, &r.resolved, &expected, Class::Exact);
    }
}

// ---------------------------------------------------------------- REQ-FMT-005

#[test]
fn ac_fmt_005_1_hdr_references_carry_cicp_and_pass() {
    init();
    let dir = temp();
    for r in [refs::ramp(), refs::patches()] {
        for (hdr, tname) in [(HdrHandling::Pq, "pq"), (HdrHandling::Hlg, "hlg")] {
            for (p, pname) in [
                (PrimariesSetting::Bt2020, "bt2020"),
                (PrimariesSetting::DisplayP3, "p3"),
            ] {
                let mut variants = Vec::new();
                variants.push((Format::Png, false, BitDepth::Auto));
                for bits in [10, 12] {
                    variants.push((Format::Avif, true, BitDepth::Bits(bits)));
                }
                variants.push((Format::Avif, false, BitDepth::Auto));
                variants.push((Format::JpegXl, true, BitDepth::Auto));
                variants.push((Format::JpegXl, false, BitDepth::Auto));
                for (f, lossless, bits) in variants {
                    let name = format!("{tname}-{pname}-{}-{lossless}-{bits:?}", f.key());
                    let mut o = output(&name, f);
                    o.hdr = Some(hdr);
                    o.primaries = p;
                    o.lossless = lossless;
                    o.bit_depth = bits;
                    let (path, resolved) = write_reference(&r, &o, dir.path());
                    let t = tags(&path, f);
                    assert!(t.icc.is_none(), "{} {name}: an ICC profile", r.name);
                    let class = Class::of(&resolved, None, false);
                    assert_passes(
                        &format!("{} {name}", r.name),
                        &path,
                        &resolved,
                        &expected_of(&r, &o),
                        class,
                    );
                }
            }
        }
    }
}

#[test]
fn ac_fmt_005_2_sdr_references_carry_their_tags_and_pass() {
    init();
    let dir = temp();
    for r in [refs::ramp(), refs::patches()] {
        for p in [
            PrimariesSetting::Srgb,
            PrimariesSetting::DisplayP3,
            PrimariesSetting::Bt2020,
        ] {
            for f in Format::ALL {
                for lossless in [true, false] {
                    if (f == Format::Png && !lossless) || (f == Format::Jpeg && lossless) {
                        continue;
                    }
                    let mut o = output(&format!("{p:?}-{}-{lossless}", f.key()), f);
                    o.hdr = Some(HdrHandling::Sdr);
                    o.primaries = p;
                    o.lossless = lossless;
                    let (path, resolved) = write_reference(&r, &o, dir.path());
                    let class = Class::of(&resolved, None, false);
                    assert_eq!(
                        class,
                        if o.is_lossless() {
                            Class::Bit8
                        } else {
                            Class::Lossy
                        }
                    );
                    assert_passes(
                        &format!("{} {}", r.name, o.name),
                        &path,
                        &resolved,
                        &expected_of(&r, &o),
                        class,
                    );
                }
            }
        }
    }
    // The P3 red patch in a lossless WebP with Display P3 primaries (LV-7).
    let r = refs::patches();
    let mut o = output("webp-p3-red", Format::Webp);
    o.hdr = Some(HdrHandling::Sdr);
    o.primaries = PrimariesSetting::DisplayP3;
    o.lossless = true;
    let (path, resolved) = write_reference(&r, &o, dir.path());
    let got = check::decode_result(&path).unwrap().rgb;
    let column = refs::patch_list()
        .iter()
        .position(|(l, _, _)| l == "P3 R")
        .unwrap();
    let x0 = column * refs::PATCH;
    let pick = |data: &[f32]| -> Vec<f32> {
        (0..r.height)
            .flat_map(|y| (x0..x0 + refs::PATCH).map(move |x| y * r.width + x))
            .flat_map(|i| data[3 * i..3 * i + 3].to_vec())
            .collect()
    };
    let st = check::compare::compare(
        &pick(&r.data),
        &pick(&got),
        refs::PATCH,
        &Clip::of(&resolved.target),
        None,
    )
    .unwrap();
    assert!(
        Class::Bit8.passes(&st),
        "P3 red in a lossless P3 WebP: {st}"
    );
}

#[test]
fn ac_fmt_005_3_adobe_rgb_keeps_its_profile() {
    let s = open("lr/sample-sdr.jpg");
    let w = s.decode().unwrap();
    let adobe = vips::blob(&s.image, "icc-profile-data").unwrap();
    let dir = temp();
    for f in Format::ALL {
        for lossless in [false, true] {
            if lossless && !f.has_lossless() {
                continue;
            }
            let mut o = output(&format!("{}-{lossless}", f.key()), f);
            o.lossless = lossless;
            let r = write(&s, &w, &o, dir.path());
            let t = tags(&r.path, f);
            assert!(
                t.cicp.is_none() || f == Format::JpegXl,
                "{}: CICP {:?}",
                o.name,
                t.cicp
            );
            let got = icc::parse(t.icc.as_deref().expect("a profile")).unwrap();
            let want = icc::parse(&adobe).unwrap();
            if f == Format::JpegXl && !o.is_lossless() {
                // libjxl stores it as a structured encoding (LV-23).
                assert!(got.equivalent(&want), "{}: {:?}", o.name, got.description);
            } else {
                assert_eq!(
                    got.description.as_deref(),
                    Some("Adobe RGB (1998)"),
                    "{}",
                    o.name
                );
            }
            let class = Class::of(&r.resolved, Some(&s.encoding), false);
            assert_eq!(
                class,
                if o.is_lossless() {
                    Class::Icc { deep: false }
                } else {
                    Class::Lossy
                }
            );
            assert_passes(
                &o.name,
                &r.path,
                &r.resolved,
                &check::expected(&w, &o).unwrap(),
                class,
            );
        }
    }
}

#[test]
fn ac_fmt_005_4_display_p3_becomes_cicp_in_avif_and_jpeg_xl() {
    let s = open("lr/sample-sdr2.jpg");
    let dir = temp();
    let mut avif = output("avif", Format::Avif);
    avif.lossless = true;
    let (path, _) = result_of(&s, &avif, dir.path());
    let t = tags(&path, Format::Avif);
    assert_eq!(t.cicp, Some([12, 13, 0, 1]));
    assert!(t.icc.is_none(), "the AVIF carries a profile");
    let (path, _) = result_of(&s, &output("jxl", Format::JpegXl), dir.path());
    let t = tags(&path, Format::JpegXl);
    assert_eq!(t.cicp.map(|c| (c[0], c[1])), Some((12, 13)));
    assert!(t.icc.is_none(), "the JPEG XL has no enum colour encoding");
}

#[test]
fn ac_fmt_005_5_hdr_jpeg_xl_is_always_16_bit() {
    let s = open("fh.png");
    let dir = temp();
    for lossless in [false, true] {
        let mut o = output(&format!("jxl-{lossless}"), Format::JpegXl);
        o.lossless = lossless;
        o.fit = Fit::LongEdge(500);
        let (path, r) = result_of(&s, &o, dir.path());
        assert_eq!(r.depth, 16);
        assert_eq!(
            tags(&path, Format::JpegXl).bits,
            Some(16),
            "lossless {lossless}"
        );
    }
    let mut o = output("jxl-8", Format::JpegXl);
    o.bit_depth = BitDepth::Bits(8);
    let e = encode::resolve(&o, &s.encoding).unwrap_err().to_string();
    assert!(e.contains("bit-depth") && e.contains("16"), "{e}");
}

#[test]
fn ac_fmt_005_6_an_sdr_jpeg_of_an_hdr_source_has_no_gain_map() {
    // S1, S2, S3, S4 and S7; S13 (36 MP) takes the same path as S4.
    let dir = temp();
    for file in [
        "resolve/pq.png",
        "resolve/hlg.png",
        "lr/sample.avif",
        "lr/sample.jxl",
        "fh.png",
    ] {
        let s = open(file);
        assert!(s.encoding.is_hdr(), "{file} is an HDR source");
        let mut o = output("sdr-jpeg", Format::Jpeg);
        o.hdr = Some(HdrHandling::Sdr);
        let (path, r) = result_of(&s, &o, dir.path());
        assert!(matches!(r.target, Target::Sdr { .. }), "{file}");
        let loaded = Source::open(&path).unwrap();
        assert_eq!(loaded.loader, "jpegload", "{file}");
        assert!(!loaded.encoding.gain_map, "{file}");
        assert!(!loaded.encoding.is_hdr(), "{file}");
        let gain_map_fields: Vec<String> = vips::fields(&loaded.image)
            .into_iter()
            .filter(|f| f.starts_with("gainmap"))
            .collect();
        assert!(gain_map_fields.is_empty(), "{file}: {gain_map_fields:?}");
    }
}

#[test]
fn ac_fmt_005_7_too_large_for_webp() {
    init();
    let dir = temp();
    let big = VipsImage::black(16384, 16)
        .unwrap()
        .cast(BandFormat::Float)
        .unwrap();
    let big = VipsImage::bandjoin(&[
        big.copy().unwrap(),
        big.copy().unwrap(),
        big.copy().unwrap(),
    ])
    .unwrap();
    let working = light_accretor::source::Working {
        rgb: vips::with_interpretation(&big, Interpretation::Scrgb).unwrap(),
        alpha: None,
    };
    let o = output("webp", Format::Webp);
    let e = process::encode_working(&check::reference_encoding(&o), &working, &o).unwrap_err();
    assert!(matches!(e, Error::TooLarge { .. }), "{e}");
    assert!(e.to_string().contains("16383"), "{e}");
    assert!(std::fs::read_dir(dir.path()).unwrap().next().is_none());
}

#[test]
fn ac_fmt_005_8_the_srgb_profile_can_be_left_out() {
    let s = open("android2.jpg");
    let w = s.decode().unwrap();
    let dir = temp();
    for f in [Format::Jpeg, Format::Webp, Format::Png] {
        let with = write(&s, &w, &output(&format!("{}-on", f.key()), f), dir.path());
        let mut o = output(&format!("{}-off", f.key()), f);
        o.srgb_profile = false;
        let without = write(&s, &w, &o, dir.path());
        let t = tags(&without.path, f);
        assert!(t.icc.is_none(), "{f}: still has a profile");
        if f == Format::Png {
            assert_eq!(t.cicp, Some([1, 13, 0, 1]));
        }
        assert!(
            without.bytes < with.bytes,
            "{f}: {} ≥ {}",
            without.bytes,
            with.bytes
        );
        // The same pixels: only the profile differs.
        let pixels = |p: &Path| {
            VipsImage::new_from_file(p.to_str().unwrap())
                .unwrap()
                .write_to_memory()
        };
        assert!(
            pixels(&with.path) == pixels(&without.path),
            "{f}: the pixels differ"
        );
    }
    let s11 = open("lr/sample-sdr2.jpg");
    let mut o = output("jpeg-off", Format::Jpeg);
    o.srgb_profile = false;
    let (path, _) = result_of(&s11, &o, dir.path());
    assert_eq!(
        tags(&path, Format::Jpeg).icc,
        Some(icc::write(Standard::DisplayP3))
    );
}

// ---------------------------------------------------------------- REQ-FMT-006

#[test]
fn ac_fmt_006_1_patches_clip_to_each_gamut() {
    init();
    let dir = temp();
    let r = refs::patches();
    for p in [
        PrimariesSetting::Srgb,
        PrimariesSetting::DisplayP3,
        PrimariesSetting::Bt2020,
    ] {
        let mut o = output(&format!("{p:?}"), Format::Png);
        o.hdr = Some(HdrHandling::Sdr);
        o.primaries = p;
        o.bit_depth = BitDepth::Bits(16);
        let (path, resolved) = write_reference(&r, &o, dir.path());
        assert_passes(
            &o.name,
            &path,
            &resolved,
            &expected_of(&r, &o),
            Class::Exact,
        );
    }
}

#[test]
fn ac_fmt_006_2_converted_primaries_carry_the_cores_profiles() {
    let dir = temp();
    for (file, p, standard, code) in [
        (
            "lr/sample-sdr2.jpg",
            PrimariesSetting::Srgb,
            Standard::Srgb,
            1,
        ),
        (
            "lr/sample-sdr.jpg",
            PrimariesSetting::DisplayP3,
            Standard::DisplayP3,
            12,
        ),
    ] {
        let s = open(file);
        let mut o = output("png", Format::Png);
        o.primaries = p;
        let (path, _) = result_of(&s, &o, dir.path());
        let t = tags(&path, Format::Png);
        assert_eq!(t.cicp, Some([code, 13, 0, 1]), "{file}");
        assert_eq!(t.icc, Some(icc::write(standard)), "{file}");
    }
}

#[test]
fn ac_fmt_006_3_davinci_wide_gamut_becomes_bt2020() {
    let dir = temp();
    let dwg = open("generated/davinci-wg-pq.jxl");
    let s4 = open("lr/sample.jxl");
    let mut avif = output("avif", Format::Avif);
    avif.hdr = Some(HdrHandling::Pq);
    avif.lossless = true;
    avif.bit_depth = BitDepth::Bits(12);
    let mut jxl = output("jxl", Format::JpegXl);
    jxl.hdr = Some(HdrHandling::Pq);
    jxl.lossless = true;
    for (o, class) in [(avif, Class::Bit12), (jxl, DWG_LIMIT)] {
        let (a, _) = result_of(&dwg, &o, dir.path());
        let (b, _) = result_of(&s4, &o, dir.path());
        let t = tags(&a, o.format);
        assert_eq!(t.cicp.map(|c| (c[0], c[1])), Some((9, 16)), "{}", o.name);
        let a = check::decode_result(&a).unwrap();
        let b = check::decode_result(&b).unwrap();
        let st = stats(&b.rgb, &a.rgb, a.width);
        assert!(class.passes(&st), "{}: S12 against S4: {st}", o.name);
    }
}

#[test]
fn ac_fmt_006_4_hdr_with_srgb_primaries_becomes_bt2020() {
    init();
    let dir = temp();
    let r = refs::ramp();
    let float = r.to_working().unwrap().rgb;
    let bytes = float
        .jxlsave_buffer_with_opts(VOption::new().set("lossless", true))
        .unwrap();
    let path = write_file(dir.path(), "ramp-linear.jxl", &bytes);
    let s = Source::open(&path).unwrap();
    assert_eq!(
        s.encoding.cicp,
        Some((1, 8)),
        "libvips' float JPEG XL is linear BT.709"
    );
    assert!(s.encoding.is_hdr());
    let mut o = output("avif", Format::Avif);
    o.lossless = true;
    o.bit_depth = BitDepth::Bits(12);
    let w = s.decode().unwrap();
    let res = write(&s, &w, &o, dir.path());
    assert_eq!(tags(&res.path, Format::Avif).cicp.map(|c| c[0]), Some(9));
    assert_passes(
        "ramp",
        &res.path,
        &res.resolved,
        &check::expected(&w, &o).unwrap(),
        Class::Bit12,
    );
}

#[test]
fn ac_fmt_006_5_prophoto_keeps_its_profile_or_converts() {
    let s = open("generated/prophoto-sdr.jxl");
    let w = s.decode().unwrap();
    let pro = icc::parse(&vips::blob(&s.image, "icc-profile-data").unwrap()).unwrap();
    let dir = temp();
    for f in Format::ALL {
        let r = write(&s, &w, &output(f.key(), f), dir.path());
        let got = icc::parse(tags(&r.path, f).icc.as_deref().expect("a profile")).unwrap();
        assert!(got.equivalent(&pro), "{f}: {:?}", got.description);
        if f != Format::JpegXl {
            assert_eq!(got.description, pro.description, "{f}");
        }
    }
    let mut png = output("png-srgb", Format::Png);
    png.primaries = PrimariesSetting::Srgb;
    let r = write(&s, &w, &png, dir.path());
    assert_eq!(
        tags(&r.path, Format::Png).cicp.map(|c| (c[0], c[1])),
        Some((1, 13))
    );
    let mut jpeg = output("jpeg-srgb", Format::Jpeg);
    jpeg.primaries = PrimariesSetting::Srgb;
    let r = write(&s, &w, &jpeg, dir.path());
    assert_eq!(
        tags(&r.path, Format::Jpeg).icc,
        Some(icc::write(Standard::Srgb))
    );
}

// ---------------------------------------------------------------- REQ-FMT-007

fn source_alpha() -> Vec<u8> {
    init();
    let img = VipsImage::new_from_file(sample("settings.png").to_str().unwrap()).unwrap();
    img.extract_band(3).unwrap().write_to_memory()
}

#[test]
fn ac_fmt_007_1_alpha_is_kept() {
    let s = open("settings.png");
    let w = s.decode().unwrap();
    let want = source_alpha();
    let dir = temp();
    for f in [Format::Png, Format::Avif, Format::JpegXl, Format::Webp] {
        for lossless in [true, false] {
            if f == Format::Png && !lossless {
                continue;
            }
            let mut o = output(&format!("{}-{lossless}", f.key()), f);
            o.lossless = lossless;
            let r = write(&s, &w, &o, dir.path());
            let got = check::alpha_bytes(&r.path).unwrap().expect("alpha");
            let worst = want
                .iter()
                .zip(&got)
                .map(|(a, b)| (*a as i32 - *b as i32).abs())
                .max()
                .unwrap();
            let limit = if lossless { 0 } else { 5 };
            assert!(worst <= limit, "{}: alpha off by {worst}", o.name);
        }
    }
}

fn jpeg_pixels(background: [u8; 3]) -> Vec<u8> {
    let s = open("settings.png");
    let mut o = output("jpeg", Format::Jpeg);
    o.background = background;
    let dir = temp();
    let (path, _) = result_of(&s, &o, dir.path());
    let img = VipsImage::new_from_file(path.to_str().unwrap()).unwrap();
    assert_eq!(img.get_bands(), 3);
    img.write_to_memory()
}

#[test]
fn ac_fmt_007_2_jpeg_flattens_onto_white() {
    let px = jpeg_pixels([255, 255, 255]);
    let corner = &px[0..3];
    assert!(corner.iter().all(|v| *v >= 254), "corner {corner:?}");
    for (i, a) in source_alpha().iter().enumerate() {
        if *a == 255 {
            let p = &px[3 * i..3 * i + 3];
            assert!(p.iter().all(|v| *v <= 40), "icon pixel {i}: {p:?}");
        }
    }
}

#[test]
fn ac_fmt_007_3_jpeg_flattens_onto_the_background() {
    let px = jpeg_pixels([255, 0, 0]);
    let c = &px[0..3];
    // JPEG rings next to the icon's edges in a 24×24 image.
    assert!(c[0] >= 250 && c[1] <= 10 && c[2] <= 10, "corner {c:?}");
}

// ---------------------------------------------------------------- REQ-FMT-008

/// The file's bytes for a source and output.
fn bytes_of(s: &Source, w: &light_accretor::source::Working, o: &Output) -> Vec<u8> {
    process::encode_result(s, w, o).unwrap().0
}

#[test]
fn ac_fmt_008_1_no_settings_means_the_defaults() {
    let s10 = open("android2.jpg");
    let w10 = s10.decode().unwrap();
    let mut q90 = output("jpeg", Format::Jpeg);
    q90.quality = Some(90);
    assert!(bytes_of(&s10, &w10, &output("jpeg", Format::Jpeg)) == bytes_of(&s10, &w10, &q90));

    let s = open("lr/sample-sdr2.jpg");
    let w = s.decode().unwrap();
    for f in [Format::Png, Format::Avif, Format::JpegXl, Format::Webp] {
        let mut explicit = output(f.key(), f);
        if f.has_quality() {
            explicit.quality = Some(f.default_quality());
        }
        explicit.effort = f.effort_range().map(|(_, _, d)| d);
        explicit.bit_depth = BitDepth::Bits(8);
        explicit.lossless = false;
        explicit.srgb_profile = true;
        assert!(
            bytes_of(&s, &w, &output(f.key(), f)) == bytes_of(&s, &w, &explicit),
            "{f}: the defaults differ from the explicit settings"
        );
    }
}

#[test]
fn ac_fmt_008_2_lower_quality_is_smaller_and_worse() {
    let s = open("fh.png");
    let w = s.decode().unwrap();
    let dir = temp();
    for f in [Format::Avif, Format::JpegXl] {
        let mut results = Vec::new();
        for q in [30, 90] {
            let mut o = output(&format!("{}-q{q}", f.key()), f);
            o.quality = Some(q);
            o.fit = Fit::LongEdge(1000);
            o.hdr = Some(HdrHandling::Pq);
            let r = write(&s, &w, &o, dir.path());
            let e = check::expected(&w, &o).unwrap();
            let got = check::decode_result(&r.path).unwrap();
            let st = check::compare::compare(
                &e.reference.data,
                &got.rgb,
                got.width,
                &Clip::of(&r.resolved.target),
                None,
            )
            .unwrap();
            results.push((r.bytes, st.mean));
        }
        assert!(results[0].0 < results[1].0, "{f}: sizes {results:?}");
        assert!(results[1].1 < results[0].1, "{f}: ΔE ITP means {results:?}");
    }
}

#[test]
fn ac_fmt_008_3_lossless_is_lossless_whatever_the_quality() {
    let dir = temp();
    for (file, class) in [
        ("settings.png", Class::Exact),
        ("lr/sample-sdr2.jpg", Class::Bit8),
    ] {
        let s = open(file);
        let w = s.decode().unwrap();
        for f in [Format::Avif, Format::JpegXl, Format::Webp] {
            let mut pixels = Vec::new();
            for q in [30, 90] {
                let mut o = output(&format!("{}-q{q}", f.key()), f);
                o.lossless = true;
                o.quality = Some(q);
                let r = write(&s, &w, &o, dir.path());
                assert_eq!(
                    Class::of(&r.resolved, Some(&s.encoding), false),
                    class,
                    "{file} {f}"
                );
                assert_passes(
                    &format!("{file} {f}"),
                    &r.path,
                    &r.resolved,
                    &check::expected(&w, &o).unwrap(),
                    class,
                );
                pixels.push(check::decode_result(&r.path).unwrap().rgb);
            }
            assert!(
                pixels[0] == pixels[1],
                "{file} {f}: quality changed a lossless result"
            );
        }
    }
}

#[test]
fn ac_fmt_008_4_auto_bit_depth() {
    let dir = temp();
    for (file, fit, want) in [
        ("generated/prophoto-sdr.jxl", Fit::None, [16, 16, 10]),
        ("android2.jpg", Fit::LongEdge(500), [8, 8, 8]),
    ] {
        let s = open(file);
        for (f, bits) in [Format::Png, Format::JpegXl, Format::Avif]
            .into_iter()
            .zip(want)
        {
            let mut o = output(f.key(), f);
            o.fit = fit;
            o.lossless = true;
            let (path, r) = result_of(&s, &o, dir.path());
            assert_eq!(r.depth, bits, "{file} {f}");
            assert_eq!(tags(&path, f).bits, Some(bits as u32), "{file} {f}");
        }
    }
    let s7 = open("fh.png");
    let mut o = output("avif", Format::Avif);
    o.fit = Fit::LongEdge(500);
    let (path, r) = result_of(&s7, &o, dir.path());
    assert_eq!((r.depth, tags(&path, Format::Avif).bits), (10, Some(10)));
}

#[test]
fn ac_fmt_008_5_unavailable_bit_depths_are_errors() {
    let s7 = open("fh.png");
    for (f, bits, allowed) in [
        (Format::Png, 12, "8, 16"),
        (Format::JpegXl, 10, "8, 16"),
        (Format::Avif, 16, "8, 10, 12"),
    ] {
        let mut o = output("x", f);
        o.bit_depth = BitDepth::Bits(bits);
        let e = encode::resolve(&o, &s7.encoding).unwrap_err().to_string();
        assert!(
            e.contains("bit-depth") && e.contains(allowed),
            "{f} {bits}: {e}"
        );
    }
}

#[test]
fn ac_fmt_008_6_lower_effort_is_larger_and_faster() {
    let s = open("fh.png");
    let w = s.decode().unwrap();
    for f in [Format::Avif, Format::JpegXl, Format::Png] {
        let (lo, hi, _) = f.effort_range().unwrap();
        let mut runs = Vec::new();
        for effort in [lo, hi] {
            let mut o = output(f.key(), f);
            o.effort = Some(effort);
            o.fit = Fit::LongEdge(500);
            o.hdr = Some(HdrHandling::Pq);
            // Lossy JPEG XL spends a higher effort on quality, not size.
            o.lossless = f == Format::JpegXl;
            let start = std::time::Instant::now();
            let size = bytes_of(&s, &w, &o).len();
            runs.push((size, start.elapsed()));
        }
        assert!(runs[0].0 >= runs[1].0, "{f}: sizes {runs:?}");
        assert!(runs[0].1 < runs[1].1, "{f}: times {runs:?}");
    }
}

#[test]
fn ac_fmt_008_7_out_of_range_settings_are_errors() {
    let pairs = |list: &[(&str, &str)]| -> Vec<(String, String)> {
        list.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    };
    for (list, key, range) in [
        (
            &[("format", "jpeg"), ("quality", "0")][..],
            "quality",
            "1–100",
        ),
        (
            &[("format", "jpeg"), ("quality", "101")][..],
            "quality",
            "1–100",
        ),
        (&[("format", "jxl"), ("effort", "10")][..], "effort", "1–9"),
        (&[("format", "webp"), ("effort", "7")][..], "effort", "0–6"),
    ] {
        let e = Output::from_pairs("o", &pairs(list))
            .unwrap_err()
            .to_string();
        assert!(e.contains(key) && e.contains(range), "{list:?}: {e}");
    }
}

// ---------------------------------------------------------------- REQ-FMT-009

#[test]
fn ac_fmt_009_1_savers_get_the_tables_options() {
    let s = open("lr/sample-sdr2.jpg");
    let opts = |o: &Output| encode::saver_options(&encode::resolve(o, &s.encoding).unwrap());
    let int = |v: i32| Some(Opt::Int(v));
    let b = |v: bool| Some(Opt::Bool(v));

    let png = opts(&output("p", Format::Png));
    assert_eq!(png.saver, "pngsave");
    assert_eq!(
        (
            png.get("bitdepth"),
            png.get("compression"),
            png.get("filter"),
            png.get("interlace"),
            png.get("palette")
        ),
        (int(8), int(6), int(248), b(false), b(false))
    );
    let mut o = output("p", Format::Png);
    o.effort = Some(9);
    o.bit_depth = BitDepth::Bits(16);
    let png = opts(&o);
    assert_eq!(
        (png.get("bitdepth"), png.get("compression")),
        (int(16), int(9))
    );

    let jpeg = opts(&output("j", Format::Jpeg));
    assert_eq!(jpeg.saver, "jpegsave");
    assert_eq!(
        (
            jpeg.get("Q"),
            jpeg.get("optimize_coding"),
            jpeg.get("interlace"),
            jpeg.get("subsample_mode")
        ),
        (int(90), b(true), b(false), int(0))
    );
    let mut o = output("j", Format::Jpeg);
    o.quality = Some(70);
    assert_eq!(opts(&o).get("Q"), int(70));

    let avif = opts(&output("a", Format::Avif));
    assert_eq!(avif.saver, "heifsave");
    assert_eq!(
        (
            avif.get("Q"),
            avif.get("lossless"),
            avif.get("bitdepth"),
            avif.get("effort"),
            avif.get("compression"),
            avif.get("encoder"),
            avif.get("subsample_mode")
        ),
        (int(60), b(false), int(8), int(4), int(4), int(1), int(0))
    );
    let mut o = output("a", Format::Avif);
    (o.quality, o.lossless, o.bit_depth, o.effort) = (Some(80), true, BitDepth::Bits(12), Some(7));
    let avif = opts(&o);
    assert_eq!(
        (
            avif.get("Q"),
            avif.get("lossless"),
            avif.get("bitdepth"),
            avif.get("effort")
        ),
        (int(80), b(true), int(12), int(7))
    );

    let jxl = opts(&output("x", Format::JpegXl));
    assert_eq!(jxl.saver, "jxlsave");
    assert_eq!(
        (
            jxl.get("Q"),
            jxl.get("lossless"),
            jxl.get("bitdepth"),
            jxl.get("effort"),
            jxl.get("tier"),
            jxl.get("interlace"),
            jxl.get("progressive"),
            jxl.get("distance")
        ),
        (
            int(90),
            b(false),
            int(8),
            int(7),
            int(0),
            b(false),
            b(false),
            None
        )
    );
    let mut o = output("x", Format::JpegXl);
    (o.quality, o.lossless, o.bit_depth, o.effort) = (Some(50), true, BitDepth::Bits(16), Some(3));
    let jxl = opts(&o);
    assert_eq!(
        (
            jxl.get("Q"),
            jxl.get("lossless"),
            jxl.get("bitdepth"),
            jxl.get("effort")
        ),
        (int(50), b(true), int(16), int(3))
    );

    let webp = opts(&output("w", Format::Webp));
    assert_eq!(webp.saver, "webpsave");
    assert_eq!(
        (
            webp.get("Q"),
            webp.get("lossless"),
            webp.get("effort"),
            webp.get("smart_subsample"),
            webp.get("alpha_q"),
            webp.get("exact"),
            webp.get("near_lossless"),
            webp.get("preset")
        ),
        (
            int(90),
            b(false),
            int(4),
            b(true),
            int(100),
            b(false),
            b(false),
            int(0)
        )
    );
    let mut o = output("w", Format::Webp);
    (o.quality, o.lossless, o.effort) = (Some(40), true, Some(6));
    let webp = opts(&o);
    assert_eq!(
        (webp.get("Q"), webp.get("lossless"), webp.get("effort")),
        (int(40), b(true), int(6))
    );
}

#[test]
fn ac_fmt_009_2_avif_matrix_coefficients() {
    let dir = temp();
    for (file, lossy_matrix) in [("fh.png", 9), ("android2.jpg", 1)] {
        let s = open(file);
        for lossless in [false, true] {
            let mut o = output(&format!("avif-{lossless}"), Format::Avif);
            o.lossless = lossless;
            o.fit = Fit::LongEdge(400);
            let (path, _) = result_of(&s, &o, dir.path());
            let matrix = tags(&path, Format::Avif).cicp.map(|c| c[2]);
            assert_eq!(
                matrix,
                Some(if lossless { 0 } else { lossy_matrix }),
                "{file} lossless {lossless}"
            );
        }
    }
}

#[test]
fn ac_fmt_009_3_jpeg_chroma_subsampling_follows_the_quality() {
    let s = open("lr/sample-sdr2.jpg");
    let dir = temp();
    for (q, want) in [(95, "4:4:4"), (85, "4:2:0")] {
        let mut o = output(&format!("q{q}"), Format::Jpeg);
        o.quality = Some(q);
        let (path, _) = result_of(&s, &o, dir.path());
        let img = VipsImage::new_from_file(path.to_str().unwrap()).unwrap();
        let got = vips::string(&img, "jpeg-chroma-subsample").unwrap_or_default();
        assert!(got.starts_with(want), "Q {q}: {got}");
    }
}

#[test]
fn own_profiles_decode_like_the_cores_colour_maths() {
    // The core's ICC profiles, read by lcms (icc_import), give the same
    // colours as the core's own sRGB curve and matrices.
    init();
    for standard in [Standard::Srgb, Standard::DisplayP3, Standard::Bt2020] {
        let ramp: Vec<u8> = (0..256u32)
            .flat_map(|x| [x as u8, (255 - x) as u8, (x / 2) as u8])
            .collect();
        let mut img =
            vips::with_interpretation(&image(&ramp, 256, 1, 3), Interpretation::Srgb).unwrap();
        img.set_blob_copy("icc-profile-data", &icc::write(standard))
            .unwrap();
        let lcms = img
            .icc_import_with_opts(
                VOption::new()
                    .set("embedded", true)
                    .set("pcs", 1)
                    .set("intent", 1),
            )
            .unwrap()
            .XYZ2scRGB()
            .unwrap();
        let got = vips::floats(&lcms).unwrap();
        let m = colour::convert(&standard.primaries(), &BT709);
        let ours: Vec<f32> = ramp
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| {
                colour::mul(
                    &m,
                    [0, 1, 2].map(|c| colour::srgb_decode(p[c] as f64 / 255.0)),
                )
                .map(|v| v as f32)
            })
            .collect();
        let st = stats(&ours, &got, 256);
        assert!(Class::Bit8.passes(&st), "{standard:?}: {st}");
    }
}
