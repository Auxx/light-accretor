//! AC-META-001.x to 008.x: the metadata a result carries (REQ-META).
//! Tests are named after the acceptance criteria they prove.
//!
//! What other tasks of part 3 add:
//! - Task 4: DPI and the EXIF with only the resolution (AC-META-002.3,
//!   004.2, REQ-META-006), orientation (REQ-META-005). Until then **Remove
//!   all** results are tested for what they must not carry, not for "no EXIF
//!   at all" (except AC-META-004.3, whose sources have no DPI).
//! - Task 5: XMP read from gain map JPEG sources and written into gain map
//!   JPEG results (REQ-META-008). Until then a gain map JPEG result's XMP is
//!   not tested.

mod common;

use std::collections::BTreeSet;

use common::*;
use light_accretor::colour::icc::{self, Standard};
use light_accretor::metadata::app13;
use light_accretor::metadata::exif::Exif;
use light_accretor::metadata::xmp::{self, Xmp};
use light_accretor::process::{self, SourceCache};
use light_accretor::settings::{Fit, Format, HdrHandling, Metadata, Output, PrimariesSetting};
use light_accretor::source::{Source, Working};
use light_accretor::vips;
use rs_vips::VipsImage;
use rs_vips::enums::ForeignKeep;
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

    /// One result, loaded back with libvips.
    fn result(&self, output: &Output) -> Back {
        let (bytes, _, _) =
            process::encode_result_cached(&self.source, &self.working, output, &self.cache)
                .unwrap_or_else(|e| {
                    panic!("{} → {}: {e}", self.source.path.display(), output.name)
                });
        Back::new(bytes, output.format)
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
    let s10 = open(S10);
    let mut packet = Xmp::parse(&vips::blob(&s10.image, "xmp-data").expect("S10 has XMP"))
        .expect("S10's XMP parses");
    change(&mut packet);
    let mut image = s10.image.copy().unwrap();
    image
        .set_blob_copy("xmp-data", &packet.serialise())
        .unwrap();
    saved_source(&image, "s10-xmp.jpg")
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
        let blob = vips::blob(&self.image, "xmp-data")?;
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
    /// Its JPEG result is a gain map JPEG (XMP: Task 5).
    gain_map_jpeg: bool,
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
            gain_map_jpeg: false,
        },
        Sample {
            name: "S6 with IPTC",
            loaded: s6_with_iptc(),
            exif_field: Some("exif-ifd2-ExifVersion"),
            gps: false,
            xmp_property: Some((xmp::XMP_MM, "DocumentID")),
            iptc: true,
            gain_map_jpeg: false,
        },
        Sample {
            name: "S7",
            loaded: Loaded::open(S7),
            exif_field: None,
            gps: false,
            xmp_property: Some((xmp::XMP, "CreatorTool")),
            iptc: false,
            gain_map_jpeg: true,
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
                if let Some(field) = s.exif_field {
                    if keeps {
                        assert_eq!(
                            back.exif_value(field),
                            s.loaded.field(field).map(|v| value_of(&v)),
                            "{what}: {field}"
                        );
                    } else {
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
                let xmp_checked = !(s.gain_map_jpeg && format == Format::Jpeg);
                if xmp_checked {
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
        // (EXIF with only the resolution: Task 4.)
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
    // S8 as PNG and AVIF (its XMP is read from the file with `jpegload`,
    // which Task 5 does; until then it has none to remove).
    let s8 = Loaded::open(S8);
    for format in [Format::Png, Format::Avif] {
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
