//! The source's DPI, and the result's (REQ-META-006).

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

use crate::metadata::exif::Exif;
use crate::settings::Output;
use crate::source::Source;
use crate::vips;

/// The source's DPI (REQ-META-006): a PNG's `pHYs` chunk when its unit is the
/// metre, a JPEG's EXIF resolution or JFIF density (when it has a unit), the
/// EXIF resolution of WebP, AVIF and JPEG XL files (LV-22). `None` for a
/// source with none of these: libvips' `xres` is never taken as a DPI, since
/// it has a default (1 pixel per mm, or 72 DPI for a PNG without `pHYs`).
pub fn of_source(source: &Source) -> Option<f64> {
    if source.loader == "pngload" {
        return png_phys(&source.path);
    }
    let exif = vips::blob(&source.image, "exif-data")
        .and_then(|blob| Exif::parse(&blob).ok())
        .and_then(|exif| exif.dpi());
    if exif.is_some() || !matches!(source.loader.as_str(), "jpegload" | "uhdrload") {
        return exif;
    }
    jfif(&source.path)
}

/// The result's DPI: the output's setting, else the source's, else none
/// (REQ-META-006).
pub fn of_result(source: &Source, output: &Output) -> Option<f64> {
    output.dpi.map(f64::from).or_else(|| of_source(source))
}

/// A PNG's `pHYs` chunk (before the first `IDAT`) with the metre as its unit.
fn png_phys(path: &std::path::Path) -> Option<f64> {
    let mut file = File::open(path).ok()?;
    file.seek(SeekFrom::Start(8)).ok()?;
    loop {
        let mut head = [0u8; 8];
        file.read_exact(&mut head).ok()?;
        let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);
        match &head[4..8] {
            b"pHYs" if len == 9 => {
                let mut data = [0u8; 9];
                file.read_exact(&mut data).ok()?;
                let x = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
                return (data[8] == 1 && x > 0).then(|| f64::from(x) * 0.0254);
            }
            b"IDAT" | b"IEND" => return None,
            _ => {
                file.seek(SeekFrom::Current(i64::from(len) + 4)).ok()?;
            }
        }
    }
}

/// A JPEG's JFIF density, when its unit is inches (1) or centimetres (2).
fn jfif(path: &std::path::Path) -> Option<f64> {
    let mut head = Vec::new();
    File::open(path)
        .ok()?
        .take(64 * 1024)
        .read_to_end(&mut head)
        .ok()?;
    let mut at = 2;
    // The segments before the image: APP0 comes right after SOI.
    while head.get(at) == Some(&0xFF) {
        let marker = *head.get(at + 1)?;
        let len = usize::from(u16::from_be_bytes([*head.get(at + 2)?, *head.get(at + 3)?]));
        let data = head.get(at + 4..at + 2 + len)?;
        if marker == 0xE0 && data.starts_with(b"JFIF\0") && data.len() >= 12 {
            let density = f64::from(u16::from_be_bytes([data[8], data[9]]));
            return match data[7] {
                1 if density > 0.0 => Some(density),
                2 if density > 0.0 => Some(density * 2.54),
                _ => None,
            };
        }
        if marker == 0xDA {
            break;
        }
        at += 2 + len;
    }
    None
}
