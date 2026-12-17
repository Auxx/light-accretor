//! The check's Metadata section (REQ-CLI-005): what a result carries, read
//! back from the file and compared with what REQ-META says its preset and
//! format give. Nothing in it is for the eye; the checks are automated.

use std::path::Path;

use rs_vips::VipsImage;

use crate::encode::Resolved;
use crate::metadata::exif::Exif;
use crate::metadata::xmp::{self, Xmp};
use crate::metadata::{SOURCE_SIZE_XMP, app13, dpi, jpeg};
use crate::settings::{Format, Metadata, Output};
use crate::source::Source;
use crate::vips;

/// What a Metadata row's result carries, and what is wrong with it.
#[derive(Clone, Debug, Default)]
pub struct Found {
    /// The kinds found, for the report: "EXIF (no GPS), XMP, ICC, 240 DPI,
    /// orientation 1".
    pub summary: String,
    /// One entry per failed point, starting with "metadata: " and naming the
    /// kind.
    pub problems: Vec<String>,
}

/// The preset's name, as in a profile.
pub fn preset_name(preset: Metadata) -> &'static str {
    match preset {
        Metadata::KeepAll => "keep-all",
        Metadata::KeepAllButGps => "keep-all-but-gps",
        Metadata::RemoveAll => "remove-all",
    }
}

/// `XResolution`, `YResolution`, `ResolutionUnit` and `Orientation`: what a
/// result that keeps no EXIF but has a DPI carries (REQ-META-004).
const RESOLUTION_TAGS: [u16; 4] = [0x0112, 0x011A, 0x011B, 0x0128];

/// The technical tags libvips' EXIF writer always adds, which Remove all
/// allows (REQ-META-004): `YCbCrPositioning`, `ExifVersion`,
/// `ComponentsConfiguration`, `FlashpixVersion`, `ColorSpace`,
/// `PixelXDimension` and `PixelYDimension`.
const TECHNICAL_TAGS: [u16; 7] = [0x0213, 0x9000, 0x9101, 0xA000, 0xA001, 0xA002, 0xA003];

/// The Photoshop resource of the IPTC-NAA record: the only one a result keeps
/// (REQ-META-002).
const IPTC_NAA: u16 = 0x0404;

/// The PNG chunk that holds XMP.
const PNG_XMP: &[u8] = b"XML:com.adobe.xmp\0";

/// Reads the result at `path` back and checks its metadata against REQ-META
/// for `output` (preset, DPI) made from `source`.
pub fn check(path: &Path, source: &Source, output: &Output, resolved: &Resolved) -> Found {
    let mut found = Found::default();
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            found
                .problems
                .push(format!("metadata: {}: {e}", path.display()));
            return found;
        }
    };
    let image = match VipsImage::new_from_buffer(&bytes, "") {
        Ok(i) => i,
        Err(e) => {
            found
                .problems
                .push(format!("metadata: the result doesn't load: {e}"));
            return found;
        }
    };
    let mut c = Checker {
        what: format!("{} result", preset_name(output.metadata)),
        problems: Vec::new(),
    };
    let summary = c.run(&bytes, &image, path, source, output, resolved);
    found.summary = summary;
    found.problems = c.problems;
    found
}

struct Checker {
    /// "keep-all result", for the messages.
    what: String,
    problems: Vec<String>,
}

impl Checker {
    fn problem(&mut self, message: String) {
        self.problems.push(format!("metadata: {message}"));
    }

    fn run(
        &mut self,
        bytes: &[u8],
        image: &VipsImage,
        path: &Path,
        source: &Source,
        output: &Output,
        resolved: &Resolved,
    ) -> String {
        let preset = output.metadata;
        let remove = preset == Metadata::RemoveAll;
        let format = resolved.format;
        let png = format == Format::Png;
        let what = self.what.clone();

        // ---- what the source gives (REQ-META-001, the table)
        let source_exif_blob = vips::blob(&source.image, "exif-data");
        let source_gps = source_exif_blob
            .as_deref()
            .and_then(|b| Exif::parse(b).ok())
            .is_some_and(|e| e.has_gps())
            || vips::fields(&source.image)
                .iter()
                .any(|f| f.starts_with("exif-ifd3-"));
        let kept_exif = !remove && source_exif_blob.is_some();
        let want_gps = preset == Metadata::KeepAll && source_gps;
        let want_xmp = !remove && cleaned_source_xmp(source, preset, format);
        let source_iptc = vips::blob(&source.image, "iptc-data").and_then(|b| app13::iptc_only(&b));
        let want_iptc = format == Format::Jpeg && !remove && source_iptc.is_some();
        // REQ-META-006: the output's DPI, else the source's; a PNG, and a
        // result that keeps EXIF, say 72 when there is none.
        let want_dpi = output
            .dpi
            .map(f64::from)
            .or_else(|| dpi::of_source(source))
            .or((png || kept_exif).then_some(72.0));

        // ---- EXIF and GPS
        let exif = match vips::blob(image, "exif-data") {
            Some(blob) => match Exif::parse(&blob) {
                Ok(e) => Some(e),
                Err(e) => {
                    self.problem(format!("EXIF can't be read: {e}"));
                    None
                }
            },
            None => None,
        };
        let writes_exif = !png && want_dpi.is_some();
        match &exif {
            Some(_) if kept_exif => {}
            Some(e) if writes_exif => {
                // Remove all, or a source with no EXIF: the resolution, the
                // orientation and libvips' technical tags only.
                let tags = e.tags();
                for tag in RESOLUTION_TAGS {
                    if !tags.contains(&tag) {
                        self.problem(format!("EXIF lacks tag {tag:#06x} in a {what}"));
                    }
                }
                for tag in tags {
                    if !RESOLUTION_TAGS.contains(&tag) && !TECHNICAL_TAGS.contains(&tag) {
                        self.problem(format!(
                            "EXIF has tag {tag:#06x} in a {what}, beyond the resolution"
                        ));
                    }
                }
            }
            Some(_) => self.problem(format!("EXIF in a {what} that should have none")),
            None if kept_exif => {
                self.problem(format!("no EXIF in a {what}, which keeps the source's"))
            }
            None if writes_exif => {
                self.problem(format!("no EXIF in a {what}, which has a DPI to write"))
            }
            None => {}
        }
        let has_gps = exif.as_ref().is_some_and(|e| e.has_gps())
            || vips::fields(image)
                .iter()
                .any(|f| f.starts_with("exif-ifd3-"));
        if has_gps && !want_gps {
            self.problem(format!("GPS in a {what}"));
        } else if !has_gps && want_gps {
            self.problem(format!("no GPS in a {what} of a source with GPS"));
        }
        // REQ-META-007: no EXIF thumbnail (IFD1), no Photoshop thumbnail.
        if exif.as_ref().is_some_and(|e| e.has_thumbnail())
            || vips::has(image, "jpeg-thumbnail-data")
            || vips::fields(image)
                .iter()
                .any(|f| f.starts_with("exif-ifd1-"))
        {
            self.problem(format!("EXIF thumbnail in a {what}"));
        }

        // ---- IPTC and the Photoshop block
        let iptc = vips::blob(image, "iptc-data");
        match (&iptc, want_iptc) {
            (Some(block), true) => {
                for id in resource_ids(block) {
                    if id != IPTC_NAA {
                        self.problem(format!("Photoshop resource {id} in a {what}"));
                    }
                }
                let want = source_iptc
                    .as_deref()
                    .map(app13::iptc_records)
                    .unwrap_or_default();
                if app13::iptc_records(block) != want {
                    self.problem(format!("IPTC differs from the source's in a {what}"));
                }
            }
            (None, true) => self.problem(format!("no IPTC in a {what}, which keeps the source's")),
            (Some(_), false) => self.problem(format!("IPTC in a {what}")),
            (None, false) => {}
        }

        // ---- XMP
        let xmp_blob = if format == Format::Jpeg {
            VipsImage::jpegload_buffer(bytes)
                .ok()
                .and_then(|base| vips::blob(&base, "xmp-data"))
        } else {
            vips::blob(image, "xmp-data")
        };
        match (&xmp_blob, want_xmp) {
            (Some(blob), want) => {
                if !want {
                    self.problem(format!("XMP in a {what}"));
                }
                self.check_xmp(blob, preset, &what);
            }
            (None, true) => self.problem(format!("no XMP in a {what}, which keeps the source's")),
            (None, false) => {}
        }
        if format == Format::Jpeg {
            let n = xmp_segments(bytes);
            if n > 1 {
                self.problem(format!("{n} XMP segments in the base image of a {what}"));
            }
            if resolved.gain_map && image.get_gainmap().is_none() {
                self.problem(format!("the {what} doesn't load with its gain map"));
            }
        }
        if png {
            for (kind, data) in png_chunks(bytes) {
                match kind.as_str() {
                    "tEXt" | "zTXt" => self.problem(format!("PNG text chunk {kind} in a {what}")),
                    "iTXt" if !(want_xmp && data.starts_with(PNG_XMP)) => self.problem(format!(
                        "PNG text chunk iTXt that isn't kept XMP in a {what}"
                    )),
                    _ => {}
                }
            }
        }

        // ---- orientation (REQ-META-005)
        let orientation = exif.as_ref().and_then(|e| e.orientation());
        if let Some(o) = orientation.filter(|o| *o != 1) {
            self.problem(format!("EXIF orientation {o} in a {what}, expected 1"));
        } else if exif.is_some() && orientation.is_none() {
            self.problem(format!("EXIF without an orientation in a {what}"));
        }
        if let Some(o) = vips::int(image, "orientation").filter(|o| *o != 1) {
            self.problem(format!("orientation {o} on loading a {what}, expected 1"));
        }
        if format == Format::Avif && crate::check::tags::read(path, format).is_ok_and(|t| t.irot) {
            self.problem(format!("orientation: an AVIF irot box in a {what}"));
        }

        // ---- DPI (REQ-META-006)
        let got_dpi = if png {
            png_dpi(bytes)
        } else {
            exif.as_ref().and_then(|e| e.dpi())
        };
        match (want_dpi, got_dpi) {
            (Some(w), Some(g)) if (w - g).abs() <= 0.1 => {}
            (None, None) => {}
            (w, g) => self.problem(format!(
                "DPI {} in a {what}, expected {}",
                g.map_or("none".into(), |g| format!("{g:.1}")),
                w.map_or("none".into(), |w| format!("{w:.1}")),
            )),
        }

        // ---- the report's line
        let mut kinds = Vec::new();
        if exif.is_some() {
            kinds.push(if has_gps {
                "EXIF, GPS".to_string()
            } else {
                "EXIF (no GPS)".to_string()
            });
        } else if has_gps {
            kinds.push("GPS".into());
        }
        if xmp_blob.is_some() {
            kinds.push("XMP".into());
        }
        if iptc.is_some() {
            kinds.push("IPTC".into());
        }
        if vips::has(image, "icc-profile-data") {
            kinds.push("ICC".into());
        }
        if let Some(d) = got_dpi {
            kinds.push(format!("{d:.0} DPI"));
        }
        kinds.push(format!("orientation {}", orientation.unwrap_or(1)));
        kinds.join(", ")
    }

    /// REQ-META-007 and 003: nothing of the source's gain map, no
    /// `HasExtendedXMP`, no GPS for Keep all but GPS, an upright orientation.
    fn check_xmp(&mut self, blob: &[u8], preset: Metadata, what: &str) {
        let packet = match Xmp::parse(blob) {
            Ok(p) => p,
            Err(e) => {
                self.problem(format!("XMP can't be read in a {what}: {e}"));
                return;
            }
        };
        let text = String::from_utf8_lossy(blob);
        for (namespace, name) in [
            (xmp::HDRGM, "hdrgm"),
            (xmp::GCONTAINER, "GContainer"),
            (xmp::HDR, "hdr"),
        ] {
            if text.contains(namespace) {
                self.problem(format!("XMP has {name} properties in a {what}"));
            }
        }
        if text.contains("HasExtendedXMP") {
            self.problem(format!("XMP has xmpNote:HasExtendedXMP in a {what}"));
        }
        // At any depth, whatever the prefix (REQ-META-003).
        if preset == Metadata::KeepAllButGps && packet.has_properties(xmp::EXIF, "GPS") {
            self.problem(format!("GPS in the XMP of a {what}"));
        }
        // The source's size and resolution (REQ-META-007).
        for (namespace, name) in SOURCE_SIZE_XMP {
            if packet.has_properties(namespace, name) {
                self.problem(format!("XMP has the source's {name} in a {what}"));
            }
        }
        if let Some(o) = packet.get_property(xmp::TIFF, "Orientation")
            && o.trim() != "1"
        {
            self.problem(format!("XMP tiff:Orientation {o} in a {what}, expected 1"));
        }
    }
}

/// Whether the source's XMP, cleaned as REQ-META-007 and 003 say, has any
/// property left and, in a JPEG, fits one segment (REQ-META-008): then a
/// result that keeps XMP has it.
fn cleaned_source_xmp(source: &Source, preset: Metadata, format: Format) -> bool {
    // `uhdrload` drops a gain map JPEG's XMP (LV-9): read it from the file.
    let blob = if source.loader == "uhdrload" {
        std::fs::read(&source.path)
            .ok()
            .and_then(|b| jpeg::read_xmp(&b))
    } else {
        vips::blob(&source.image, "xmp-data")
    };
    let Some(Ok(mut x)) = blob.map(|b| Xmp::parse(&b)) else {
        return false;
    };
    for schema in [xmp::HDRGM, xmp::GCONTAINER, xmp::GCONTAINER_ITEM, xmp::HDR] {
        x.remove_schema(schema);
    }
    x.remove_properties(xmp::XMP_NOTE, "HasExtendedXMP");
    for (namespace, name) in SOURCE_SIZE_XMP {
        x.remove_properties(namespace, name);
    }
    if preset == Metadata::KeepAllButGps {
        x.remove_properties(xmp::EXIF, "GPS");
    }
    !x.is_empty() && !(format == Format::Jpeg && x.serialise().len() > jpeg::MAX_PACKET)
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

/// The XMP APP1 segments of a JPEG's first image, up to its scan.
fn xmp_segments(jpeg: &[u8]) -> usize {
    let mut count = 0;
    let mut at = 2;
    while let Some(head) = jpeg.get(at..at + 4) {
        if head[0] != 0xFF || head[1] == 0xDA {
            break;
        }
        let len = usize::from(u16::from_be_bytes([head[2], head[3]]));
        if head[1] == 0xE1
            && jpeg
                .get(at + 4..at + 2 + len)
                .is_some_and(|p| p.starts_with(jpeg::XMP_NAMESPACE))
        {
            count += 1;
        }
        at += 2 + len;
    }
    count
}

/// The chunks of a PNG, as (type, data).
fn png_chunks(png: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut chunks = Vec::new();
    let mut at = 8;
    while let Some(head) = png.get(at..at + 8) {
        let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let kind = String::from_utf8_lossy(&head[4..8]).into_owned();
        let Some(data) = png.get(at + 8..at + 8 + len) else {
            break;
        };
        chunks.push((kind, data.to_vec()));
        at += 12 + len;
    }
    chunks
}

/// A PNG's `pHYs` chunk as DPI, when its unit is the metre.
fn png_dpi(png: &[u8]) -> Option<f64> {
    let (_, data) = png_chunks(png).into_iter().find(|(k, _)| k == "pHYs")?;
    let x = u32::from_be_bytes(data.get(0..4)?.try_into().ok()?);
    (*data.get(8)? == 1).then(|| f64::from(x) * 0.0254)
}
