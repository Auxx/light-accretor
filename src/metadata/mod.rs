//! The metadata a result carries (REQ-META): the presets, orientation, DPI,
//! stale metadata and XMP in gain map JPEGs.

use rs_vips::VipsImage;
use rs_vips::enums::ForeignKeep;
use rs_vips::voption::{Setter, VOption};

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
    /// The DPI to set on the image (`xres`, `yres`): the result's, or 72 when
    /// libvips writes a resolution anyway (REQ-META-006).
    dpi: Option<f64>,
    /// A fresh EXIF, which libvips builds from the image alone (a result
    /// with a DPI but no EXIF of the source's): its `ColorSpace`.
    fresh_exif: Option<&'static str>,
    /// The result is a gain map JPEG: its XMP isn't set before `uhdrsave`,
    /// which drops it (2.0.2) or may double it (1.4.0), but inserted into the
    /// finished file by [`ResultMetadata::finish`] (REQ-META-008, LV-21).
    gain_map_jpeg: bool,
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
    let gain_map_jpeg = resolved.gain_map && resolved.format == Format::Jpeg;
    let mut keep = ForeignKeep::Icc as i32;
    if gain_map_jpeg {
        keep |= ForeignKeep::Gainmap as i32;
    }
    let mut meta = ResultMetadata {
        keep,
        exif: None,
        xmp: None,
        iptc: None,
        dpi: None,
        fresh_exif: None,
        gain_map_jpeg,
    };
    let colour_space = match &resolved.target {
        Target::Sdr {
            primaries: Standard::Srgb,
        } => "1",
        _ => "65535",
    };
    let dpi = dpi::of_result(source, output);
    // Remove all: no EXIF, XMP or IPTC, but the resolution (REQ-META-004).
    if preset == Metadata::RemoveAll {
        meta.resolution(dpi, resolved.format, colour_space);
        return Ok(meta);
    }
    let image = &source.image;

    // EXIF: the source's blob without IFD1 (REQ-META-007). Setting the blob
    // makes libvips read its `exif-ifdN-*` fields, and libvips writes the EXIF
    // back from the fields, so removing a field removes its tag: GPS for Keep
    // all but GPS (REQ-META-003, D-3.2).
    if let Some(blob) = vips::blob(image, "exif-data") {
        meta.exif = Some(Exif {
            blob: without_ifd1(&blob),
            drop_gps: preset == Metadata::KeepAllButGps,
            colour_space,
        });
        meta.keep |= ForeignKeep::Exif as i32;
    }

    // XMP: cleaned (REQ-META-007), without GPS for Keep all but GPS.
    if let Some(blob) = source_xmp(source) {
        match xmp::Xmp::parse(&blob) {
            Ok(mut x) => {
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
                // The pixels are upright (REQ-META-005, REQ-META-007).
                if x.get_property(xmp::TIFF, "Orientation").is_some() {
                    x.set_property(xmp::TIFF, "Orientation", "1");
                }
                let packet = (!x.is_empty()).then(|| x.serialise());
                match packet {
                    // A JPEG segment can't hold it: the result goes without
                    // XMP rather than fail or carry a cut packet (REQ-META-008,
                    // owner decision 2026-12-17).
                    Some(p) if resolved.format == Format::Jpeg && p.len() > jpeg::MAX_PACKET => {
                        log::warn!(
                            "the XMP is dropped: {} bytes, and a JPEG holds {}",
                            p.len(),
                            jpeg::MAX_PACKET
                        );
                    }
                    Some(p) => {
                        meta.xmp = Some(p);
                        if !gain_map_jpeg {
                            meta.keep |= ForeignKeep::Xmp as i32;
                        }
                    }
                    None => {}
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
    meta.resolution(dpi, resolved.format, colour_space);
    Ok(meta)
}

impl ResultMetadata {
    /// Decides the resolution (REQ-META-006). libvips always writes `pHYs` in
    /// a PNG and the EXIF resolution whenever it writes EXIF, from `xres`, so
    /// a result without a DPI gets 72 there. Another format with a DPI gets
    /// EXIF for it, even with nothing of the source's (D-3.2, LV-22).
    fn resolution(&mut self, dpi: Option<f64>, format: Format, colour_space: &'static str) {
        let png = format == Format::Png;
        let writes_exif = !png && (self.exif.is_some() || dpi.is_some());
        if writes_exif && self.exif.is_none() {
            self.fresh_exif = Some(colour_space);
            self.keep |= ForeignKeep::Exif as i32;
        }
        if png || writes_exif {
            self.dpi = Some(dpi.unwrap_or(72.0));
        }
    }

    /// The finished file of a gain map JPEG result with the kept XMP as its
    /// one XMP segment, replacing any there (libultrahdr 1.4.0 keeps an
    /// attached one, 2.0.2 writes none: REQ-META-008, LV-21); with none to
    /// keep, without one. Other results are returned as they are.
    pub fn finish(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        if !self.gain_map_jpeg {
            return Ok(bytes);
        }
        match &self.xmp {
            Some(packet) => jpeg::set_xmp(&bytes, packet),
            None => jpeg::remove_xmp(&bytes),
        }
    }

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
            // which the upright pixels no longer have (D-3.1, REQ-META-005).
            image.set_string("exif-ifd2-ColorSpace", exif.colour_space)?;
            image.set_string("exif-ifd0-Orientation", "1")?;
        }
        if let Some(colour_space) = self.fresh_exif {
            image.set_string("exif-ifd2-ColorSpace", colour_space)?;
        }
        // Every result is upright (REQ-META-005, D-3.1): libvips writes the
        // EXIF orientation and AVIF's `irot` from this field.
        image.set_int("orientation", 1)?;
        if let Some(xmp) = self.xmp.as_ref().filter(|_| !self.gain_map_jpeg) {
            image.set_blob_copy("xmp-data", xmp)?;
        }
        if let Some(iptc) = &self.iptc {
            image.set_blob_copy("iptc-data", iptc)?;
        }
        // The DPI is the header's `xres` and `yres`, in pixels per mm, set
        // last: setting `exif-data` makes libvips read the EXIF resolution
        // into them. The pixels don't change (REQ-META-006).
        if let Some(dpi) = self.dpi {
            let per_mm = dpi / 25.4;
            *image =
                image.copy_with_opts(VOption::new().set("xres", per_mm).set("yres", per_mm))?;
        }
        Ok(())
    }
}

/// The XMP properties that describe the source's size and resolution, which
/// EXIF states for the result: a result's XMP never has them (REQ-META-007,
/// owner decision 2026-12-17).
pub const SOURCE_SIZE_XMP: [(&str, &str); 7] = [
    (xmp::TIFF, "ImageWidth"),
    (xmp::TIFF, "ImageLength"),
    (xmp::TIFF, "XResolution"),
    (xmp::TIFF, "YResolution"),
    (xmp::TIFF, "ResolutionUnit"),
    (xmp::EXIF, "PixelXDimension"),
    (xmp::EXIF, "PixelYDimension"),
];

/// The source's XMP packet. `uhdrload` drops a gain map JPEG's XMP (LV-9), so
/// for one the core reads it from the file itself (REQ-META-008); a gain map
/// that another loader attaches leaves its XMP where it was.
fn source_xmp(source: &Source) -> Option<Vec<u8>> {
    if source.loader != "uhdrload" {
        return vips::blob(&source.image, "xmp-data");
    }
    match std::fs::read(&source.path) {
        Ok(bytes) => jpeg::read_xmp(&bytes),
        Err(e) => {
            log::warn!("the source's XMP can't be read: {e}");
            None
        }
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
