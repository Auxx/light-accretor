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

    /// The MPF segment (APP2), which locates the gain map image.
    fn is_mpf(&self, jpeg: &[u8]) -> bool {
        self.marker == 0xE2 && self.payload(jpeg).starts_with(b"MPF\0")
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

/// Rewrites the base image's XMP segments before its MPF segment (all of
/// them in a file without one), then corrects the base image's size in the
/// MPF data. Segments after the MPF header are never touched, so the gain
/// map's offset, counted from that header, stays right.
fn rewrite(jpeg: &[u8], packet: Option<&[u8]>) -> Result<Vec<u8>> {
    let segments = base_segments(jpeg)?;
    let sos = segments.last().map_or(2, |s| s.start);
    let mut out = Vec::with_capacity(jpeg.len() + packet.map_or(0, |p| p.len() + 35));
    out.extend(&jpeg[..2]);
    let mut pending = packet;
    let mut after_mpf = false;
    for segment in &segments {
        let is_sos = segment.marker == 0xDA;
        after_mpf |= segment.is_mpf(jpeg);
        if !is_sos && !after_mpf && segment.is_xmp(jpeg) {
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
    let delta = out.len() as i64 - jpeg.len() as i64;
    if delta != 0 {
        correct_base_image_size(&mut out, delta)?;
    }
    Ok(out)
}

/// Adds `delta` to the size of the first MP entry (the base image) of the
/// file's MPF segment (CIPA DC-007), if it has one. Every read stays inside
/// the segment; an MPF segment without a readable MP entry is left as it is,
/// with a warning.
fn correct_base_image_size(jpeg: &mut [u8], delta: i64) -> Result<()> {
    let Some(mpf) = base_segments(jpeg)?.into_iter().find(|s| s.is_mpf(jpeg)) else {
        return Ok(());
    };
    // The TIFF header after "MPF\0"; offsets count from it.
    let header = mpf.start + 8;
    match entry_size_at(&jpeg[header..mpf.end]) {
        Some((size_at, size, big)) => {
            let at = header + size_at;
            let Ok(new) = u32::try_from(i64::from(size) + delta) else {
                return Err(damaged("MPF data with a base image size out of range"));
            };
            let bytes = if big {
                new.to_be_bytes()
            } else {
                new.to_le_bytes()
            };
            jpeg[at..at + 4].copy_from_slice(&bytes);
        }
        None => log::warn!("the MPF data has no MP entry to correct"),
    }
    Ok(())
}

/// Where, in the MPF segment's TIFF data, the first MP entry's size is, its
/// value and the byte order: MPEntry (0xB002) holds 16 bytes per image, the
/// size at bytes 4..8.
fn entry_size_at(t: &[u8]) -> Option<(usize, u32, bool)> {
    let big = match t.get(..4)? {
        b"MM\0*" => true,
        b"II*\0" => false,
        _ => return None,
    };
    let u16_at = |at: usize| -> Option<u16> {
        let b: [u8; 2] = t.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if big {
            u16::from_be_bytes(b)
        } else {
            u16::from_le_bytes(b)
        })
    };
    let u32_at = |at: usize| -> Option<u32> {
        let b: [u8; 4] = t.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if big {
            u32::from_be_bytes(b)
        } else {
            u32::from_le_bytes(b)
        })
    };
    let ifd = u32_at(4)? as usize;
    let count = u16_at(ifd)?;
    let entries = (0..usize::from(count))
        .map(|i| ifd + 2 + 12 * i)
        .find(|e| u16_at(*e) == Some(0xB002))
        .and_then(|e| u32_at(e + 8))? as usize;
    let size_at = entries.checked_add(4)?;
    Some((size_at, u32_at(size_at)?, big))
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

    /// A gain map JPEG whose MPF segment has two MP entries (the base image
    /// and the gain map) with their real sizes and offsets, in either byte
    /// order; `after_mpf` segments come between MPF and the tables.
    fn gain_map_jpeg_with_mpf(leading: &[Vec<u8>], after_mpf: &[Vec<u8>], big: bool) -> Vec<u8> {
        let u16b = |v: u16| {
            if big {
                v.to_be_bytes()
            } else {
                v.to_le_bytes()
            }
        };
        let u32b = |v: u32| {
            if big {
                v.to_be_bytes()
            } else {
                v.to_le_bytes()
            }
        };
        // MPF: header, IFD with one entry (MPEntry, UNDEFINED, 32 bytes at 26).
        let mut mpf = b"MPF\0".to_vec();
        mpf.extend(if big { *b"MM\0*" } else { *b"II*\0" });
        mpf.extend(u32b(8));
        mpf.extend(u16b(1));
        mpf.extend(u16b(0xB002));
        mpf.extend(u16b(7));
        mpf.extend(u32b(32));
        mpf.extend(u32b(26));
        mpf.extend(u32b(0));
        mpf.extend([0; 32]);
        let mut j = vec![0xFF, 0xD8];
        for s in leading {
            j.extend(s);
        }
        let mpf_at = j.len();
        j.extend(segment(0xE2, &mpf));
        for s in after_mpf {
            j.extend(s);
        }
        j.extend(segment(0xDB, &[0; 65]));
        j.extend(scan());
        let gain_map_at = j.len();
        j.extend([0xFF, 0xD8]);
        j.extend(scan());
        // The entries: (attributes, size, offset from the MPF header, deps).
        let header = mpf_at + 8;
        let entries = header + 26;
        let gain_map_size = (j.len() - gain_map_at) as u32;
        for (k, (size, offset)) in [
            (gain_map_at as u32, 0),
            (gain_map_size, (gain_map_at - header) as u32),
        ]
        .into_iter()
        .enumerate()
        {
            let at = entries + 16 * k;
            j[at + 4..at + 8].copy_from_slice(&u32b(size));
            j[at + 8..at + 12].copy_from_slice(&u32b(offset));
        }
        j
    }

    /// The MP entries of a JPEG, as (size, offset), and where the MPF header
    /// starts: read independently of the code under test.
    fn mpf_entries(jpeg: &[u8]) -> (usize, Vec<(u32, u32)>) {
        let mut at = 2;
        loop {
            let len = usize::from(u16::from_be_bytes([jpeg[at + 2], jpeg[at + 3]]));
            let payload = &jpeg[at + 4..at + 2 + len];
            if jpeg[at + 1] == 0xE2 && payload.starts_with(b"MPF\0") {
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
                        let n = u32r(e + 4) as usize / 16;
                        let list = (0..n)
                            .map(|k| (u32r(data + 16 * k + 4), u32r(data + 16 * k + 8)))
                            .collect();
                        return (header, list);
                    }
                }
                panic!("no MP entries");
            }
            at += 2 + len;
        }
    }

    /// The MP entries agree with where the gain map really is.
    fn assert_mpf_right(what: &str, jpeg: &[u8]) {
        let (header, entries) = mpf_entries(jpeg);
        let gain_map_at = jpeg
            .windows(3)
            .rposition(|w| w == [0xD9, 0xFF, 0xD8])
            .expect("the gain map")
            + 1;
        assert_eq!(
            entries[0],
            (gain_map_at as u32, 0),
            "{what}: the base image's entry"
        );
        assert_eq!(
            entries[1].0 as usize,
            jpeg.len() - gain_map_at,
            "{what}: the gain map's size"
        );
        assert_eq!(
            entries[1].1 as usize,
            gain_map_at - header,
            "{what}: the gain map's offset"
        );
    }

    #[test]
    fn set_and_remove_xmp_keep_the_mpf_data_right() {
        for big in [true, false] {
            let jpeg = gain_map_jpeg_with_mpf(&[exif_segment()], &[], big);
            assert_mpf_right("the fixture", &jpeg);
            let set = set_xmp(&jpeg, PACKET).expect("the packet is set");
            assert_mpf_right(&format!("set, big-endian {big}"), &set);
            let replaced = set_xmp(&set, b"<a longer packet than before/>").expect("replaced");
            assert_mpf_right(&format!("replaced, big-endian {big}"), &replaced);
            let removed = remove_xmp(&set).expect("removed");
            assert_mpf_right(&format!("removed, big-endian {big}"), &removed);
            assert_eq!(removed, jpeg, "removing gives the file back");
        }
    }

    #[test]
    fn an_xmp_segment_after_mpf_is_left_alone() {
        let late = xmp_segment(b"<late/>");
        let jpeg = gain_map_jpeg_with_mpf(&[exif_segment()], &[late], true);
        let removed = remove_xmp(&jpeg).expect("removed");
        assert_eq!(
            removed, jpeg,
            "nothing before MPF to remove; the late one stays"
        );
        let set = set_xmp(&jpeg, PACKET).expect("set");
        assert_mpf_right("set with a late segment", &set);
        let late_kept = base_segments(&set)
            .into_iter()
            .filter(is_xmp)
            .any(|s| s.1.ends_with(b"<late/>"));
        assert!(late_kept, "the segment after MPF stays");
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
