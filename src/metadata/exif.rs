//! A minimal EXIF (TIFF) reader: the source's DPI from the EXIF resolution
//! that libvips' WebP and AVIF loaders ignore (REQ-META-006, LV-22), and the
//! checks of the tests (REQ-META-002, 004, 007).

use crate::{Error, Result};

/// TIFF tags the reader looks at.
const ORIENTATION: u16 = 0x0112;
const X_RESOLUTION: u16 = 0x011A;
const RESOLUTION_UNIT: u16 = 0x0128;
const EXIF_POINTER: u16 = 0x8769;
const GPS_POINTER: u16 = 0x8825;
const INTEROP_POINTER: u16 = 0xA005;

/// One entry, reduced to what the core needs: its first value.
#[derive(Debug)]
struct Entry {
    tag: u16,
    /// The first value of a BYTE, SHORT or LONG entry.
    integer: Option<u32>,
    /// The first value of a RATIONAL entry.
    rational: Option<(u32, u32)>,
}

/// The entries of an EXIF block: IFD0, the EXIF IFD, the GPS IFD and IFD1.
#[derive(Debug)]
pub struct Exif {
    /// IFD0 and the EXIF IFD.
    entries: Vec<Entry>,
    gps: bool,
    thumbnail: bool,
}

/// A TIFF byte stream with its byte order; every read checks the bounds.
struct Tiff<'a> {
    data: &'a [u8],
    big: bool,
}

impl Tiff<'_> {
    fn bytes<const N: usize>(&self, at: usize) -> Result<[u8; N]> {
        at.checked_add(N)
            .and_then(|end| self.data.get(at..end))
            .and_then(|b| b.try_into().ok())
            .ok_or_else(|| Error::Damaged("EXIF: an offset is outside the data".into()))
    }

    fn u16(&self, at: usize) -> Result<u16> {
        let b = self.bytes::<2>(at)?;
        Ok(if self.big {
            u16::from_be_bytes(b)
        } else {
            u16::from_le_bytes(b)
        })
    }

    fn u32(&self, at: usize) -> Result<u32> {
        let b = self.bytes::<4>(at)?;
        Ok(if self.big {
            u32::from_be_bytes(b)
        } else {
            u32::from_le_bytes(b)
        })
    }

    /// The entries of the IFD at `offset`, and the offset of the next IFD.
    fn ifd(&self, offset: u32) -> Result<(Vec<Entry>, u32)> {
        let at = offset as usize;
        let count = usize::from(self.u16(at)?);
        let mut entries = Vec::with_capacity(count);
        for i in 0..count {
            let e = at + 2 + i * 12;
            let tag = self.u16(e)?;
            let typ = self.u16(e + 2)?;
            let n = self.u32(e + 4)? as usize;
            let unit: usize = match typ {
                1 | 2 | 6 | 7 => 1,
                3 | 8 => 2,
                4 | 9 | 11 => 4,
                5 | 10 | 12 => 8,
                _ => 0,
            };
            // The first value is inline when the whole value fits in 4 bytes.
            let first = if unit == 0 || n == 0 {
                None
            } else if unit.saturating_mul(n) <= 4 {
                Some(e + 8)
            } else {
                Some(self.u32(e + 8)? as usize)
            };
            let (mut integer, mut rational) = (None, None);
            if let Some(v) = first {
                match typ {
                    1 => integer = Some(u32::from(self.bytes::<1>(v)?[0])),
                    3 => integer = Some(u32::from(self.u16(v)?)),
                    4 => integer = Some(self.u32(v)?),
                    5 => rational = Some((self.u32(v)?, self.u32(v + 4)?)),
                    _ => {}
                }
            }
            entries.push(Entry {
                tag,
                integer,
                rational,
            });
        }
        let next = self.u32(at + 2 + count * 12)?;
        Ok((entries, next))
    }
}

impl Exif {
    /// From a libvips `exif-data` blob (with or without the `Exif\0\0` header).
    pub fn parse(data: &[u8]) -> Result<Exif> {
        let data = data.strip_prefix(b"Exif\0\0").unwrap_or(data);
        let big = match data.get(..4) {
            Some(b"II*\0") => false,
            Some(b"MM\0*") => true,
            _ => return Err(Error::Damaged("EXIF: not a TIFF header".into())),
        };
        let tiff = Tiff { data, big };
        let (mut entries, next) = tiff.ifd(tiff.u32(4)?)?;

        let pointer = |entries: &[Entry], tag: u16| {
            entries
                .iter()
                .find(|e| e.tag == tag)
                .and_then(|e| e.integer)
        };
        // The sub-IFDs are read on a best-effort basis: a broken one doesn't
        // lose IFD0's resolution and orientation. A pointer that is there
        // counts as the kind being there (GPS, a thumbnail), so that the
        // checks never miss one.
        let gps = pointer(&entries, GPS_POINTER).is_some();
        if let Some(offset) = pointer(&entries, EXIF_POINTER)
            && let Ok((exif, _)) = tiff.ifd(offset)
        {
            entries.extend(exif);
        }
        let thumbnail = next != 0;
        Ok(Exif {
            entries,
            gps,
            thumbnail,
        })
    }

    fn find(&self, tag: u16) -> Option<&Entry> {
        self.entries.iter().find(|e| e.tag == tag)
    }

    /// DPI from XResolution, YResolution and ResolutionUnit (inch or cm).
    pub fn dpi(&self) -> Option<f64> {
        let (n, d) = self.find(X_RESOLUTION)?.rational?;
        // No resolution, rather than a DPI of 0 or infinity.
        if n == 0 || d == 0 {
            return None;
        }
        let per_unit = f64::from(n) / f64::from(d);
        // The TIFF default unit is the inch.
        match self
            .find(RESOLUTION_UNIT)
            .and_then(|e| e.integer)
            .unwrap_or(2)
        {
            2 => Some(per_unit),
            3 => Some(per_unit * 2.54),
            _ => None,
        }
    }

    pub fn orientation(&self) -> Option<u16> {
        self.find(ORIENTATION)?
            .integer
            .and_then(|v| u16::try_from(v).ok())
    }

    pub fn has_gps(&self) -> bool {
        self.gps
    }

    pub fn has_thumbnail(&self) -> bool {
        self.thumbnail
    }

    /// Tag numbers in IFD0 and the EXIF IFD (without the pointer tags
    /// 0x8769, 0x8825 and 0xA005), for the tests' "only these".
    pub fn tags(&self) -> Vec<u16> {
        self.entries
            .iter()
            .map(|e| e.tag)
            .filter(|t| ![EXIF_POINTER, GPS_POINTER, INTEROP_POINTER].contains(t))
            .collect()
    }

    /// A SHORT or LONG tag's first value in IFD0 or the EXIF IFD, such as
    /// ColorSpace (0xA001) or PixelXDimension (0xA002).
    pub fn value(&self, tag: u16) -> Option<u32> {
        self.find(tag)?.integer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Error;

    /// The EXIF blob libvips reads from a sample.
    fn sample_exif(path: &str) -> Vec<u8> {
        crate::init().expect("libvips starts");
        let file = crate::check::samples_dir().join(path);
        let image =
            rs_vips::VipsImage::new_from_file(file.to_str().expect("utf-8 path")).expect("opens");
        crate::vips::blob(&image, "exif-data").expect("the sample has EXIF")
    }

    type Entry = (u16, u16, u32, [u8; 4]);

    /// An IFD: entries are (tag, type, count, 4 bytes of value or offset).
    fn ifd(big: bool, entries: &[Entry], next: u32) -> Vec<u8> {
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
        let mut out = u16b(entries.len() as u16).to_vec();
        for (tag, typ, count, value) in entries {
            out.extend(u16b(*tag));
            out.extend(u16b(*typ));
            out.extend(u32b(*count));
            out.extend(value);
        }
        out.extend(u32b(next));
        out
    }

    struct Spec {
        big: bool,
        /// (numerator, denominator) for XResolution and YResolution.
        resolution: Option<(u32, u32)>,
        unit: Option<u16>,
        orientation: Option<u16>,
        gps: bool,
        thumbnail: bool,
        /// ColorSpace and PixelXDimension in the EXIF IFD (and a pointer).
        exif_ifd: bool,
    }

    /// A small TIFF with the parts the spec asks for, in either byte order.
    fn tiff(s: &Spec) -> Vec<u8> {
        let big = s.big;
        let u16b = |v: u16| {
            let b = if big {
                v.to_be_bytes()
            } else {
                v.to_le_bytes()
            };
            [b[0], b[1], 0, 0]
        };
        let u32b = |v: u32| {
            if big {
                v.to_be_bytes()
            } else {
                v.to_le_bytes()
            }
        };
        let n0 = s.resolution.map_or(0, |_| 2)
            + usize::from(s.unit.is_some())
            + usize::from(s.orientation.is_some())
            + usize::from(s.exif_ifd)
            + usize::from(s.gps);
        let ifd0_len = 2 + 12 * n0 + 4;
        let rationals = 8 + ifd0_len;
        let rat_len = if s.resolution.is_some() { 16 } else { 0 };
        let exif_at = rationals + rat_len;
        let exif_len = if s.exif_ifd { 2 + 36 + 4 } else { 0 };
        let gps_at = exif_at + exif_len;
        let gps_len = if s.gps { 2 + 12 + 4 } else { 0 };
        let ifd1_at = gps_at + gps_len;

        let mut e: Vec<Entry> = Vec::new();
        if let Some(o) = s.orientation {
            e.push((0x0112, 3, 1, u16b(o)));
        }
        if s.resolution.is_some() {
            e.push((0x011A, 5, 1, u32b(rationals as u32)));
            e.push((0x011B, 5, 1, u32b(rationals as u32 + 8)));
        }
        if let Some(u) = s.unit {
            e.push((0x0128, 3, 1, u16b(u)));
        }
        if s.exif_ifd {
            e.push((0x8769, 4, 1, u32b(exif_at as u32)));
        }
        if s.gps {
            e.push((0x8825, 4, 1, u32b(gps_at as u32)));
        }
        let mut out = if big {
            b"MM\0*".to_vec()
        } else {
            b"II*\0".to_vec()
        };
        out.extend(u32b(8));
        out.extend(ifd(big, &e, if s.thumbnail { ifd1_at as u32 } else { 0 }));
        if let Some((n, d)) = s.resolution {
            for _ in 0..2 {
                out.extend(u32b(n));
                out.extend(u32b(d));
            }
        }
        if s.exif_ifd {
            out.extend(ifd(
                big,
                &[
                    (0xA001, 3, 1, u16b(1)),
                    (0xA002, 4, 1, u32b(640)),
                    (0xA005, 4, 1, u32b(0)),
                ],
                0,
            ));
        }
        if s.gps {
            out.extend(ifd(big, &[(0x0000, 1, 4, [2, 3, 0, 0])], 0));
        }
        if s.thumbnail {
            out.extend(ifd(big, &[(0x0103, 3, 1, u16b(6))], 0));
        }
        out
    }

    fn spec(big: bool) -> Spec {
        Spec {
            big,
            resolution: Some((300, 1)),
            unit: Some(2),
            orientation: Some(6),
            gps: true,
            thumbnail: true,
            exif_ifd: true,
        }
    }

    #[test]
    fn ac_meta_006_s6_exif_reads_240_dpi() {
        let exif = Exif::parse(&sample_exif("lr/sample-sdr.jpg")).expect("parses");
        assert_eq!(exif.dpi(), Some(240.0));
    }

    #[test]
    fn ac_meta_006_s10_rotated_has_orientation_6_and_gps() {
        let exif = Exif::parse(&sample_exif("generated/android2-rotated.jpg")).expect("parses");
        assert_eq!(exif.orientation(), Some(6));
        assert!(exif.has_gps());
    }

    #[test]
    fn ac_meta_007_s10_has_an_exif_thumbnail() {
        let exif = Exif::parse(&sample_exif("android2.jpg")).expect("parses");
        assert!(exif.has_thumbnail());
    }

    #[test]
    fn ac_meta_007_s8_exif_parses() {
        let exif = Exif::parse(&sample_exif("android.jpg")).expect("parses");
        assert!(!exif.tags().is_empty());
    }

    #[test]
    fn exif_header_is_optional() {
        let blob = tiff(&spec(false));
        let mut with_header = b"Exif\0\0".to_vec();
        with_header.extend(&blob);
        let a = Exif::parse(&blob).expect("parses without header");
        let b = Exif::parse(&with_header).expect("parses with header");
        assert_eq!(a.dpi(), Some(300.0));
        assert_eq!(b.dpi(), Some(300.0));
    }

    #[test]
    fn exif_reads_both_byte_orders() {
        for big in [false, true] {
            let exif = Exif::parse(&tiff(&spec(big))).expect("parses");
            assert_eq!(exif.dpi(), Some(300.0), "big-endian: {big}");
            assert_eq!(exif.orientation(), Some(6));
            assert!(exif.has_gps());
            assert!(exif.has_thumbnail());
            assert_eq!(exif.value(0xA001), Some(1));
            assert_eq!(exif.value(0xA002), Some(640));
            assert_eq!(exif.value(0x9999), None);
        }
    }

    #[test]
    fn exif_tags_leave_out_pointers() {
        let exif = Exif::parse(&tiff(&spec(true))).expect("parses");
        let mut tags = exif.tags();
        tags.sort_unstable();
        assert_eq!(tags, vec![0x0112, 0x011A, 0x011B, 0x0128, 0xA001, 0xA002]);
    }

    #[test]
    fn exif_without_gps_or_thumbnail() {
        let s = Spec {
            gps: false,
            thumbnail: false,
            ..spec(false)
        };
        let exif = Exif::parse(&tiff(&s)).expect("parses");
        assert!(!exif.has_gps());
        assert!(!exif.has_thumbnail());
    }

    #[test]
    fn exif_dpi_units() {
        let cm = Spec {
            resolution: Some((118, 1)),
            unit: Some(3),
            ..spec(false)
        };
        let dpi = Exif::parse(&tiff(&cm)).expect("parses").dpi().expect("dpi");
        assert!((dpi - 299.72).abs() < 0.01, "{dpi}");

        let default_unit = Spec {
            unit: None,
            ..spec(true)
        };
        assert_eq!(
            Exif::parse(&tiff(&default_unit)).expect("parses").dpi(),
            Some(300.0)
        );

        let none = Spec {
            unit: Some(1),
            ..spec(false)
        };
        assert_eq!(Exif::parse(&tiff(&none)).expect("parses").dpi(), None);

        let no_resolution = Spec {
            resolution: None,
            ..spec(false)
        };
        assert_eq!(
            Exif::parse(&tiff(&no_resolution)).expect("parses").dpi(),
            None
        );
    }

    #[test]
    fn exif_dpi_of_a_zero_resolution_is_none() {
        let zero = Spec {
            resolution: Some((0, 1)),
            ..spec(false)
        };
        assert_eq!(Exif::parse(&tiff(&zero)).expect("parses").dpi(), None);
    }

    /// Points an IFD0 pointer (or, with `tag` None, the link to IFD1) past
    /// the end of the data.
    fn break_pointer(blob: &mut [u8], big: bool, tag: Option<u16>) {
        let u16r = |b: &[u8], o: usize| {
            let v = [b[o], b[o + 1]];
            if big {
                u16::from_be_bytes(v)
            } else {
                u16::from_le_bytes(v)
            }
        };
        let far = if big {
            0xFFFF_FF00u32.to_be_bytes()
        } else {
            0xFFFF_FF00u32.to_le_bytes()
        };
        let count = usize::from(u16r(blob, 8));
        let at = match tag {
            Some(tag) => {
                (0..count)
                    .map(|i| 10 + 12 * i)
                    .find(|e| u16r(blob, *e) == tag)
                    .expect("the pointer")
                    + 8
            }
            None => 10 + 12 * count,
        };
        blob[at..at + 4].copy_from_slice(&far);
    }

    #[test]
    fn a_broken_sub_ifd_keeps_ifd0() {
        for big in [false, true] {
            for (what, tag) in [
                ("GPS", Some(GPS_POINTER)),
                ("EXIF", Some(EXIF_POINTER)),
                ("IFD1", None),
            ] {
                let mut blob = tiff(&spec(big));
                break_pointer(&mut blob, big, tag);
                let exif =
                    Exif::parse(&blob).unwrap_or_else(|e| panic!("a broken {what} pointer: {e}"));
                assert_eq!(exif.dpi(), Some(300.0), "{what}, big-endian {big}");
                assert_eq!(exif.orientation(), Some(6), "{what}, big-endian {big}");
                // The pointer is there, so the kind counts as present.
                assert!(exif.has_gps(), "{what}: GPS");
                assert!(exif.has_thumbnail(), "{what}: thumbnail");
            }
        }
    }

    #[test]
    fn exif_truncated_or_garbage_is_damaged() {
        let blob = tiff(&spec(false));
        for len in [0, 3, 8, 12, blob.len() / 2, blob.len() - 1] {
            // Never panics; either parses what is there or says damaged.
            if let Err(e) = Exif::parse(&blob[..len]) {
                assert!(matches!(e, Error::Damaged(_)), "{len}: {e}");
            }
        }
        assert!(matches!(Exif::parse(&blob[..12]), Err(Error::Damaged(_))));
        assert!(matches!(
            Exif::parse(b"not a tiff at all"),
            Err(Error::Damaged(_))
        ));
    }
}
