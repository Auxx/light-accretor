//! AC-META-001.x to 008.x: the metadata a result carries (REQ-META).
//! Tests are named after the acceptance criteria they prove.
//!
//! **Remove all** results of a source with a DPI have EXIF with the
//! resolution, `Orientation` 1 and libvips' technical tags only, except PNG,
//! which has none (REQ-META-001's table, AC-META-004.2); without a DPI they
//! have none (AC-META-004.3).
//!
//! A gain map JPEG result's XMP is the kept, cleaned XMP alone, in one APP1
//! segment of its base image; the core writes no `hdrgm` XMP (REQ-META-008).

mod common;

use std::collections::BTreeSet;

use common::*;
use light_accretor::check::{self, Class, Clip};
use light_accretor::colour::icc::{self, Standard};
use light_accretor::encode::Resolved;
use light_accretor::metadata::exif::Exif;
use light_accretor::metadata::xmp::{self, Xmp};
use light_accretor::metadata::{app13, dpi};
use light_accretor::process::{self, SourceCache};
use light_accretor::settings::{Fit, Format, HdrHandling, Metadata, Output, PrimariesSetting};
use light_accretor::source::{Source, Working};
use light_accretor::vips;
use rs_vips::VipsImage;
use rs_vips::enums::{Angle, ForeignHeifCompression, ForeignHeifEncoder, ForeignKeep};
use rs_vips::voption::{Setter, VOption};

const FORMATS: [Format; 5] = [
    Format::Png,
    Format::Jpeg,
    Format::JpegXl,
    Format::Avif,
    Format::Webp,
];

const PRESETS: [Metadata; 3] = [
    Metadata::KeepAll,
    Metadata::KeepAllButGps,
    Metadata::RemoveAll,
];

/// A fit that keeps the tests fast; the pixels don't matter here.
const SMALL: Fit = Fit::LongEdge(400);

const S3: &str = "lr/sample.avif";
const S5: &str = "lr/sample.jpg";
const S6: &str = "lr/sample-sdr.jpg";
const S7: &str = "fh.png";
const S8: &str = "android.jpg";
const S10: &str = "android2.jpg";
const S10_ROTATED: &str = "generated/android2-rotated.jpg";
const S11: &str = "lr/sample-sdr2.jpg";
const S14: &str = "settings.png";

const GCAMERA: &str = "http://ns.google.com/photos/1.0/camera/";

const KEYWORDS: [&[u8]; 2] = [b"Light Accretor", b"metadata"];
const BY_LINE: &[u8] = b"Test author";

// ---------------------------------------------------------------- fixtures

/// A source with its decode, and what writes its results.
struct Loaded {
    source: Source,
    working: Working,
    cache: SourceCache,
    /// The folder of a source that the test made.
    _dir: Option<tempfile::TempDir>,
}

impl Loaded {
    fn new(source: Source, dir: Option<tempfile::TempDir>) -> Loaded {
        let working = source.decode().expect("the source decodes");
        Loaded {
            source,
            working,
            cache: SourceCache::new(),
            _dir: dir,
        }
    }

    fn open(file: &str) -> Loaded {
        Loaded::new(open(file), None)
    }

    /// One result's bytes, what it was resolved to and its size.
    fn encode(&self, output: &Output) -> (Vec<u8>, Resolved, (u32, u32)) {
        process::encode_result_cached(&self.source, &self.working, output, &self.cache)
            .unwrap_or_else(|e| panic!("{} → {}: {e}", self.source.path.display(), output.name))
    }

    /// One result, loaded back with libvips.
    fn result(&self, output: &Output) -> Back {
        Back::new(self.encode(output).0, output.format)
    }

    fn field(&self, name: &str) -> Option<String> {
        vips::string(&self.source.image, name)
    }

    fn blob(&self, name: &str) -> Option<Vec<u8>> {
        vips::blob(&self.source.image, name)
    }

    fn gps_names(&self) -> BTreeSet<String> {
        gps_names(&self.source.image)
    }
}

fn gps_names(image: &VipsImage) -> BTreeSet<String> {
    vips::fields(image)
        .into_iter()
        .filter(|f| f.starts_with("exif-ifd3-"))
        .collect()
}

/// An output of `format` with the preset, and no size change but `fit`.
fn out(format: Format, preset: Metadata, fit: Fit) -> Output {
    let mut o = output("md", format);
    o.metadata = preset;
    o.fit = fit;
    o
}

/// One IPTC record of the IIM stream.
fn iim(record: u8, dataset: u8, value: &[u8]) -> Vec<u8> {
    let mut r = vec![0x1C, record, dataset];
    r.extend((value.len() as u16).to_be_bytes());
    r.extend(value);
    r
}

/// An 8BIM resource of a Photoshop block.
fn resource(id: u16, data: &[u8]) -> Vec<u8> {
    let mut r = b"8BIM".to_vec();
    r.extend(id.to_be_bytes());
    r.extend([0, 0]); // an empty name, padded
    r.extend((data.len() as u32).to_be_bytes());
    r.extend(data);
    if data.len() % 2 == 1 {
        r.push(0);
    }
    r
}

/// The ids of a Photoshop block's resources.
fn resource_ids(block: &[u8]) -> Vec<u16> {
    let mut at = if block.starts_with(b"Photoshop 3.0\0") {
        14
    } else {
        0
    };
    let mut ids = Vec::new();
    while let Some(head) = block.get(at..at + 7) {
        if &head[..4] != b"8BIM" {
            break;
        }
        ids.push(u16::from_be_bytes([head[4], head[5]]));
        let name = (1 + usize::from(head[6])).next_multiple_of(2);
        let size_at = at + 6 + name;
        let Some(size) = block.get(size_at..size_at + 4) else {
            break;
        };
        let size = u32::from_be_bytes([size[0], size[1], size[2], size[3]]) as usize;
        at = size_at + 4 + size.next_multiple_of(2);
    }
    ids
}

/// Saves `image` as a JPEG that keeps all its metadata, and opens it.
fn saved_source(image: &VipsImage, name: &str) -> Loaded {
    let dir = temp();
    let path = dir.path().join(name);
    image
        .jpegsave_with_opts(
            path.to_str().unwrap(),
            VOption::new().set("keep", ForeignKeep::All as i32),
        )
        .expect("the fixture is saved");
    Loaded::new(Source::open(&path).expect("the fixture opens"), Some(dir))
}

/// S6 with IPTC keywords and a by-line, added with libvips fields (exiftool
/// isn't on the runners).
fn s6_with_iptc() -> Loaded {
    let s6 = open(S6);
    let mut block = vips::blob(&s6.image, "iptc-data").expect("S6 has a Photoshop block");
    let mut records = Vec::new();
    for keyword in KEYWORDS {
        records.extend(iim(2, 25, keyword));
    }
    records.extend(iim(2, 80, BY_LINE));
    block.extend(resource(0x0404, &records));
    let mut image = s6.image.copy().unwrap();
    image.set_blob_copy("iptc-data", &block).unwrap();
    saved_source(&image, "s6-iptc.jpg")
}

/// S10 with XMP `change`d, saved with all its metadata.
fn s10_with_xmp(change: impl Fn(&mut Xmp)) -> Loaded {
    jpeg_with_xmp(S10, change)
}

/// A sample JPEG with XMP `change`d, saved with all its metadata.
fn jpeg_with_xmp(file: &str, change: impl Fn(&mut Xmp)) -> Loaded {
    let sample = open(file);
    let mut packet = Xmp::parse(&vips::blob(&sample.image, "xmp-data").expect("it has XMP"))
        .expect("its XMP parses");
    change(&mut packet);
    let mut image = sample.image.copy().unwrap();
    image
        .set_blob_copy("xmp-data", &packet.serialise())
        .unwrap();
    saved_source(&image, "with-xmp.jpg")
}

// ---------------------------------------------------------------- reading

/// A result, loaded back with libvips (its metadata is read from the header).
struct Back {
    bytes: Vec<u8>,
    format: Format,
    image: VipsImage,
}

impl Back {
    fn new(bytes: Vec<u8>, format: Format) -> Back {
        let image = VipsImage::new_from_buffer(&bytes, "")
            .unwrap_or_else(|e| panic!("a {format} result loads: {e}"));
        Back {
            bytes,
            format,
            image,
        }
    }

    fn exif(&self) -> Option<Exif> {
        let blob = vips::blob(&self.image, "exif-data")?;
        Some(Exif::parse(&blob).expect("the result's EXIF parses"))
    }

    fn xmp(&self) -> Option<Xmp> {
        // `uhdrload` drops a gain map JPEG's XMP (LV-9): read the base image.
        let blob = if self.format == Format::Jpeg {
            let base = VipsImage::jpegload_buffer(&self.bytes).expect("the base image loads");
            vips::blob(&base, "xmp-data")?
        } else {
            vips::blob(&self.image, "xmp-data")?
        };
        Some(Xmp::parse(&blob).expect("the result's XMP parses"))
    }

    fn iptc(&self) -> Option<Vec<u8>> {
        vips::blob(&self.image, "iptc-data")
    }

    /// An EXIF field without libvips' description, "Google" for
    /// `Google (Google, ASCII, 7 components, 7 bytes)`.
    fn exif_value(&self, name: &str) -> Option<String> {
        vips::string(&self.image, name).map(|s| value_of(&s))
    }

    /// The colour metadata (REQ-FMT-005): ICC profile and CICP.
    fn colour(&self) -> (Option<Vec<u8>>, Vec<Option<i32>>) {
        (
            vips::blob(&self.image, "icc-profile-data"),
            [
                "cicp-colour-primaries",
                "cicp-transfer-characteristics",
                "cicp-matrix-coefficients",
            ]
            .iter()
            .map(|n| vips::int(&self.image, n))
            .collect(),
        )
    }

    fn what(&self, label: &str) -> String {
        format!("{label} as {}", self.format)
    }
}

fn value_of(s: &str) -> String {
    s.split(" (").next().unwrap_or(s).to_string()
}

/// The chunks of a PNG, as (type, data).
fn png_chunks(png: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut chunks = Vec::new();
    let mut at = 8;
    while let Some(head) = png.get(at..at + 8) {
        let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let kind = String::from_utf8_lossy(&head[4..8]).into_owned();
        let data = png.get(at + 8..at + 8 + len).expect("a whole chunk");
        chunks.push((kind, data.to_vec()));
        at += 12 + len;
    }
    chunks
}

/// No PNG text chunk but, when `xmp`, the one that holds XMP (REQ-META-001's
/// table: "PNG text chunks" aren't kept).
fn assert_png_text(what: &str, back: &Back, xmp: bool) {
    if back.format != Format::Png {
        return;
    }
    for (kind, data) in png_chunks(&back.bytes) {
        match kind.as_str() {
            "tEXt" | "zTXt" => panic!("{what}: a {kind} chunk"),
            "iTXt" => assert!(
                xmp && data.starts_with(b"XML:com.adobe.xmp\0"),
                "{what}: an iTXt chunk that isn't XMP, or XMP that the preset removes"
            ),
            _ => {}
        }
    }
}

/// No GPS in the fields and none in the file's EXIF.
fn assert_no_gps(what: &str, back: &Back) {
    assert!(
        gps_names(&back.image).is_empty(),
        "{what}: has exif-ifd3 fields {:?}",
        gps_names(&back.image)
    );
    assert!(
        !back.exif().is_some_and(|e| e.has_gps()),
        "{what}: has a GPS IFD"
    );
}

/// No EXIF thumbnail (IFD1) and no Photoshop thumbnail (AC-META-007.1).
fn assert_no_thumbnail(what: &str, back: &Back) {
    assert!(
        !vips::has(&back.image, "jpeg-thumbnail-data"),
        "{what}: has jpeg-thumbnail-data"
    );
    assert!(
        !vips::fields(&back.image)
            .iter()
            .any(|f| f.starts_with("exif-ifd1-")),
        "{what}: has exif-ifd1 fields"
    );
    if let Some(exif) = back.exif() {
        assert!(!exif.has_thumbnail(), "{what}: its EXIF has an IFD1");
    }
    if let Some(block) = back.iptc() {
        let ids = resource_ids(&block);
        for stale in [1005, 1033, 1036] {
            assert!(
                !ids.contains(&stale),
                "{what}: the APP13 block has resource {stale}"
            );
        }
    }
}

/// Whether the preset keeps XMP.
fn keeps(preset: Metadata) -> bool {
    preset != Metadata::RemoveAll
}

/// The EXIF tags a **Remove all** result must have: `Orientation`,
/// `XResolution`, `YResolution` and `ResolutionUnit` (REQ-META-004).
const RESOLUTION_TAGS: [u16; 4] = [0x0112, 0x011A, 0x011B, 0x0128];

/// The technical tags libvips' EXIF writer always adds, which a **Remove
/// all** result may also have (REQ-META-004): `YCbCrPositioning`,
/// `ExifVersion`, `ComponentsConfiguration`, `FlashpixVersion`, `ColorSpace`,
/// `PixelXDimension` and `PixelYDimension`.
const TECHNICAL_TAGS: [u16; 7] = [0x0213, 0x9000, 0x9101, 0xA000, 0xA001, 0xA002, 0xA003];

/// A **Remove all** result of a source with a DPI: EXIF with the resolution,
/// orientation 1 and the technical tags, nothing else; none in a PNG
/// (REQ-META-001's table, REQ-META-004).
fn assert_remove_all_exif(what: &str, back: &Back) {
    if back.format == Format::Png {
        assert!(back.exif().is_none(), "{what}: a PNG has EXIF");
        return;
    }
    let exif = back
        .exif()
        .unwrap_or_else(|| panic!("{what}: no EXIF, though the result has a DPI"));
    let tags = exif.tags();
    for tag in RESOLUTION_TAGS {
        assert!(tags.contains(&tag), "{what}: EXIF lacks tag {tag:#06x}");
    }
    for tag in &tags {
        assert!(
            RESOLUTION_TAGS.contains(tag) || TECHNICAL_TAGS.contains(tag),
            "{what}: EXIF has tag {tag:#06x}"
        );
    }
    assert_eq!(exif.orientation(), Some(1), "{what}: Orientation");
    assert!(exif.dpi().is_some(), "{what}: no resolution in EXIF");
    assert_no_gps(what, back);
}

/// A PNG's `pHYs` chunk: pixels per metre in x and y, and the unit.
fn phys(png: &[u8]) -> Option<(u32, u32, u8)> {
    let (_, data) = png_chunks(png)
        .into_iter()
        .find(|(kind, _)| kind == "pHYs")?;
    let be = |at: usize| u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]);
    Some((be(0), be(4), data[8]))
}

/// A result's DPI as the core's readers find it: a PNG's `pHYs` (metre),
/// the EXIF resolution of every other format.
fn result_dpi(back: &Back) -> Option<f64> {
    match back.format {
        Format::Png => match phys(&back.bytes)? {
            (x, y, 1) if x == y => Some(f64::from(x) * 0.0254),
            other => panic!("a pHYs chunk {other:?}"),
        },
        _ => back.exif()?.dpi(),
    }
}

/// libvips' reading of a result's DPI (`xres`, pixels per mm). Its WebP and
/// AVIF loaders ignore the EXIF resolution (LV-22), so only PNG, JPEG and
/// JPEG XL are comparable.
fn libvips_dpi(back: &Back) -> f64 {
    back.image.get_xres() * 25.4
}

fn assert_dpi(what: &str, back: &Back, want: f64) {
    // A PNG counts whole pixels per metre: within 0.1 DPI (AC-META-006.2).
    let got = result_dpi(back).unwrap_or_else(|| panic!("{what}: no DPI"));
    assert!((got - want).abs() < 0.1, "{what}: {got} DPI, not {want}");
    if matches!(back.format, Format::Png | Format::Jpeg | Format::JpegXl) {
        let got = libvips_dpi(back);
        assert!(
            (got - want).abs() < 0.1,
            "{what}: libvips reads {got} DPI, not {want}"
        );
    }
}

/// No EXIF resolution (`XResolution`, `YResolution`, `ResolutionUnit`).
fn assert_no_exif_resolution(what: &str, back: &Back) {
    if let Some(exif) = back.exif() {
        let tags = exif.tags();
        for tag in [0x011A_u16, 0x011B, 0x0128] {
            assert!(!tags.contains(&tag), "{what}: EXIF has tag {tag:#06x}");
        }
        assert_eq!(exif.dpi(), None, "{what}: EXIF has a DPI");
    }
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// `value` as a TIFF RATIONAL, in both byte orders.
fn rational(numerator: u32, denominator: u32) -> [Vec<u8>; 2] {
    let le = [numerator.to_le_bytes(), denominator.to_le_bytes()].concat();
    let be = [numerator.to_be_bytes(), denominator.to_be_bytes()].concat();
    [le, be]
}

/// A result written to a file, for the readers that take a path.
fn written(back: &Back, dir: &tempfile::TempDir, name: &str) -> std::path::PathBuf {
    let path = dir.path().join(name);
    std::fs::write(&path, &back.bytes).expect("the result is written");
    path
}

// ---------------------------------------------------------------- REQ-META-001

#[test]
fn ac_meta_001_1_no_setting_behaves_as_keep_all_but_gps() {
    let s10 = Loaded::open(S10_ROTATED);
    assert!(
        !s10.gps_names().is_empty(),
        "S10 has GPS tags to be removed"
    );
    // No metadata setting: the output's default.
    let mut o = output("default", Format::Jpeg);
    o.fit = SMALL;
    assert_eq!(o.metadata, Metadata::KeepAllButGps);
    let back = s10.result(&o);
    assert!(back.exif().is_some(), "S10 as JPEG has EXIF");
    assert_no_gps("S10 as JPEG", &back);
    assert_eq!(back.exif_value("exif-ifd0-Make").as_deref(), Some("Google"));
}

/// What a sample carries, for the table of REQ-META-001.
struct Sample {
    name: &'static str,
    loaded: Loaded,
    /// A field of its EXIF that the result keeps, with its value.
    exif_field: Option<&'static str>,
    gps: bool,
    /// An XMP property that survives the cleaning.
    xmp_property: Option<(&'static str, &'static str)>,
    iptc: bool,
}

#[test]
fn ac_meta_001_2_every_preset_and_format_give_the_kinds_of_the_table() {
    let samples = [
        Sample {
            name: "S10 rotated",
            loaded: Loaded::open(S10_ROTATED),
            exif_field: Some("exif-ifd0-Make"),
            gps: true,
            xmp_property: Some((GCAMERA, "shot_log_data")),
            iptc: false,
        },
        Sample {
            name: "S6 with IPTC",
            loaded: s6_with_iptc(),
            exif_field: Some("exif-ifd2-ExifVersion"),
            gps: false,
            xmp_property: Some((xmp::XMP_MM, "DocumentID")),
            iptc: true,
        },
        Sample {
            name: "S7",
            loaded: Loaded::open(S7),
            exif_field: None,
            gps: false,
            xmp_property: Some((xmp::XMP, "CreatorTool")),
            iptc: false,
        },
    ];
    for s in &samples {
        for format in FORMATS {
            let mut colours = Vec::new();
            for preset in PRESETS {
                let what = format!("{} as {format} with {preset:?}", s.name);
                let back = s.loaded.result(&out(format, preset, SMALL));
                let keeps = keeps(preset);

                // EXIF and GPS.
                assert_no_thumbnail(&what, &back);
                // All three samples have a DPI.
                if preset == Metadata::RemoveAll {
                    assert_remove_all_exif(&what, &back);
                }
                if let Some(field) = s.exif_field {
                    if keeps {
                        assert_eq!(
                            back.exif_value(field),
                            s.loaded.field(field).map(|v| value_of(&v)),
                            "{what}: {field}"
                        );
                    } else if field != "exif-ifd2-ExifVersion" {
                        // (ExifVersion is one of the technical tags that libvips
                        // adds to any EXIF, REQ-META-004; tags are checked by
                        // `assert_remove_all_exif`.)
                        assert!(
                            back.exif_value(field).is_none(),
                            "{what}: {field} is not removed"
                        );
                    }
                }
                if s.gps && preset == Metadata::KeepAll {
                    assert_eq!(
                        gps_names(&back.image),
                        s.loaded.gps_names(),
                        "{what}: its GPS tags"
                    );
                    assert!(back.exif().is_some_and(|e| e.has_gps()), "{what}: GPS IFD");
                } else {
                    assert_no_gps(&what, &back);
                }

                // XMP.
                // (S7's JPEG is a gain map JPEG: REQ-META-008.)
                match (keeps, s.xmp_property, back.xmp()) {
                    (true, Some((ns, name)), Some(x)) => assert_eq!(
                        x.get_property(ns, name),
                        Xmp::parse(&s.loaded.blob("xmp-data").unwrap())
                            .unwrap()
                            .get_property(ns, name),
                        "{what}: XMP {name}"
                    ),
                    (true, Some(_), None) => panic!("{what}: no XMP"),
                    (false, _, x) => assert!(x.is_none(), "{what}: has XMP"),
                    (true, None, _) => {}
                }

                // IPTC: only JPEG results with a Keep preset.
                match (format == Format::Jpeg && keeps, s.iptc) {
                    (true, true) => {
                        let block = back.iptc().unwrap_or_else(|| panic!("{what}: no IPTC"));
                        assert!(
                            !app13::iptc_records(&block).is_empty(),
                            "{what}: empty IPTC"
                        );
                    }
                    _ => assert!(back.iptc().is_none(), "{what}: has IPTC"),
                }

                // PNG text chunks.
                assert_png_text(&what, &back, keeps);

                colours.push(back.colour());
            }
            // The colour metadata is the result's own, whatever the preset.
            assert!(
                colours.windows(2).all(|w| w[0] == w[1]),
                "{} as {format}: the colour metadata depends on the preset",
                s.name
            );
        }
    }
}

// ---------------------------------------------------------------- REQ-META-002

#[test]
fn ac_meta_002_1_keep_all_keeps_exif_gps_make_model_date_and_xmp() {
    let s10 = Loaded::open(S10_ROTATED);
    let gps = s10.gps_names();
    assert_eq!(gps.len(), 10, "S10 has 10 GPS tags");
    let source_xmp = Xmp::parse(&s10.blob("xmp-data").unwrap()).unwrap();
    let shot_log = source_xmp.get_property(GCAMERA, "shot_log_data");
    assert!(shot_log.is_some(), "S10's XMP has a property to keep");
    for format in FORMATS {
        let back = s10.result(&out(format, Metadata::KeepAll, SMALL));
        let what = back.what("S10 rotated");
        assert_eq!(gps_names(&back.image), gps, "{what}: the GPS tags");
        assert!(back.exif().is_some_and(|e| e.has_gps()), "{what}: GPS IFD");
        for field in [
            "exif-ifd0-Make",
            "exif-ifd0-Model",
            "exif-ifd2-DateTimeOriginal",
        ] {
            assert_eq!(
                back.exif_value(field),
                s10.field(field).map(|v| value_of(&v)),
                "{what}: {field}"
            );
        }
        let kept = back.xmp().unwrap_or_else(|| panic!("{what}: no XMP"));
        assert_eq!(
            kept.get_property(GCAMERA, "shot_log_data"),
            shot_log,
            "{what}: its XMP property"
        );
    }
}

#[test]
fn ac_meta_002_2_keep_all_keeps_iptc_in_jpeg_without_the_photoshop_resolution() {
    let s6 = s6_with_iptc();
    let source_block = s6.blob("iptc-data").unwrap();
    let source_records: Vec<_> = app13::iptc_records(&source_block)
        .into_iter()
        .filter(|(record, _, _)| *record == 2)
        .collect();
    assert_eq!(
        source_records.len(),
        KEYWORDS.len() + 1,
        "the fixture has keywords and a by-line"
    );
    // S6's own block has a Photoshop resolution and a thumbnail.
    let ids = resource_ids(&source_block);
    assert!(ids.contains(&1005) && ids.contains(&1036), "{ids:?}");

    let jpeg = s6.result(&out(Format::Jpeg, Metadata::KeepAll, SMALL));
    let block = jpeg.iptc().expect("the JPEG has an APP13 block");
    let records: Vec<_> = app13::iptc_records(&block)
        .into_iter()
        .filter(|(record, _, _)| *record == 2)
        .collect();
    assert_eq!(records, source_records, "the keywords and the by-line");
    let ids = resource_ids(&block);
    for stale in [1005, 1033, 1036] {
        assert!(!ids.contains(&stale), "the block has resource {stale}");
    }

    for format in [Format::Png, Format::Avif, Format::JpegXl, Format::Webp] {
        let back = s6.result(&out(format, Metadata::KeepAll, SMALL));
        assert!(back.iptc().is_none(), "S6 as {format} has IPTC");
    }
}

#[test]
fn ac_meta_002_3_keep_all_with_dpi_300_leaves_no_240_dpi() {
    let s6 = Loaded::open(S6);
    assert_eq!(dpi::of_source(&s6.source), Some(240.0), "S6 has 240 DPI");
    let source_block = s6.blob("iptc-data").unwrap();
    assert!(
        resource_ids(&source_block).contains(&1005),
        "S6's Photoshop block has a resolution resource"
    );
    for preset in [Metadata::KeepAll, Metadata::KeepAllButGps] {
        let mut o = out(Format::Jpeg, preset, SMALL);
        o.dpi = Some(300);
        let back = s6.result(&o);
        let what = format!("S6 as JPEG with {preset:?} and DPI 300");
        // Every reader the test uses: libvips and the core's EXIF reader.
        assert_dpi(&what, &back, 300.0);
        assert_eq!(back.exif().unwrap().dpi(), Some(300.0), "{what}: EXIF");
        // No 240 DPI is left anywhere in the file: not in EXIF (its IFD1
        // thumbnail has 72), not as a Photoshop resource, not as a rational.
        assert_no_thumbnail(&what, &back);
        if let Some(block) = back.iptc() {
            assert!(!resource_ids(&block).contains(&1005), "{what}: APP13 1005");
        }
        for (n, d) in [(240, 1), (240_000, 1000)] {
            for needle in rational(n, d) {
                assert!(
                    !contains(&back.bytes, &needle),
                    "{what}: a resolution of {n}/{d} is left in the file"
                );
            }
        }
        let xmp = back
            .xmp()
            .map(|x| String::from_utf8_lossy(&x.serialise()).into_owned());
        assert!(
            !xmp.unwrap_or_default().contains("Resolution"),
            "{what}: XMP has a resolution"
        );
    }
}

// ---------------------------------------------------------------- REQ-META-003

#[test]
fn ac_meta_003_1_keep_all_but_gps_has_no_gps_and_keeps_the_camera() {
    for file in [S8, S10] {
        let s = Loaded::open(file);
        assert!(!s.gps_names().is_empty(), "{file} has GPS tags");
        for format in FORMATS {
            let back = s.result(&out(format, Metadata::KeepAllButGps, SMALL));
            let what = back.what(file);
            assert!(back.exif().is_some(), "{what}: no EXIF");
            assert_no_gps(&what, &back);
            for field in [
                "exif-ifd0-Make",
                "exif-ifd0-Model",
                "exif-ifd2-DateTimeOriginal",
            ] {
                assert_eq!(
                    back.exif_value(field),
                    s.field(field).map(|v| value_of(&v)),
                    "{what}: {field}"
                );
            }
        }
    }
}

#[test]
fn ac_meta_003_2_keep_all_but_gps_removes_the_gps_properties_of_xmp() {
    let s10 = s10_with_xmp(|x| {
        x.set_property(xmp::EXIF, "GPSLatitude", "51,31.5N");
        x.set_property(xmp::EXIF, "GPSLongitude", "0,29.4W");
        x.set_property(xmp::XMP, "CreatorTool", "Light Accretor test");
    });
    let source = Xmp::parse(&s10.blob("xmp-data").unwrap()).unwrap();
    assert!(source.get_property(xmp::EXIF, "GPSLatitude").is_some());
    for format in FORMATS {
        // Keep all keeps the GPS properties: the fixture works.
        let all = s10.result(&out(format, Metadata::KeepAll, SMALL));
        let kept = all.xmp().unwrap_or_else(|| panic!("{format}: no XMP"));
        assert!(
            kept.get_property(xmp::EXIF, "GPSLatitude").is_some(),
            "{format}: Keep all loses exif:GPSLatitude"
        );

        let back = s10.result(&out(format, Metadata::KeepAllButGps, SMALL));
        let what = back.what("S10 with GPS in XMP");
        let x = back.xmp().unwrap_or_else(|| panic!("{what}: no XMP"));
        for name in ["GPSLatitude", "GPSLongitude"] {
            assert!(x.get_property(xmp::EXIF, name).is_none(), "{what}: {name}");
        }
        assert!(
            !String::from_utf8_lossy(&x.serialise()).contains("GPS"),
            "{what}: some GPS property is left"
        );
        assert_eq!(
            x.get_property(xmp::XMP, "CreatorTool").as_deref(),
            Some("Light Accretor test"),
            "{what}: its other properties"
        );
    }
}

// ---------------------------------------------------------------- REQ-META-004

#[test]
fn ac_meta_004_1_remove_all_leaves_no_gps_xmp_iptc_or_camera() {
    let s10 = Loaded::open(S10_ROTATED);
    for format in FORMATS {
        let back = s10.result(&out(format, Metadata::RemoveAll, SMALL));
        let what = back.what("S10 rotated with Remove all");
        assert_no_gps(&what, &back);
        assert!(back.xmp().is_none(), "{what}: has XMP");
        assert!(back.iptc().is_none(), "{what}: has IPTC");
        for field in [
            "exif-ifd0-Make",
            "exif-ifd0-Model",
            "exif-ifd2-DateTimeOriginal",
        ] {
            assert!(back.exif_value(field).is_none(), "{what}: has {field}");
        }
        assert_png_text(&what, &back, false);
        // S10 rotated has a DPI (72), so EXIF is cut down to the resolution.
        assert_remove_all_exif(&what, &back);
    }
}

#[test]
fn ac_meta_004_2_remove_all_keeps_only_the_resolution_in_exif() {
    let s6 = Loaded::open(S6);
    assert_eq!(dpi::of_source(&s6.source), Some(240.0), "S6 has 240 DPI");
    for format in FORMATS {
        let back = s6.result(&out(format, Metadata::RemoveAll, SMALL));
        let what = back.what("S6 with Remove all");
        assert_remove_all_exif(&what, &back);
        assert_dpi(&what, &back, 240.0);
        if format == Format::Png {
            // A `pHYs` chunk of 240 DPI: 9449 pixels per metre.
            assert_eq!(phys(&back.bytes), Some((9449, 9449, 1)), "{what}: pHYs");
        } else {
            let exif = back.exif().expect("checked above");
            assert_eq!(exif.dpi(), Some(240.0), "{what}: EXIF resolution");
        }
        assert!(back.xmp().is_none() && back.iptc().is_none(), "{what}");
    }
}

#[test]
fn ac_meta_004_3_remove_all_of_a_source_without_dpi_has_no_exif() {
    let s14 = Loaded::open(S14);
    for format in FORMATS {
        let back = s14.result(&out(format, Metadata::RemoveAll, Fit::None));
        let what = back.what("S14 with Remove all");
        assert!(!vips::has(&back.image, "exif-data"), "{what}: has EXIF");
        assert!(
            !vips::fields(&back.image)
                .iter()
                .any(|f| f.starts_with("exif-ifd")),
            "{what}: has exif fields"
        );
        assert_png_text(&what, &back, false);
    }
}

#[test]
fn ac_meta_004_4_remove_all_keeps_the_colour_metadata() {
    let s11 = Loaded::open(S11);
    let p3 = icc::write(Standard::DisplayP3);
    for format in FORMATS {
        let back = s11.result(&out(format, Metadata::RemoveAll, SMALL));
        let what = back.what("S11 with Remove all");
        match format {
            // These carry the profile; AVIF and JPEG XL carry CICP.
            Format::Jpeg | Format::Png | Format::Webp => assert_eq!(
                vips::blob(&back.image, "icc-profile-data").as_deref(),
                Some(p3.as_slice()),
                "{what}: the core's Display P3 profile"
            ),
            Format::Avif | Format::JpegXl => assert_eq!(
                vips::int(&back.image, "cicp-colour-primaries"),
                Some(12),
                "{what}: CICP Display P3"
            ),
        }
        // The same as with Keep all.
        let all = s11.result(&out(format, Metadata::KeepAll, SMALL));
        assert_eq!(back.colour(), all.colour(), "{what}: colour like Keep all");
    }
}

// ---------------------------------------------------------------- REQ-META-007

#[test]
fn ac_meta_007_1_no_result_has_a_thumbnail() {
    // The EXIF thumbnail is in S6 and S10; S6 has Photoshop's too.
    let with_thumbnail = [S6, S10_ROTATED];
    for file in [S3, S6, S7, S8, S10_ROTATED, S11, S14] {
        let s = Loaded::open(file);
        for format in FORMATS {
            for preset in PRESETS {
                let back = s.result(&out(format, preset, Fit::LongEdge(300)));
                let what = format!("{file} as {format} with {preset:?}");
                assert_no_thumbnail(&what, &back);
                // Not for want of EXIF: Keep all keeps the rest of it.
                if with_thumbnail.contains(&file) && preset == Metadata::KeepAll {
                    assert!(back.exif().is_some(), "{what}: no EXIF");
                }
            }
        }
    }
}

#[test]
fn ac_meta_007_2_exif_pixel_dimensions_are_the_results() {
    let s10 = Loaded::open(S10_ROTATED);
    for format in FORMATS {
        let mut o = out(
            format,
            Metadata::KeepAll,
            Fit::Box {
                width: Some(1000),
                height: Some(1000),
            },
        );
        o.name = "box".into();
        let back = s10.result(&o);
        let exif = back.exif().unwrap_or_else(|| panic!("{format}: no EXIF"));
        assert_eq!(exif.value(0xA002), Some(1000), "{format}: PixelXDimension");
        assert_eq!(exif.value(0xA003), Some(753), "{format}: PixelYDimension");
    }
}

#[test]
fn ac_meta_007_3_exif_colour_space_follows_the_primaries() {
    let s10 = Loaded::open(S10_ROTATED);
    for format in FORMATS {
        for (primaries, colour_space) in [
            (PrimariesSetting::Keep, 1),
            (PrimariesSetting::DisplayP3, 65535),
        ] {
            let mut o = out(format, Metadata::KeepAll, SMALL);
            o.primaries = primaries;
            let back = s10.result(&o);
            let exif = back.exif().unwrap_or_else(|| panic!("{format}: no EXIF"));
            assert_eq!(
                exif.value(0xA001),
                Some(colour_space),
                "{format} with {primaries:?}: ColorSpace"
            );
        }
    }
}

/// The gain map, HDR description and `HasExtendedXMP` of the source's XMP.
const STALE: [&str; 5] = [
    xmp::HDRGM,
    xmp::GCONTAINER,
    xmp::GCONTAINER_ITEM,
    xmp::HDR,
    "HasExtendedXMP",
];

fn assert_no_stale_xmp(what: &str, back: &Back, schemas: &[&str]) {
    let Some(x) = back.xmp() else { return };
    let text = String::from_utf8_lossy(&x.serialise()).into_owned();
    for stale in schemas {
        assert!(!text.contains(stale), "{what}: XMP has {stale}");
    }
}

#[test]
fn ac_meta_007_4_stale_xmp_is_removed() {
    // S8, a gain map JPEG: its XMP has the gain map's (`hdrgm`) and Google's
    // container (`GContainer`) properties, read from the file with `jpegload`
    // (LV-9). No result has them: its gain map JPEG result has none of its
    // own either (REQ-META-008).
    let s8 = Loaded::open(S8);
    let source = vips::blob(
        &VipsImage::jpegload(s8.source.path.to_str().unwrap()).unwrap(),
        "xmp-data",
    )
    .expect("S8's file has XMP");
    let source = String::from_utf8_lossy(&source).into_owned();
    assert!(
        source.contains(xmp::HDRGM) && source.contains(xmp::GCONTAINER),
        "S8's XMP has the gain map's and the container's properties"
    );
    for format in [Format::Png, Format::Avif, Format::Jpeg] {
        let back = s8.result(&out(format, Metadata::KeepAll, SMALL));
        assert_no_stale_xmp(&back.what("S8"), &back, &STALE[..3]);
    }

    // The same with a source that has such XMP now: S10 with the gain map's,
    // Google's container, Adobe's HDR description.
    let s10 = s10_with_xmp(|x| {
        x.set_property(xmp::HDRGM, "Version", "1.0");
        x.set_property(xmp::GCONTAINER, "Directory", "x");
        x.set_property(xmp::HDR, "ccv_max_luminance_nits", "703.7");
        x.set_property(xmp::XMP, "CreatorTool", "Light Accretor test");
    });
    let source = String::from_utf8_lossy(&s10.blob("xmp-data").unwrap()).into_owned();
    assert!(source.contains("HasExtendedXMP") && source.contains(xmp::HDRGM));
    for format in FORMATS {
        let back = s10.result(&out(format, Metadata::KeepAll, SMALL));
        let what = back.what("S10 with a gain map's XMP");
        let x = back.xmp().unwrap_or_else(|| panic!("{what}: no XMP"));
        assert_no_stale_xmp(&what, &back, &STALE);
        assert_eq!(
            x.get_property(xmp::XMP, "CreatorTool").as_deref(),
            Some("Light Accretor test"),
            "{what}: its other properties"
        );
    }

    // S3 as an SDR JPEG: its XMP has Adobe's HDR description.
    let s3 = Loaded::open(S3);
    let source = String::from_utf8_lossy(&s3.blob("xmp-data").unwrap()).into_owned();
    assert!(source.contains(xmp::HDR), "S3's XMP has the hdr schema");
    let mut o = out(Format::Jpeg, Metadata::KeepAll, SMALL);
    o.hdr = Some(HdrHandling::Sdr);
    let back = s3.result(&o);
    let x = back.xmp().expect("S3 as JPEG has XMP");
    assert_no_stale_xmp("S3 as an SDR JPEG", &back, &STALE);
    assert!(
        x.get_property(xmp::XMP_MM, "DocumentID").is_some(),
        "S3 as an SDR JPEG: its other properties"
    );

    // S10's own XMP has `xmpNote:HasExtendedXMP` (alone, so nothing is left
    // of it); S10 rotated's has other properties too.
    for (file, has_other) in [(S10, false), (S10_ROTATED, true)] {
        let s10 = Loaded::open(file);
        for format in FORMATS {
            let back = s10.result(&out(format, Metadata::KeepAll, SMALL));
            let what = back.what(file);
            assert!(!has_other || back.xmp().is_some(), "{what}: no XMP");
            assert_no_stale_xmp(&what, &back, &STALE);
        }
    }
}

// ---------------------------------------------------------------- REQ-META-005

/// The lowest effort of the format's scale, to keep the full-size results
/// quick (the pixels are the same kind of lossy).
fn quick(mut o: Output) -> Output {
    if let Some((lowest, _, _)) = o.format.effort_range() {
        o.effort = Some(lowest);
    }
    o
}

#[test]
fn ac_meta_005_1_s10_rotated_is_upright_and_matches_s10_turned_clockwise() {
    let rotated = Loaded::open(S10_ROTATED);
    assert_eq!(
        rotated.source.orientation(),
        6,
        "S10 rotated has orientation 6"
    );
    assert_eq!(rotated.source.upright_size(), (4080, 3072));
    // S10 itself is upright (orientation 1): turned 90° clockwise it is what
    // S10 rotated shows.
    let s10 = Loaded::open(S10);
    let turned = s10.working.rgb.rot(Angle::D90).expect("S10 turns");
    assert_eq!((turned.get_width(), turned.get_height()), (4080, 3072));
    let expected = vips::floats(&turned).expect("S10 turned has pixels");
    let dir = temp();
    for format in FORMATS {
        // The pixels don't depend on the preset: they are compared with S10
        // once per format, and the other presets must decode to the same.
        let mut first: Option<Vec<u8>> = None;
        for preset in PRESETS {
            let what = format!("S10 rotated as {format} with {preset:?}");
            let (bytes, resolved, size) = rotated.encode(&quick(out(format, preset, Fit::None)));
            assert_eq!(size, (4080, 3072), "{what}: its planned size");
            let back = Back::new(bytes, format);
            assert_eq!(
                (back.image.get_width(), back.image.get_height()),
                (4080, 3072),
                "{what}: its size"
            );
            let orientation = vips::int(&back.image, "orientation");
            assert!(
                matches!(orientation, None | Some(1)),
                "{what}: orientation {orientation:?}"
            );
            let pixels = back.image.write_to_memory();
            match &first {
                None => {
                    let path = written(&back, &dir, &format!("s10.{}", format.extension()));
                    let decoded = check::decode_result(&path).expect("the result decodes");
                    let class = Class::of(&resolved, Some(&rotated.source.encoding), false);
                    let stats = check::compare::compare(
                        &expected,
                        &decoded.rgb,
                        decoded.width,
                        &Clip::of(&resolved.target),
                        None,
                    )
                    .unwrap_or_else(|e| panic!("{what}: {e}"));
                    assert!(
                        class.passes(&stats),
                        "{what}: {stats} is outside the {} limit",
                        class.name()
                    );
                    first = Some(pixels);
                }
                Some(f) => assert!(
                    *f == pixels,
                    "{what}: its pixels differ from the first preset's"
                ),
            }
        }
    }
}

#[test]
fn ac_meta_005_2_orientation_is_1_in_exif_the_codestream_and_avif() {
    let s10 = Loaded::open(S10_ROTATED);
    let dir = temp();
    for format in FORMATS {
        for preset in PRESETS {
            let back = s10.result(&out(format, preset, SMALL));
            let what = format!("S10 rotated as {format} with {preset:?}");
            // Wherever there is EXIF: S10 rotated has a DPI, so every result
            // has some but a PNG with Remove all.
            match back.exif() {
                Some(exif) => assert_eq!(exif.orientation(), Some(1), "{what}: EXIF"),
                None => assert!(
                    format == Format::Png && preset == Metadata::RemoveAll,
                    "{what}: no EXIF"
                ),
            }
            let field = vips::int(&back.image, "orientation");
            assert!(
                matches!(field, None | Some(1)),
                "{what}: orientation {field:?}"
            );
            match format {
                // libvips' `jxlload` reports the codestream's orientation.
                Format::JpegXl => assert_eq!(field, Some(1), "{what}: the codestream"),
                Format::Avif => {
                    let path = written(&back, &dir, "s10.avif");
                    let tags = check::tags::read(&path, Format::Avif).expect("the AVIF reads");
                    assert!(!tags.irot, "{what}: has an irot box");
                }
                _ => {}
            }
        }
    }
    // The `irot` reader does see a rotation: an AVIF saved with orientation 6.
    let mut sideways = s10
        .source
        .image
        .extract_area(0, 0, 64, 64)
        .unwrap()
        .copy()
        .unwrap();
    sideways.set_int("orientation", 6).unwrap();
    let avif = sideways
        .heifsave_buffer_with_opts(
            VOption::new()
                .set("compression", ForeignHeifCompression::Av1 as i32)
                .set("encoder", ForeignHeifEncoder::Aom as i32),
        )
        .expect("the AVIF is saved");
    let path = dir.path().join("sideways.avif");
    std::fs::write(&path, avif).unwrap();
    assert!(check::tags::read(&path, Format::Avif).unwrap().irot);
}

#[test]
fn ac_meta_005_2_kept_xmp_orientation_is_1() {
    // S10 rotated's XMP with a `tiff:Orientation` of 6, as exiftool writes it.
    let s10 = jpeg_with_xmp(S10_ROTATED, |x| {
        x.set_property(xmp::TIFF, "Orientation", "6")
    });
    let source = Xmp::parse(&s10.blob("xmp-data").unwrap()).unwrap();
    assert_eq!(
        source.get_property(xmp::TIFF, "Orientation").as_deref(),
        Some("6")
    );
    for format in FORMATS {
        for preset in [Metadata::KeepAll, Metadata::KeepAllButGps] {
            let back = s10.result(&out(format, preset, SMALL));
            let what = format!("S10 rotated with XMP orientation as {format} with {preset:?}");
            let x = back.xmp().unwrap_or_else(|| panic!("{what}: no XMP"));
            assert_eq!(
                x.get_property(xmp::TIFF, "Orientation").as_deref(),
                Some("1"),
                "{what}: tiff:Orientation"
            );
            assert!(
                x.get_property(GCAMERA, "shot_log_data").is_some(),
                "{what}: its other properties"
            );
        }
    }
    // Only if present: a packet without it doesn't get one.
    let plain = Loaded::open(S10_ROTATED);
    assert!(
        Xmp::parse(&plain.blob("xmp-data").unwrap())
            .unwrap()
            .get_property(xmp::TIFF, "Orientation")
            .is_none()
    );
    for format in FORMATS {
        let back = plain.result(&out(format, Metadata::KeepAll, SMALL));
        let x = back.xmp().expect("S10 rotated keeps its XMP");
        assert!(
            x.get_property(xmp::TIFF, "Orientation").is_none(),
            "{format}: tiff:Orientation is added"
        );
    }
}

#[test]
fn ac_meta_005_3_a_fit_applies_to_the_upright_size() {
    let s10 = Loaded::open(S10_ROTATED);
    for format in FORMATS {
        let o = out(
            format,
            Metadata::KeepAll,
            Fit::Box {
                width: Some(1000),
                height: Some(1000),
            },
        );
        let (bytes, _, size) = s10.encode(&o);
        assert_eq!(size, (1000, 753), "{format}: the planned size");
        let back = Back::new(bytes, format);
        assert_eq!(
            (back.image.get_width(), back.image.get_height()),
            (1000, 753),
            "{format}: the result's size"
        );
    }
}

// ---------------------------------------------------------------- REQ-META-006

/// A source written to a file by the test.
fn fixture(bytes: &[u8], name: &str) -> (Source, tempfile::TempDir) {
    let dir = temp();
    let path = dir.path().join(name);
    std::fs::write(&path, bytes).expect("the fixture is written");
    (Source::open(&path).expect("the fixture opens"), dir)
}

/// A tiny RGB PNG with a `pHYs` chunk of `unit` (none when `dims` is `None`).
fn png_with_phys(dims: Option<(u32, png::Unit)>) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 2, 2);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_pixel_dims(dims.map(|(ppu, unit)| png::PixelDimensions {
        xppu: ppu,
        yppu: ppu,
        unit,
    }));
    let mut writer = encoder.write_header().expect("the header is written");
    writer
        .write_image_data(&[128; 12])
        .expect("the pixels are written");
    writer.finish().expect("the PNG is finished");
    bytes
}

/// A JPEG with a JFIF header of `unit` and `density` (libvips writes none,
/// LV-22), and no EXIF.
fn jpeg_with_jfif(unit: u8, density: u16) -> Vec<u8> {
    let s6 = open(S6);
    let small = s6.image.extract_area(0, 0, 16, 16).unwrap();
    let jpeg = small
        .jpegsave_buffer_with_opts(VOption::new().set("keep", 0))
        .expect("the JPEG is saved");
    assert_eq!(&jpeg[2..4], &[0xFF, 0xDB], "libvips writes no APP0");
    let mut app0 = vec![0xFF, 0xE0, 0x00, 0x10];
    app0.extend(b"JFIF\0");
    app0.extend([1, 1, unit]);
    app0.extend(density.to_be_bytes());
    app0.extend(density.to_be_bytes());
    app0.extend([0, 0]);
    [&jpeg[..2], &app0, &jpeg[2..]].concat()
}

/// S6's pixels saved by libvips with an EXIF resolution of 300 DPI, as
/// `format`: the other loaders' view of the same.
fn with_exif_300(format: Format) -> Vec<u8> {
    let s6 = open(S6);
    let r = 300.0 / 25.4;
    let image = s6
        .image
        .extract_area(0, 0, 32, 32)
        .unwrap()
        .copy_with_opts(VOption::new().set("xres", r).set("yres", r))
        .unwrap();
    let o = VOption::new().set("keep", ForeignKeep::Exif as i32);
    match format {
        Format::Webp => image.webpsave_buffer_with_opts(o),
        Format::JpegXl => image.jxlsave_buffer_with_opts(o),
        Format::Avif => image.heifsave_buffer_with_opts(
            o.set("compression", ForeignHeifCompression::Av1 as i32)
                .set("encoder", ForeignHeifEncoder::Aom as i32),
        ),
        _ => panic!("not a format for this fixture"),
    }
    .expect("the fixture is saved")
}

#[test]
fn req_meta_006_the_source_dpi_is_read_from_each_format() {
    let near = |source: &Source, want: Option<f64>, what: &str| {
        let got = dpi::of_source(source);
        match (got, want) {
            (Some(g), Some(w)) => assert!((g - w).abs() < 0.1, "{what}: {g} DPI, not {w}"),
            (g, w) => assert_eq!(g, w, "{what}"),
        }
    };
    // The samples: JPEG EXIF, PNG `pHYs` (2834 pixels per metre), PNG
    // without one, AVIF with EXIF but no resolution (libvips reads 1 pixel
    // per mm for it: never a DPI).
    near(&open(S6), Some(240.0), "S6, a JPEG with EXIF");
    near(&open(S10), Some(72.0), "S10, a JPEG with EXIF");
    near(&open(S7), Some(71.98), "S7, a PNG with pHYs");
    near(&open(S14), None, "S14, a PNG without pHYs");
    near(&open(S3), None, "S3, an AVIF without a resolution");

    // PNG `pHYs`: only with the metre as its unit.
    let png = |dims| fixture(&png_with_phys(dims), "phys.png");
    near(
        &png(Some((11811, png::Unit::Meter))).0,
        Some(300.0),
        "pHYs in metres",
    );
    near(
        &png(Some((2835, png::Unit::Unspecified))).0,
        None,
        "pHYs without a unit",
    );
    near(&png(None).0, None, "no pHYs");

    // JPEG: JFIF density, when it has a unit (1 = inch, 2 = cm).
    let jfif = |unit, density| fixture(&jpeg_with_jfif(unit, density), "jfif.jpg");
    near(&jfif(1, 150).0, Some(150.0), "JFIF in inches");
    near(&jfif(2, 118).0, Some(299.72), "JFIF in cm");
    near(&jfif(0, 1).0, None, "JFIF without a unit");

    // The EXIF resolution of WebP, AVIF and JPEG XL (LV-22).
    for format in [Format::Webp, Format::Avif, Format::JpegXl] {
        let (source, _dir) = fixture(
            &with_exif_300(format),
            &format!("exif.{}", format.extension()),
        );
        near(
            &source,
            Some(300.0),
            &format!("a {format} with an EXIF resolution"),
        );
    }
}

#[test]
fn ac_meta_006_1_an_empty_dpi_keeps_the_sources() {
    let s6 = Loaded::open(S6);
    for format in FORMATS {
        for preset in PRESETS {
            let back = s6.result(&out(format, preset, SMALL));
            assert_dpi(&format!("S6 as {format} with {preset:?}"), &back, 240.0);
        }
    }
}

#[test]
fn ac_meta_006_2_dpi_300_is_in_every_result_and_changes_no_pixels() {
    let s6 = Loaded::open(S6);
    for format in FORMATS {
        for preset in PRESETS {
            let what = format!("S6 as {format} with {preset:?} and DPI 300");
            let mut o = out(format, preset, SMALL);
            o.dpi = Some(300);
            let at_300 = s6.result(&o);
            assert_dpi(&what, &at_300, 300.0);
            if format == Format::Png {
                // 300 DPI is 11811 pixels per metre, rounded.
                assert_eq!(phys(&at_300.bytes), Some((11811, 11811, 1)), "{what}: pHYs");
            }
            o.dpi = Some(72);
            let at_72 = s6.result(&o);
            assert_dpi(&format!("{what} (72)"), &at_72, 72.0);
            assert!(
                at_300.image.write_to_memory() == at_72.image.write_to_memory(),
                "{what}: the pixels depend on the DPI"
            );
        }
    }
}

#[test]
fn ac_meta_006_3_no_dpi_gives_72_in_a_png_and_no_exif_resolution_elsewhere() {
    for file in [S14, S3] {
        let s = Loaded::open(file);
        assert_eq!(dpi::of_source(&s.source), None, "{file} has no DPI");
        for format in FORMATS {
            for preset in PRESETS {
                let back = s.result(&out(format, preset, SMALL));
                let what = format!("{file} as {format} with {preset:?}");
                if format == Format::Png {
                    // Not libvips' default of 25.4 DPI.
                    assert_dpi(&what, &back, 72.0);
                } else if file == S3 && preset != Metadata::RemoveAll {
                    // The result keeps S3's EXIF, and libvips always writes
                    // its resolution: 72 DPI (owner decision, 2026-12-16).
                    assert!(back.exif().is_some(), "{what}: no EXIF");
                    assert_dpi(&what, &back, 72.0);
                } else {
                    // No EXIF, so no EXIF resolution.
                    assert!(back.exif().is_none(), "{what}: has EXIF");
                    assert_no_exif_resolution(&what, &back);
                }
            }
        }
    }
}

#[test]
fn ac_meta_006_4_the_core_reads_the_dpi_it_wrote_in_webp_and_avif() {
    let s6 = Loaded::open(S6);
    let dir = temp();
    for format in [Format::Webp, Format::Avif] {
        let mut o = out(format, Metadata::RemoveAll, SMALL);
        o.dpi = Some(300);
        let back = s6.result(&o);
        let path = written(&back, &dir, &format!("dpi.{}", format.extension()));
        let source = Source::open(&path).expect("the result opens as a source");
        assert_eq!(dpi::of_source(&source), Some(300.0), "{format}");
    }
}

#[test]
fn ac_meta_006_5_a_dpi_out_of_range_is_an_error_that_names_the_setting() {
    for bad in [0, 10_000] {
        let mut o = out(Format::Jpeg, Metadata::KeepAll, SMALL);
        o.dpi = Some(bad);
        for message in [
            o.validate().expect_err("validate").to_string(),
            process::encode_result(&open(S14), &open(S14).decode().unwrap(), &o)
                .expect_err("encode")
                .to_string(),
        ] {
            assert!(message.contains("dpi"), "DPI {bad}: {message}");
            assert!(message.contains("1–9999"), "DPI {bad}: {message}");
        }
    }
    for fine in [1, 9999] {
        let mut o = out(Format::Jpeg, Metadata::KeepAll, SMALL);
        o.dpi = Some(fine);
        assert!(o.validate().is_ok(), "DPI {fine}");
    }
}

// ---------------------------------------------------------------- REQ-META-008

/// The segments (marker, payload) of each JPEG in `bytes`, up to its scan: a
/// gain map JPEG has two, the base image and the gain map image.
type Segment = (u8, Vec<u8>);

fn jpeg_images(bytes: &[u8]) -> Vec<Vec<Segment>> {
    let mut images = Vec::new();
    let mut at = 0;
    while bytes.get(at..at + 2) == Some(&[0xFF, 0xD8]) {
        let mut segments = Vec::new();
        at += 2;
        loop {
            let marker = bytes[at + 1];
            let len = usize::from(u16::from_be_bytes([bytes[at + 2], bytes[at + 3]]));
            segments.push((marker, bytes[at + 4..at + 2 + len].to_vec()));
            at += 2 + len;
            if marker == 0xDA {
                break;
            }
        }
        // The scan's entropy data has no 0xFF but stuffed (0xFF 0x00) or
        // restart markers: the first 0xFF 0xD9 is the end of the image.
        while bytes[at..at + 2] != [0xFF, 0xD9] {
            at += 1;
        }
        at += 2;
        images.push(segments);
    }
    images
}

fn is_xmp_segment(segment: &Segment) -> bool {
    segment.0 == 0xE1 && segment.1.starts_with(b"http://ns.adobe.com/xap/1.0/\0")
}

/// The result is one gain map JPEG, with exactly `xmp` XMP segments: in its
/// base image, before the MPF segment (so that the gain map's offset holds),
/// and none in the gain map image.
fn assert_xmp_segments(what: &str, bytes: &[u8], xmp: usize) {
    let images = jpeg_images(bytes);
    assert_eq!(images.len(), 2, "{what}: a base image and a gain map image");
    let count = |image: &Vec<Segment>| image.iter().filter(|s| is_xmp_segment(s)).count();
    assert_eq!(
        count(&images[0]),
        xmp,
        "{what}: XMP segments in the base image"
    );
    assert_eq!(count(&images[1]), 0, "{what}: XMP in the gain map image");
    if xmp > 0 {
        let xmp_at = images[0].iter().position(is_xmp_segment).unwrap();
        let mpf_at = images[0]
            .iter()
            .position(|s| s.0 == 0xE2 && s.1.starts_with(b"MPF\0"))
            .expect("an MPF segment");
        assert!(xmp_at < mpf_at, "{what}: the XMP segment is after MPF");
    }
}

/// The result loads with its gain map, as large as the image.
fn assert_loads_with_gain_map(what: &str, bytes: &[u8], size: (u32, u32)) {
    let image = VipsImage::uhdrload_buffer(bytes)
        .unwrap_or_else(|e| panic!("{what}: doesn't load as a gain map JPEG: {e}"));
    assert_eq!(
        (image.get_width() as u32, image.get_height() as u32),
        size,
        "{what}: its size"
    );
    let map = image
        .get_gainmap()
        .unwrap_or_else(|| panic!("{what}: no gain map"));
    assert_eq!(
        (map.get_width(), map.get_height()),
        (image.get_width(), image.get_height()),
        "{what}: gain map size"
    );
}

fn no_hdrgm(what: &str, x: &Xmp) {
    let text = String::from_utf8_lossy(&x.serialise()).into_owned();
    assert!(
        !text.contains(xmp::HDRGM) && !text.contains("hdrgm:"),
        "{what}: has hdrgm properties"
    );
}

/// A gain map JPEG source's XMP, read from its file with `jpegload`.
fn file_xmp(source: &Source) -> Xmp {
    let image = VipsImage::jpegload(source.path.to_str().unwrap()).expect("the file loads");
    Xmp::parse(&vips::blob(&image, "xmp-data").expect("the file has XMP")).expect("it parses")
}

#[test]
fn ac_meta_008_1_s5_as_a_gain_map_jpeg_has_one_xmp_packet_with_its_document_id() {
    let s5 = Loaded::open(S5);
    assert!(s5.source.encoding.gain_map, "S5 is a gain map JPEG");
    let source = file_xmp(&s5.source);
    let id = source.get_property(xmp::XMP_MM, "DocumentID");
    assert!(id.is_some(), "S5's XMP has a DocumentID");
    assert!(
        String::from_utf8_lossy(&source.serialise()).contains(xmp::HDRGM),
        "S5's own XMP has hdrgm properties, which the result doesn't"
    );
    let (bytes, resolved, size) = s5.encode(&out(Format::Jpeg, Metadata::KeepAll, SMALL));
    assert!(resolved.gain_map, "the result is a gain map JPEG");
    assert_xmp_segments("S5 as a gain map JPEG", &bytes, 1);
    let back = Back::new(bytes.clone(), Format::Jpeg);
    let x = back.xmp().expect("the result has XMP");
    assert_eq!(x.get_property(xmp::XMP_MM, "DocumentID"), id);
    no_hdrgm("S5 as a gain map JPEG", &x);
    assert_loads_with_gain_map("S5 as a gain map JPEG", &bytes, size);
}

#[test]
fn ac_meta_008_2_s5_as_avif_keeps_its_document_id() {
    let s5 = Loaded::open(S5);
    assert!(
        !vips::has(&s5.source.image, "xmp-data"),
        "`uhdrload` drops S5's XMP (LV-9)"
    );
    let id = file_xmp(&s5.source).get_property(xmp::XMP_MM, "DocumentID");
    assert!(id.is_some(), "S5's file has a DocumentID");
    let back = s5.result(&out(Format::Avif, Metadata::KeepAll, SMALL));
    let x = back.xmp().expect("S5 as AVIF has XMP");
    assert_eq!(x.get_property(xmp::XMP_MM, "DocumentID"), id);
    no_hdrgm("S5 as AVIF", &x);
}

#[test]
fn ac_meta_008_2_s5_as_an_sdr_result_without_the_rendition_keeps_its_document_id() {
    // A copy under a new name, so that libvips' cache holds no earlier decode,
    // and the first result is made from the base image (`hdr = sdr`), not the
    // HDR rendition: nothing has loaded the file's XMP by the time the result
    // is made unless the core reads it itself.
    let bytes = std::fs::read(sample(S5)).expect("S5 is read");
    let (source, _dir) = fixture(&bytes, "s5-copy.jpg");
    let id = file_xmp(&source).get_property(xmp::XMP_MM, "DocumentID");
    assert!(id.is_some(), "S5's file has a DocumentID");
    let s5 = Loaded::new(source, Some(_dir));
    assert!(
        !vips::has(&s5.source.image, "xmp-data"),
        "no XMP yet (LV-9)"
    );
    for format in [Format::Png, Format::Avif] {
        let mut o = out(format, Metadata::KeepAll, SMALL);
        o.hdr = Some(HdrHandling::Sdr);
        let back = s5.result(&o);
        let x = back
            .xmp()
            .unwrap_or_else(|| panic!("S5 as an SDR {format}: no XMP"));
        assert_eq!(x.get_property(xmp::XMP_MM, "DocumentID"), id, "{format}");
        no_hdrgm(&format!("S5 as an SDR {format}"), &x);
    }
}

#[test]
fn ac_meta_008_3_s7_as_a_gain_map_jpeg_has_its_creator_tool_or_no_xmp() {
    let s7 = Loaded::open(S7);
    let tool = Xmp::parse(&s7.blob("xmp-data").unwrap())
        .unwrap()
        .get_property(xmp::XMP, "CreatorTool");
    assert_eq!(tool.as_deref(), Some("HDRFrame"), "S7's creator tool");

    let (bytes, resolved, size) = s7.encode(&out(Format::Jpeg, Metadata::KeepAll, SMALL));
    assert!(resolved.gain_map, "the result is a gain map JPEG");
    assert_xmp_segments("S7 with Keep all", &bytes, 1);
    let x = Back::new(bytes.clone(), Format::Jpeg).xmp().expect("XMP");
    assert_eq!(x.get_property(xmp::XMP, "CreatorTool"), tool);
    no_hdrgm("S7 with Keep all", &x);
    assert_loads_with_gain_map("S7 with Keep all", &bytes, size);

    let (bytes, _, size) = s7.encode(&out(Format::Jpeg, Metadata::RemoveAll, SMALL));
    assert_xmp_segments("S7 with Remove all", &bytes, 0);
    assert_loads_with_gain_map("S7 with Remove all", &bytes, size);
}

#[test]
fn ac_meta_008_5_xmp_over_64_kb_is_dropped_from_jpegs_and_kept_whole_in_a_png() {
    // S7 with a property that makes its cleaned XMP larger than one JPEG
    // segment holds, saved as a PNG (which has no such limit).
    let s7 = open(S7);
    let mut packet = Xmp::parse(&vips::blob(&s7.image, "xmp-data").unwrap()).unwrap();
    let label = "x".repeat(70_000);
    packet.set_property(xmp::XMP, "Label", &label);
    let big = packet.serialise();
    assert!(big.len() > 65504, "the packet is over the limit");
    let mut image = s7.image.copy().unwrap();
    image.set_blob_copy("xmp-data", &big).unwrap();
    let dir = temp();
    let path = dir.path().join("s7-big-xmp.png");
    image
        .pngsave_with_opts(
            path.to_str().unwrap(),
            VOption::new().set("keep", ForeignKeep::All as i32),
        )
        .expect("the fixture is saved");
    let s = Loaded::new(Source::open(&path).expect("the fixture opens"), Some(dir));

    // The check's Metadata evaluation accepts both JPEGs (REQ-CLI-005).
    let check_dir = temp();
    let mut sdr_output = out(Format::Jpeg, Metadata::KeepAll, SMALL);
    sdr_output.hdr = Some(HdrHandling::Sdr);
    for output in [out(Format::Jpeg, Metadata::KeepAll, SMALL), sdr_output] {
        let (bytes, resolved, _) = s.encode(&output);
        let path = check_dir.path().join(format!("{}.jpg", resolved.gain_map));
        std::fs::write(&path, &bytes).unwrap();
        let found = check::metadata::check(&path, &s.source, &output, &resolved);
        assert!(
            found.problems.is_empty(),
            "the check, gain map {}: {:?}",
            resolved.gain_map,
            found.problems
        );
    }

    // A gain map JPEG: no XMP, its other metadata, and its gain map.
    let (bytes, resolved, size) = s.encode(&out(Format::Jpeg, Metadata::KeepAll, SMALL));
    assert!(resolved.gain_map, "the result is a gain map JPEG");
    assert_xmp_segments("the gain map JPEG", &bytes, 0);
    assert_loads_with_gain_map("the gain map JPEG", &bytes, size);
    let back = Back::new(bytes, Format::Jpeg);
    assert!(
        back.exif().is_some(),
        "the gain map JPEG keeps its EXIF (DPI)"
    );
    assert!(
        back.colour().0.is_some(),
        "the gain map JPEG keeps its ICC profile"
    );

    // An SDR JPEG: the same.
    let mut sdr = out(Format::Jpeg, Metadata::KeepAll, SMALL);
    sdr.hdr = Some(HdrHandling::Sdr);
    let (bytes, resolved, _) = s.encode(&sdr);
    assert!(!resolved.gain_map, "the result is an SDR JPEG");
    let back = Back::new(bytes, Format::Jpeg);
    assert!(back.xmp().is_none(), "the SDR JPEG has no XMP");
    assert!(back.exif().is_some(), "the SDR JPEG keeps its EXIF (DPI)");
    assert!(
        back.colour().0.is_some(),
        "the SDR JPEG keeps its ICC profile"
    );

    // A PNG keeps the whole packet.
    let back = s.result(&out(Format::Png, Metadata::KeepAll, SMALL));
    let x = back.xmp().expect("the PNG has XMP");
    assert_eq!(
        x.get_property(xmp::XMP, "Label").as_deref(),
        Some(label.as_str())
    );
}

/// The MP entries of a JPEG as (size, offset), and where its MPF header
/// starts (the offsets count from it).
fn mpf_entries(jpeg: &[u8]) -> (usize, Vec<(u32, u32)>) {
    let mut at = 2;
    loop {
        assert!(jpeg[at] == 0xFF && jpeg[at + 1] != 0xDA, "no MPF segment");
        let len = usize::from(u16::from_be_bytes([jpeg[at + 2], jpeg[at + 3]]));
        if jpeg[at + 1] == 0xE2 && jpeg[at + 4..].starts_with(b"MPF\0") {
            let header = at + 8;
            let t = &jpeg[header..];
            let big = t.starts_with(b"MM");
            let u16r = |o: usize| {
                let b = [t[o], t[o + 1]];
                if big {
                    u16::from_be_bytes(b)
                } else {
                    u16::from_le_bytes(b)
                }
            };
            let u32r = |o: usize| {
                let b = [t[o], t[o + 1], t[o + 2], t[o + 3]];
                if big {
                    u32::from_be_bytes(b)
                } else {
                    u32::from_le_bytes(b)
                }
            };
            let ifd = u32r(4) as usize;
            for i in 0..usize::from(u16r(ifd)) {
                let e = ifd + 2 + 12 * i;
                if u16r(e) == 0xB002 {
                    let data = u32r(e + 8) as usize;
                    return (
                        header,
                        (0..u32r(e + 4) as usize / 16)
                            .map(|k| (u32r(data + 16 * k + 4), u32r(data + 16 * k + 8)))
                            .collect(),
                    );
                }
            }
            panic!("no MP entries");
        }
        at += 2 + len;
    }
}

#[test]
fn ac_meta_008_6_the_mpf_data_matches_the_file() {
    for file in [S5, S7] {
        let s = Loaded::open(file);
        for preset in [Metadata::KeepAll, Metadata::RemoveAll] {
            let (bytes, resolved, _) = s.encode(&out(Format::Jpeg, preset, SMALL));
            let what = format!("{file} with {preset:?}");
            assert!(resolved.gain_map, "{what}");
            let (header, entries) = mpf_entries(&bytes);
            // The gain map image starts at the last EOI-SOI boundary.
            let gain_map_at = bytes
                .windows(4)
                .rposition(|w| w == [0xFF, 0xD9, 0xFF, 0xD8])
                .expect("the gain map")
                + 2;
            assert_eq!(
                entries[0].0 as usize, gain_map_at,
                "{what}: the base image's size"
            );
            assert_eq!(
                entries[1].1 as usize,
                gain_map_at - header,
                "{what}: the gain map's offset"
            );
            assert_eq!(
                entries[1].0 as usize,
                bytes.len() - gain_map_at,
                "{what}: the gain map's size"
            );
        }
    }
}

/// IPTC Extension locations with GPS inside them (AC-META-003.3).
const LOCATIONS: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:Iptc4xmpExt="http://iptc.org/std/Iptc4xmpExt/2008-02-29/" xmlns:exif="http://ns.adobe.com/exif/1.0/"><Iptc4xmpExt:LocationShown><rdf:Bag><rdf:li rdf:parseType="Resource"><Iptc4xmpExt:City>Lisbon</Iptc4xmpExt:City><exif:GPSLatitude>38,42.0N</exif:GPSLatitude><exif:GPSLongitude>9,8.0W</exif:GPSLongitude></rdf:li></rdf:Bag></Iptc4xmpExt:LocationShown></rdf:Description></rdf:RDF></x:xmpmeta>"#;

const IPTC_EXT: &str = "http://iptc.org/std/Iptc4xmpExt/2008-02-29/";

#[test]
fn ac_meta_003_3_keep_all_but_gps_removes_gps_nested_in_locations() {
    let s = s10_with_xmp(|x| x.merge(&Xmp::parse(LOCATIONS.as_bytes()).unwrap()));
    let source = Xmp::parse(&s.blob("xmp-data").unwrap()).unwrap();
    assert!(
        source.has_properties(xmp::EXIF, "GPS"),
        "the fixture has nested GPS"
    );
    for format in FORMATS {
        let back = s.result(&out(format, Metadata::KeepAllButGps, SMALL));
        let what = back.what("S10 with locations");
        let x = back.xmp().unwrap_or_else(|| panic!("{what}: no XMP"));
        assert!(!x.has_properties(xmp::EXIF, "GPS"), "{what}: GPS in XMP");
        assert!(x.has_properties(IPTC_EXT, "City"), "{what}: the city");
        let text = String::from_utf8_lossy(&x.serialise()).into_owned();
        assert!(!text.contains("38,42"), "{what}: {text}");
        // Keep all keeps them.
        let kept = s.result(&out(format, Metadata::KeepAll, SMALL));
        assert!(
            kept.xmp()
                .is_some_and(|x| x.has_properties(xmp::EXIF, "GPS")),
            "{what}: Keep all keeps the nested GPS"
        );
    }
}

/// The size and resolution properties of XMP that describe the source
/// (REQ-META-007).
const STALE_SIZE: [(&str, &str); 7] = [
    (xmp::TIFF, "ImageWidth"),
    (xmp::TIFF, "ImageLength"),
    (xmp::TIFF, "XResolution"),
    (xmp::TIFF, "YResolution"),
    (xmp::TIFF, "ResolutionUnit"),
    (xmp::EXIF, "PixelXDimension"),
    (xmp::EXIF, "PixelYDimension"),
];

#[test]
fn ac_meta_007_5_xmp_loses_the_sources_size_and_resolution() {
    let s = s10_with_xmp(|x| {
        for (ns, name) in STALE_SIZE {
            x.set_property(ns, name, "4080");
        }
        x.set_property(xmp::XMP, "CreatorTool", "a test");
    });
    for format in FORMATS {
        let back = s.result(&out(format, Metadata::KeepAll, SMALL));
        let what = back.what("S10 with size and resolution in XMP");
        let x = back.xmp().unwrap_or_else(|| panic!("{what}: no XMP"));
        for (ns, name) in STALE_SIZE {
            assert!(x.get_property(ns, name).is_none(), "{what}: {name}");
        }
        assert_eq!(
            x.get_property(xmp::XMP, "CreatorTool").as_deref(),
            Some("a test"),
            "{what}: its other properties"
        );
    }
}

#[test]
fn req_meta_008_only_a_gain_map_jpeg_source_has_its_xmp_read_from_the_file() {
    // A source with a gain map from another loader (as libvips can attach to
    // AVIF or JPEG XL) keeps the XMP its loader read: the core reads the
    // file itself only for `uhdrload`'s JPEGs (LV-9).
    let mut s3 = open(S3);
    s3.encoding.gain_map = true;
    let output = out(Format::Png, Metadata::KeepAll, SMALL);
    let resolved = light_accretor::encode::resolve(&output, &s3.encoding).unwrap();
    let meta = light_accretor::metadata::for_result(&s3, &output, &resolved, (400, 300)).unwrap();
    let mut image = s3.image.copy().unwrap();
    meta.apply(&mut image).unwrap();
    let x = Xmp::parse(&vips::blob(&image, "xmp-data").expect("the XMP is kept")).unwrap();
    assert_eq!(
        x.get_property(xmp::XMP_MM, "DocumentID").as_deref(),
        Some("xmp.did:27c943aa-634d-e146-a4f1-913af1e133ea")
    );
}

#[test]
fn ac_meta_008_4_the_xmp_is_written_by_the_core_as_the_only_segment_before_mpf() {
    // On libultrahdr 2.0.2 the file has no XMP of its own (LV-21), on 1.4.0 it
    // keeps an attached one: either way the result has exactly one XMP
    // segment, with the kept properties alone, from a gain map JPEG source
    // (resized together with its gain map) and from an HDR source.
    for (file, property) in [
        (S5, (xmp::XMP_MM, "DocumentID")),
        (S7, (xmp::XMP, "CreatorTool")),
    ] {
        let s = Loaded::open(file);
        for preset in [Metadata::KeepAll, Metadata::KeepAllButGps] {
            let (bytes, resolved, size) = s.encode(&out(Format::Jpeg, preset, SMALL));
            let what = format!("{file} with {preset:?}");
            assert!(resolved.gain_map, "{what}");
            assert_xmp_segments(&what, &bytes, 1);
            let x = Back::new(bytes.clone(), Format::Jpeg).xmp().expect("XMP");
            assert!(x.get_property(property.0, property.1).is_some(), "{what}");
            assert_loads_with_gain_map(&what, &bytes, size);
        }
    }
}
