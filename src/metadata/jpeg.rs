//! XMP segments in finished JPEGs (REQ-META-008, LV-21).
//!
//! A gain map JPEG is the base image's segments and scan, then the gain map
//! image (a second JPEG). The base image's MPF segment (APP2) holds the gain
//! map's offset relative to the MPF header, so a segment added or removed
//! before it moves both equally and the offset stays right. Only the base
//! image is read and edited here; the gain map image is left alone.

use crate::{Error, Result};

/// The namespace that starts the payload of a standard XMP APP1 segment.
pub const XMP_NAMESPACE: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";

/// The largest XMP packet one APP1 segment holds: the 16-bit length (65535,
/// which counts itself) minus the length field (2) and the namespace (29).
pub const MAX_PACKET: usize = 65504;

/// A segment of the base image before its scan: its marker and where its
/// bytes (marker included) start and end.
struct Segment {
    marker: u8,
    start: usize,
    end: usize,
}

impl Segment {
    fn payload<'a>(&self, jpeg: &'a [u8]) -> &'a [u8] {
        &jpeg[self.start + 4..self.end]
    }

    fn is_xmp(&self, jpeg: &[u8]) -> bool {
        self.marker == 0xE1 && self.payload(jpeg).starts_with(XMP_NAMESPACE)
    }

    /// APP0 (JFIF) and EXIF, where XMP conventionally follows.
    fn is_leading(&self, jpeg: &[u8]) -> bool {
        self.marker == 0xE0 || (self.marker == 0xE1 && self.payload(jpeg).starts_with(b"Exif\0\0"))
    }
}

fn damaged(why: &str) -> Error {
    Error::Damaged(format!("a JPEG that can't be read ({why})"))
}

/// The base image's segments up to, and including, its scan header (SOS).
/// Every length is checked against the data.
fn base_segments(jpeg: &[u8]) -> Result<Vec<Segment>> {
    if !jpeg.starts_with(&[0xFF, 0xD8]) {
        return Err(damaged("no SOI"));
    }
    let mut segments = Vec::new();
    let mut at = 2;
    loop {
        let head = jpeg
            .get(at..at + 4)
            .ok_or_else(|| damaged("it ends inside the headers"))?;
        if head[0] != 0xFF || matches!(head[1], 0x00 | 0xFF | 0x01 | 0xD0..=0xD9) {
            return Err(damaged("an unexpected marker before the scan"));
        }
        let len = usize::from(u16::from_be_bytes([head[2], head[3]]));
        if len < 2 || at + 2 + len > jpeg.len() {
            return Err(damaged("a segment longer than the data"));
        }
        segments.push(Segment {
            marker: head[1],
            start: at,
            end: at + 2 + len,
        });
        if head[1] == 0xDA {
            return Ok(segments);
        }
        at += 2 + len;
    }
}

/// The XMP packet of the base image's standard XMP APP1 segment, if it has
/// one. Damaged JPEG data gives `None`.
pub fn read_xmp(jpeg: &[u8]) -> Option<Vec<u8>> {
    let segments = base_segments(jpeg).ok()?;
    let segment = segments.iter().find(|s| s.is_xmp(jpeg))?;
    Some(segment.payload(jpeg)[XMP_NAMESPACE.len()..].to_vec())
}

/// `jpeg` with `packet` as the only XMP APP1 segment of its base image: the
/// ones there are removed and the new one goes after the leading APP0 (JFIF)
/// and EXIF segments, before the MPF segment, so that the gain map's offset
/// holds (REQ-META-008). A packet over [`MAX_PACKET`] is an
/// [`Error::NotSupported`] naming the XMP, never cut (the owner decides what
/// to do with it). [`Error::Damaged`] when the JPEG can't be read.
pub fn set_xmp(jpeg: &[u8], packet: &[u8]) -> Result<Vec<u8>> {
    if packet.len() > MAX_PACKET {
        return Err(Error::NotSupported(format!(
            "an XMP packet of {} bytes: a JPEG segment holds {MAX_PACKET}",
            packet.len()
        )));
    }
    rewrite(jpeg, Some(packet))
}

/// `jpeg` without any XMP APP1 segment in its base image.
pub fn remove_xmp(jpeg: &[u8]) -> Result<Vec<u8>> {
    rewrite(jpeg, None)
}

fn rewrite(jpeg: &[u8], packet: Option<&[u8]>) -> Result<Vec<u8>> {
    let segments = base_segments(jpeg)?;
    let sos = segments.last().map_or(2, |s| s.start);
    let mut out = Vec::with_capacity(jpeg.len() + packet.map_or(0, |p| p.len() + 35));
    out.extend(&jpeg[..2]);
    let mut pending = packet;
    for segment in &segments {
        let is_sos = segment.marker == 0xDA;
        if !is_sos && segment.is_xmp(jpeg) {
            continue;
        }
        if (is_sos || !segment.is_leading(jpeg))
            && let Some(packet) = pending.take()
        {
            let len = u16::try_from(2 + XMP_NAMESPACE.len() + packet.len())
                .map_err(|_| damaged("an XMP packet that doesn't fit"))?;
            out.extend([0xFF, 0xE1]);
            out.extend(len.to_be_bytes());
            out.extend(XMP_NAMESPACE);
            out.extend(packet);
        }
        if is_sos {
            break;
        }
        out.extend(&jpeg[segment.start..segment.end]);
    }
    out.extend(&jpeg[sos..]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACKET: &[u8] = b"<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"/>";

    fn segment(marker: u8, payload: &[u8]) -> Vec<u8> {
        let mut s = vec![0xFF, marker];
        s.extend(((payload.len() + 2) as u16).to_be_bytes());
        s.extend(payload);
        s
    }

    fn xmp_segment(packet: &[u8]) -> Vec<u8> {
        segment(0xE1, &[XMP_NAMESPACE, packet].concat())
    }

    fn exif_segment() -> Vec<u8> {
        segment(0xE1, b"Exif\0\0II*\0\x08\0\0\0")
    }

    /// The scan: a header, entropy data with a stuffed 0xFF, and EOI.
    fn scan() -> Vec<u8> {
        let mut s = segment(0xDA, &[1, 1, 0, 0, 63, 0]);
        s.extend([1, 2, 0xFF, 0x00, 3, 0xFF, 0xD9]);
        s
    }

    /// A gain map JPEG: SOI, `leading` segments, the MPF segment, tables, the
    /// scan; then the gain map image with its own XMP.
    fn gain_map_jpeg(leading: &[Vec<u8>]) -> Vec<u8> {
        let mut j = vec![0xFF, 0xD8];
        for s in leading {
            j.extend(s);
        }
        j.extend(segment(0xE2, b"MPF\0MM\0*\0\0\0\x08"));
        j.extend(segment(0xDB, &[0; 65]));
        j.extend(scan());
        j.extend([0xFF, 0xD8]);
        j.extend(xmp_segment(b"the gain map image's own"));
        j.extend(scan());
        j
    }

    /// The markers of the base image up to its scan, with their payloads.
    fn base_segments(jpeg: &[u8]) -> Vec<(u8, Vec<u8>)> {
        let mut out = Vec::new();
        let mut at = 2;
        loop {
            let marker = jpeg[at + 1];
            let len = usize::from(u16::from_be_bytes([jpeg[at + 2], jpeg[at + 3]]));
            out.push((marker, jpeg[at + 4..at + 2 + len].to_vec()));
            if marker == 0xDA {
                return out;
            }
            at += 2 + len;
        }
    }

    fn is_xmp(s: &(u8, Vec<u8>)) -> bool {
        s.0 == 0xE1 && s.1.starts_with(XMP_NAMESPACE)
    }

    /// The second image: from the second SOI to the end.
    fn gain_map_image(jpeg: &[u8]) -> &[u8] {
        let at = jpeg
            .windows(4)
            .rposition(|w| w == [0xFF, 0xD8, 0xFF, 0xE1])
            .expect("the second image");
        &jpeg[at..]
    }

    #[test]
    fn read_xmp_gives_the_base_images_packet() {
        let jpeg = gain_map_jpeg(&[exif_segment(), xmp_segment(PACKET)]);
        assert_eq!(read_xmp(&jpeg).as_deref(), Some(PACKET));
    }

    #[test]
    fn read_xmp_is_none_without_a_segment_even_when_the_gain_map_has_one() {
        let jpeg = gain_map_jpeg(&[exif_segment()]);
        assert_eq!(read_xmp(&jpeg), None);
    }

    #[test]
    fn read_xmp_is_none_for_damaged_data() {
        let jpeg = gain_map_jpeg(&[exif_segment(), xmp_segment(PACKET)]);
        assert_eq!(read_xmp(b""), None);
        assert_eq!(read_xmp(b"not a jpeg"), None);
        assert_eq!(read_xmp(&jpeg[..10]), None, "cut inside the XMP segment");
        assert_eq!(read_xmp(&jpeg[..2]), None, "only SOI");
    }

    #[test]
    fn set_xmp_adds_one_segment_after_exif_and_before_mpf() {
        let jpeg = gain_map_jpeg(&[exif_segment()]);
        let out = set_xmp(&jpeg, PACKET).expect("the packet is set");
        assert_eq!(read_xmp(&out).as_deref(), Some(PACKET));
        let markers: Vec<u8> = base_segments(&out).iter().map(|s| s.0).collect();
        assert_eq!(markers, [0xE1, 0xE1, 0xE2, 0xDB, 0xDA]);
        assert!(is_xmp(&base_segments(&out)[1]));
        assert_eq!(
            out.len(),
            jpeg.len() + 2 + 2 + XMP_NAMESPACE.len() + PACKET.len()
        );
        // The gain map image is untouched, byte for byte.
        assert_eq!(gain_map_image(&out), gain_map_image(&jpeg));
    }

    #[test]
    fn set_xmp_replaces_the_segments_there_and_keeps_the_gain_maps() {
        let jpeg = gain_map_jpeg(&[
            exif_segment(),
            xmp_segment(b"<old/>"),
            xmp_segment(b"<older/>"),
        ]);
        let out = set_xmp(&jpeg, PACKET).expect("the packet is set");
        let xmp: Vec<_> = base_segments(&out).into_iter().filter(is_xmp).collect();
        assert_eq!(xmp.len(), 1, "one XMP segment in the base image");
        assert_eq!(read_xmp(&out).as_deref(), Some(PACKET));
        let markers: Vec<u8> = base_segments(&out).iter().map(|s| s.0).collect();
        assert_eq!(markers, [0xE1, 0xE1, 0xE2, 0xDB, 0xDA]);
        assert_eq!(gain_map_image(&out), gain_map_image(&jpeg));
    }

    #[test]
    fn set_xmp_works_without_any_leading_segment() {
        let jpeg = gain_map_jpeg(&[]);
        let out = set_xmp(&jpeg, PACKET).expect("the packet is set");
        let markers: Vec<u8> = base_segments(&out).iter().map(|s| s.0).collect();
        assert_eq!(markers, [0xE1, 0xE2, 0xDB, 0xDA]);
        assert_eq!(read_xmp(&out).as_deref(), Some(PACKET));
    }

    #[test]
    fn set_xmp_puts_the_segment_after_a_jfif_header_too() {
        let jfif = segment(0xE0, b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
        let jpeg = gain_map_jpeg(&[jfif, exif_segment()]);
        let out = set_xmp(&jpeg, PACKET).expect("the packet is set");
        let markers: Vec<u8> = base_segments(&out).iter().map(|s| s.0).collect();
        assert_eq!(markers, [0xE0, 0xE1, 0xE1, 0xE2, 0xDB, 0xDA]);
        assert!(is_xmp(&base_segments(&out)[2]));
    }

    #[test]
    fn set_xmp_takes_the_largest_packet_and_refuses_a_larger_one() {
        let jpeg = gain_map_jpeg(&[exif_segment()]);
        let fits = vec![b' '; MAX_PACKET];
        let out = set_xmp(&jpeg, &fits).expect("the largest packet fits");
        assert_eq!(read_xmp(&out), Some(fits));
        let too_big = vec![b' '; MAX_PACKET + 1];
        match set_xmp(&jpeg, &too_big) {
            Err(Error::NotSupported(m)) => assert!(m.contains("XMP"), "{m}"),
            other => panic!("a packet over the limit: {other:?}"),
        }
    }

    #[test]
    fn set_xmp_reports_damaged_data_without_panicking() {
        let jpeg = gain_map_jpeg(&[exif_segment()]);
        for bad in [&b""[..], b"not a jpeg", &jpeg[..2], &jpeg[..9], &jpeg[..40]] {
            assert!(
                matches!(set_xmp(bad, PACKET), Err(Error::Damaged(_))),
                "{} bytes",
                bad.len()
            );
        }
    }
}
