//! The metadata a result carries (REQ-META): the presets, orientation, DPI,
//! stale metadata and XMP in gain map JPEGs.

use rs_vips::VipsImage;
use rs_vips::enums::ForeignKeep;

use crate::Result;
use crate::colour::icc::Standard;
use crate::encode::{Resolved, Target};
use crate::settings::{Format, Metadata, Output};
use crate::source::Source;
use crate::vips;

pub mod app13;
pub mod dpi;
pub mod exif;
pub mod jpeg;
pub mod xmp;

/// The EXIF of a result.
#[derive(Debug)]
struct Exif {
    blob: Vec<u8>,
    drop_gps: bool,
    /// `ColorSpace` from the result's primaries: "1" or "65535".
    colour_space: &'static str,
}

/// What a result carries besides its colour metadata (REQ-META-001): the
/// fields to set on the encoded image and the `keep` for the saver.
#[derive(Debug)]
pub struct ResultMetadata {
    /// The libvips `keep` flags of the saver.
    pub keep: i32,
    exif: Option<Exif>,
    xmp: Option<Vec<u8>>,
    iptc: Option<Vec<u8>>,
}

/// Decides the metadata of the result of `source` for `output`
/// (REQ-META-001 to 004, 007). `_size` is the result's size; libvips updates
/// the EXIF pixel dimensions from the image itself.
pub fn for_result(
    source: &Source,
    output: &Output,
    resolved: &Resolved,
    _size: (u32, u32),
) -> Result<ResultMetadata> {
    let preset = output.metadata;
    // Colour metadata is REQ-FMT-005's, whatever the preset (REQ-META-001);
    // `uhdrsave` fails without the gain map (LV-21, D-3.3).
    let mut keep = ForeignKeep::Icc as i32;
    if resolved.gain_map && resolved.format == Format::Jpeg {
        keep |= ForeignKeep::Gainmap as i32;
    }
    let mut meta = ResultMetadata {
        keep,
        exif: None,
        xmp: None,
        iptc: None,
    };
    // Remove all: no EXIF, XMP or IPTC (the resolution-only EXIF is
    // REQ-META-006's, Task 4).
    if preset == Metadata::RemoveAll {
        return Ok(meta);
    }
    let image = &source.image;

    // EXIF: the source's blob without IFD1 (REQ-META-007). Setting the blob
    // makes libvips read its `exif-ifdN-*` fields, and libvips writes the EXIF
    // back from the fields, so removing a field removes its tag: GPS for Keep
    // all but GPS (REQ-META-003, D-3.2).
    if let Some(blob) = vips::blob(image, "exif-data") {
        let colour_space = match &resolved.target {
            Target::Sdr {
                primaries: Standard::Srgb,
            } => "1",
            _ => "65535",
        };
        meta.exif = Some(Exif {
            blob: without_ifd1(&blob),
            drop_gps: preset == Metadata::KeepAllButGps,
            colour_space,
        });
        meta.keep |= ForeignKeep::Exif as i32;
    }

    // XMP: cleaned (REQ-META-007), without GPS for Keep all but GPS.
    if let Some(blob) = vips::blob(image, "xmp-data") {
        match xmp::Xmp::parse(&blob) {
            Ok(mut x) => {
                for schema in [xmp::HDRGM, xmp::GCONTAINER, xmp::GCONTAINER_ITEM, xmp::HDR] {
                    x.remove_schema(schema);
                }
                x.remove_properties(xmp::XMP_NOTE, "HasExtendedXMP");
                if preset == Metadata::KeepAllButGps {
                    x.remove_properties(xmp::EXIF, "GPS");
                }
                if !x.is_empty() {
                    meta.xmp = Some(x.serialise());
                    meta.keep |= ForeignKeep::Xmp as i32;
                }
            }
            // _(My call.)_ A packet that can't be read is dropped, not an
            // error: the result is still good.
            Err(e) => log::warn!("the source's XMP is dropped: {e}"),
        }
    }

    // IPTC: JPEG only, cut down to IPTC-NAA (REQ-META-002, D-3.2).
    if resolved.format == Format::Jpeg
        && let Some(block) = vips::blob(image, "iptc-data")
        && let Some(iptc) = app13::iptc_only(&block)
    {
        meta.iptc = Some(iptc);
        meta.keep |= ForeignKeep::Iptc as i32;
    }
    Ok(meta)
}

impl ResultMetadata {
    /// Sets and removes the fields on the fresh encoded copy, before `save`.
    /// The result starts with none of the source's metadata, whatever path
    /// made the image; its colour fields are not touched (D-1.6).
    pub fn apply(&self, image: &mut VipsImage) -> Result<()> {
        for name in vips::fields(image) {
            if name.starts_with("exif-")
                || name.starts_with("png-comment-")
                || name == "xmp-data"
                || name == "iptc-data"
                || name == "jpeg-thumbnail-data"
            {
                vips::remove(image, &name);
            }
        }
        if let Some(exif) = &self.exif {
            image.set_blob_copy("exif-data", &exif.blob)?;
            for name in vips::fields(image) {
                if name.starts_with("exif-ifd1-")
                    || name == "jpeg-thumbnail-data"
                    || (exif.drop_gps && name.starts_with("exif-ifd3-"))
                {
                    vips::remove(image, &name);
                }
            }
            // Stale: the colour space (REQ-META-007), and the orientation,
            // which the upright pixels no longer have (D-3.1; REQ-META-005
            // is Task 4).
            image.set_string("exif-ifd2-ColorSpace", exif.colour_space)?;
            image.set_string("exif-ifd0-Orientation", "1")?;
            // libvips writes the EXIF orientation from this field.
            image.set_int("orientation", 1)?;
        }
        if let Some(xmp) = &self.xmp {
            image.set_blob_copy("xmp-data", xmp)?;
        }
        if let Some(iptc) = &self.iptc {
            image.set_blob_copy("iptc-data", iptc)?;
        }
        Ok(())
    }
}

/// The EXIF blob with IFD0's link to IFD1 (the thumbnail) cut (REQ-META-007).
fn without_ifd1(blob: &[u8]) -> Vec<u8> {
    let mut out = blob.to_vec();
    let base = if blob.starts_with(b"Exif\0\0") { 6 } else { 0 };
    let big = match blob.get(base..base + 4) {
        Some(b"II*\0") => false,
        Some(b"MM\0*") => true,
        _ => return out,
    };
    let read = |at: usize, n: usize| -> Option<usize> {
        let b = blob.get(at..at + n)?;
        Some(if big {
            b.iter().fold(0usize, |acc, &x| (acc << 8) | usize::from(x))
        } else {
            b.iter()
                .rev()
                .fold(0usize, |acc, &x| (acc << 8) | usize::from(x))
        })
    };
    let Some(offset) = read(base + 4, 4) else {
        return out;
    };
    let ifd = base + offset;
    let Some(count) = read(ifd, 2) else {
        return out;
    };
    let next = ifd + 2 + count * 12;
    if let Some(link) = out.get_mut(next..next + 4) {
        link.fill(0);
    }
    out
}
