//! Reading a result's colour tags back from the file itself (REQ-FMT, "How
//! conversions are checked"): PNG chunks with the `png` crate, AVIF `colr`
//! boxes with the check's own small ISO BMFF parser, and the JPEG XL colour
//! encoding and everything else through libvips.

use std::fmt;
use std::path::Path;

use rs_vips::VipsImage;

use crate::colour::icc;
use crate::encode::{Resolved, Target, primaries_code};
use crate::settings::Format;
use crate::vips;

/// The colour tags of a file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tags {
    /// PNG `cICP`, AVIF `nclx`, or the JPEG XL enum colour encoding as
    /// libvips reports it: primaries, transfer, matrix, full range.
    pub cicp: Option<[i32; 4]>,
    /// The ICC profile in the file (PNG `iCCP`, AVIF `colr` `prof`, JPEG,
    /// WebP), or, for JPEG XL, the profile libvips reports when the file has
    /// no enum colour encoding.
    pub icc: Option<Vec<u8>>,
    /// Bits per channel.
    pub bits: Option<u32>,
    /// AVIF: has an `irot` box.
    pub irot: bool,
    /// JPEG: the gain map's width, height and bands, when the file has one.
    pub gain_map: Option<(u32, u32, u32)>,
}

impl Tags {
    pub fn icc_description(&self) -> Option<String> {
        self.icc
            .as_ref()
            .and_then(|b| icc::parse(b))
            .and_then(|p| p.description)
    }
}

impl fmt::Display for Tags {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let mut parts = Vec::new();
        if let Some([p, t, m, r]) = self.cicp {
            parts.push(format!("CICP {p}/{t}/{m}/{r}"));
        }
        match (&self.icc, self.icc_description()) {
            (Some(_), Some(d)) => parts.push(format!("ICC \"{d}\"")),
            (Some(b), None) => parts.push(format!("ICC ({} bytes)", b.len())),
            _ => {}
        }
        if let Some(b) = self.bits {
            parts.push(format!("{b} bit"));
        }
        if parts.is_empty() {
            parts.push("no colour tags".into());
        }
        f.write_str(&parts.join(", "))
    }
}

/// Reads the tags of a result file of the given format.
pub fn read(path: &Path, format: Format) -> Result<Tags, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    match format {
        Format::Png => read_png(&bytes),
        Format::Avif => read_avif(&bytes, path),
        Format::JpegXl | Format::Jpeg | Format::Webp => read_with_libvips(path, format),
    }
}

fn read_png(bytes: &[u8]) -> Result<Tags, String> {
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let reader = decoder.read_info().map_err(|e| e.to_string())?;
    let info = reader.info();
    Ok(Tags {
        cicp: info.coding_independent_code_points.map(|c| {
            [
                c.color_primaries as i32,
                c.transfer_function as i32,
                c.matrix_coefficients as i32,
                c.is_video_full_range_image as i32,
            ]
        }),
        icc: info.icc_profile.as_ref().map(|p| p.to_vec()),
        bits: Some(info.bit_depth as u32),
        irot: false,
        gain_map: None,
    })
}

/// One ISO BMFF box: type and payload.
fn boxes(data: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 8 <= data.len() {
        let size = u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as usize;
        let kind: [u8; 4] = data[at + 4..at + 8].try_into().unwrap();
        let (header, size) = match size {
            0 => (8, data.len() - at),
            1 if at + 16 <= data.len() => (
                16,
                u64::from_be_bytes(data[at + 8..at + 16].try_into().unwrap()) as usize,
            ),
            s => (8, s),
        };
        if size < header || at + size > data.len() {
            break;
        }
        out.push((kind, &data[at + header..at + size]));
        at += size;
    }
    out
}

fn read_avif(bytes: &[u8], path: &Path) -> Result<Tags, String> {
    let mut tags = Tags::default();
    let meta = boxes(bytes)
        .into_iter()
        .find(|(k, _)| k == b"meta")
        .ok_or("no meta box")?
        .1;
    // meta is a full box: version and flags first.
    let meta = meta.get(4..).ok_or("short meta box")?;
    let iprp = boxes(meta)
        .into_iter()
        .find(|(k, _)| k == b"iprp")
        .ok_or("no iprp box")?
        .1;
    let ipco = boxes(iprp)
        .into_iter()
        .find(|(k, _)| k == b"ipco")
        .ok_or("no ipco box")?
        .1;
    for (kind, payload) in boxes(ipco) {
        match &kind {
            b"colr" if payload.len() >= 4 => match &payload[0..4] {
                b"nclx" if payload.len() >= 11 && tags.cicp.is_none() => {
                    let u16 = |i: usize| u16::from_be_bytes([payload[i], payload[i + 1]]) as i32;
                    tags.cicp = Some([u16(4), u16(6), u16(8), (payload[10] >> 7) as i32]);
                }
                b"prof" | b"rICC" if tags.icc.is_none() => tags.icc = Some(payload[4..].to_vec()),
                _ => {}
            },
            b"irot" => tags.irot = true,
            b"pixi" if payload.len() >= 6 && tags.bits.is_none() => {
                tags.bits = Some(payload[5] as u32);
            }
            _ => {}
        }
    }
    if tags.bits.is_none() {
        tags.bits = VipsImage::new_from_file(path)
            .ok()
            .and_then(|i| vips::int(&i, "bits-per-sample"))
            .map(|b| b as u32);
    }
    Ok(tags)
}

fn read_with_libvips(path: &Path, format: Format) -> Result<Tags, String> {
    let name = path.to_str().ok_or("path isn't Unicode")?;
    let image = VipsImage::new_from_file(name).map_err(|e| e.to_string())?;
    let int = |n: &str| vips::int(&image, n);
    let cicp = match (
        int("cicp-colour-primaries"),
        int("cicp-transfer-characteristics"),
        int("cicp-matrix-coefficients"),
        int("cicp-full-range-flag"),
    ) {
        (Some(p), Some(t), m, r) => Some([p, t, m.unwrap_or(0), r.unwrap_or(1)]),
        _ => None,
    };
    let icc = vips::blob(&image, "icc-profile-data");
    // jxlload synthesises a profile from an enum colour encoding, so for
    // JPEG XL a profile counts only when there's no complete enum encoding.
    let icc = match (format, cicp) {
        (Format::JpegXl, Some([p, t, ..])) if p != 2 && t != 2 => None,
        _ => icc,
    };
    let cicp = match format {
        Format::JpegXl => cicp.filter(|c| c[0] != 2 && c[1] != 2),
        _ => cicp,
    };
    let bits = int("bits-per-sample").map(|b| b as u32).or_else(|| {
        image.get_format().ok().map(|f| match f {
            rs_vips::enums::BandFormat::Uchar => 8,
            rs_vips::enums::BandFormat::Ushort => 16,
            _ => 32,
        })
    });
    let gain_map = if format == Format::Jpeg {
        image.get_gainmap().map(|g| {
            (
                g.get_width() as u32,
                g.get_height() as u32,
                g.get_bands() as u32,
            )
        })
    } else {
        None
    };
    Ok(Tags {
        cicp,
        icc,
        bits,
        irot: false,
        gain_map,
    })
}

/// The tags a result should have (REQ-FMT-005, REQ-FMT-009): problems found,
/// empty when it's right.
pub fn check(tags: &Tags, r: &Resolved) -> Vec<String> {
    check_with(tags, r, false)
}

/// [`check`] for a result that may keep its source's base image's ICC
/// profile: a gain map JPEG made from a gain map JPEG keeps the source's
/// own base image, profile included (REQ-HDR-006), so only its primaries are
/// checked and the profile's bytes are left alone (`keeps_base_profile`).
pub fn check_with(tags: &Tags, r: &Resolved, keeps_base_profile: bool) -> Vec<String> {
    let mut problems = Vec::new();
    match (r.gain_map, tags.gain_map) {
        (true, None) => problems.push("no gain map, expected one".into()),
        (false, Some((w, h, b))) => {
            problems.push(format!("a gain map ({w}×{h}, {b} bands), expected none"))
        }
        _ => {}
    }
    let mut want_cicp: Option<(i32, i32, Option<i32>)> = None;
    let mut want_icc: Option<Option<Vec<u8>>> = None; // Some(None): none allowed
    match &r.target {
        Target::Hdr {
            transfer,
            primaries,
        } => {
            want_cicp = Some((primaries_code(*primaries), transfer.cicp(), None));
            if r.format != Format::JpegXl {
                want_icc = Some(None);
            }
        }
        Target::Sdr { primaries } => {
            let p = primaries_code(*primaries);
            let profile = (*primaries != icc::Standard::Srgb || r.srgb_profile)
                .then(|| icc::write(*primaries));
            match r.format {
                Format::Png => {
                    want_cicp = Some((p, 13, None));
                    want_icc = Some(profile);
                }
                Format::Avif => {
                    want_cicp = Some((p, 13, None));
                    want_icc = Some(None);
                }
                Format::JpegXl => want_cicp = Some((p, 13, None)),
                Format::Jpeg | Format::Webp => want_icc = Some(profile),
            }
        }
        Target::SdrProfile { profile } => want_icc = Some(Some(profile.clone())),
    }
    if r.format == Format::Avif
        && let Some((p, t, _)) = want_cicp
    {
        want_cicp = Some((p, t, Some(r.avif_matrix())));
    }
    match (want_cicp, tags.cicp) {
        (Some((p, t, m)), Some(got)) => {
            if got[0] != p || got[1] != t || m.is_some_and(|m| got[2] != m) || got[3] != 1 {
                let m = m.map(|m| m.to_string()).unwrap_or("·".into());
                problems.push(format!(
                    "CICP {}/{}/{}/{}, expected {p}/{t}/{m}/1",
                    got[0], got[1], got[2], got[3]
                ));
            }
        }
        (Some((p, t, _)), None) => problems.push(format!("no CICP, expected {p}/{t}")),
        (None, Some(got)) if r.format != Format::JpegXl => {
            problems.push(format!("CICP {}/{}, expected none", got[0], got[1]))
        }
        _ => {}
    }
    // REQ-HDR-006: the kept base image's own profile, whatever its bytes.
    if keeps_base_profile
        && r.gain_map
        && let Target::Sdr { primaries } = &r.target
    {
        let got = tags
            .icc
            .as_deref()
            .and_then(icc::parse)
            .and_then(|p| p.standard());
        if got != Some(*primaries) {
            problems.push(format!(
                "the base image's ICC profile has the primaries {got:?}, expected {primaries:?}"
            ));
        }
        want_icc = None;
    }
    match (want_icc, &tags.icc) {
        (Some(None), Some(_)) => problems.push(format!(
            "an ICC profile ({}), expected none",
            tags.icc_description().unwrap_or_default()
        )),
        // Lossy JPEG XL turns a profile it can describe into a structured
        // colour encoding, which libvips loads as another, equivalent
        // profile.
        (Some(Some(want)), Some(got))
            if r.format == Format::JpegXl
                && icc::parse(&want)
                    .zip(icc::parse(got))
                    .is_some_and(|(a, b)| a.equivalent(&b)) => {}
        (Some(Some(want)), Some(got)) if want != *got => problems.push(format!(
            "ICC profile \"{}\", expected \"{}\"",
            tags.icc_description().unwrap_or_default(),
            icc::parse(&want)
                .and_then(|p| p.description)
                .unwrap_or_default()
        )),
        (Some(Some(want)), None) => problems.push(format!(
            "no ICC profile, expected \"{}\"",
            icc::parse(&want)
                .and_then(|p| p.description)
                .unwrap_or_default()
        )),
        _ => {}
    }
    if let Some(bits) = tags.bits {
        let want = r.depth as u32;
        if bits != want {
            problems.push(format!("{bits} bit, expected {want}"));
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walks_boxes() {
        let mut data = Vec::new();
        data.extend_from_slice(&12u32.to_be_bytes());
        data.extend_from_slice(b"abcd1234");
        data.extend_from_slice(&8u32.to_be_bytes());
        data.extend_from_slice(b"efgh");
        let b = boxes(&data);
        assert_eq!(b.len(), 2);
        assert_eq!(&b[0].0, b"abcd");
        assert_eq!(b[0].1, b"1234");
        assert!(b[1].1.is_empty());
    }
}
