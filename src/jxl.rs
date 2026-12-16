//! A reader for the JPEG XL header, up to the tone mapping fields of the
//! image metadata, for the intensity target libvips doesn't expose (LV-11).

use crate::Error;

/// The container's signature box, `JXL ` with its fixed content.
const CONTAINER_SIGNATURE: [u8; 12] = [0, 0, 0, 12, b'J', b'X', b'L', b' ', 0x0D, 0x0A, 0x87, 0x0A];

/// The intensity target in nits from a JPEG XL file's header (bare
/// codestream, or the ISO BMFF container with `jxlc` or `jxlp` boxes).
/// `None` when the image metadata (or its tone mapping bundle) is
/// all_default, i.e. the file carries no tone mapping fields.
/// A file that isn't JPEG XL, or a truncated or malformed header, is
/// `Err(Error::Damaged(reason))`, never a panic.
pub fn intensity_target(bytes: &[u8]) -> crate::Result<Option<f64>> {
    let codestream = if bytes.starts_with(&[0xFF, 0x0A]) {
        std::borrow::Cow::Borrowed(bytes)
    } else if bytes.starts_with(&CONTAINER_SIGNATURE) {
        std::borrow::Cow::Owned(codestream_from_boxes(bytes)?)
    } else {
        return Err(damaged("not a JPEG XL file"));
    };
    let mut bits = Bits::new(&codestream);
    bits.read(16)?; // the signature
    read_intensity_target(&mut bits)
}

fn damaged(reason: &str) -> Error {
    Error::Damaged(format!("JPEG XL header: {reason}"))
}

/// The codestream bytes of all `jxlc` and `jxlp` boxes, in file order.
/// A box that runs past the end of the file is cut there, and a box cut off
/// before its body starts is left out: whether the header is complete is
/// for the bit reader to say.
fn codestream_from_boxes(bytes: &[u8]) -> crate::Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos < bytes.len() {
        let Some(head) = bytes.get(pos..pos + 8) else {
            break;
        };
        let size32 = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);
        let kind = [head[4], head[5], head[6], head[7]];
        let (header_len, size) = match size32 {
            0 => (8, (bytes.len() - pos) as u64),
            1 => {
                let Some(large) = bytes.get(pos + 8..pos + 16) else {
                    break;
                };
                let mut be = [0u8; 8];
                be.copy_from_slice(large);
                (16, u64::from_be_bytes(be))
            }
            n => (8, u64::from(n)),
        };
        if size < header_len as u64 {
            return Err(damaged("box smaller than its header"));
        }
        let end = usize::try_from(size)
            .ok()
            .and_then(|s| pos.checked_add(s))
            .map_or(bytes.len(), |e| e.min(bytes.len()));
        let body = bytes.get(pos + header_len..end).unwrap_or(&[]);
        match &kind {
            b"jxlc" => out.extend_from_slice(body),
            b"jxlp" => match body.get(4..) {
                Some(part) => out.extend_from_slice(part),
                // Cut off by the end of the file before its index ends.
                None if end == bytes.len() => {}
                None => return Err(damaged("short jxlp box")),
            },
            _ => {}
        }
        if end >= bytes.len() {
            break;
        }
        pos = end;
    }
    if out.is_empty() {
        return Err(damaged("no codestream"));
    }
    Ok(out)
}

/// A little-endian bit reader (ISO/IEC 18181-1, 6.2): the first bit read is
/// the least significant bit of the first byte.
struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}

/// How a `U32` field's selector picks its value.
enum U32Dist {
    Val(u32),
    Bits(u32),
    BitsOffset(u32, u32),
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Bits { data, pos: 0 }
    }

    fn read(&mut self, n: u32) -> crate::Result<u64> {
        let mut value = 0u64;
        for i in 0..n {
            let byte = self
                .data
                .get(self.pos / 8)
                .ok_or_else(|| damaged("the header is truncated"))?;
            value |= u64::from((byte >> (self.pos % 8)) & 1) << i;
            self.pos += 1;
        }
        Ok(value)
    }

    fn bool(&mut self) -> crate::Result<bool> {
        Ok(self.read(1)? == 1)
    }

    fn u32(&mut self, dists: [U32Dist; 4]) -> crate::Result<u64> {
        let selector = self.read(2)? as usize;
        match dists[selector] {
            U32Dist::Val(v) => Ok(u64::from(v)),
            U32Dist::Bits(n) => self.read(n),
            U32Dist::BitsOffset(n, offset) => Ok(self.read(n)? + u64::from(offset)),
        }
    }

    /// An `Enum` field.
    fn enumeration(&mut self) -> crate::Result<u64> {
        self.u32([
            U32Dist::Val(0),
            U32Dist::Val(1),
            U32Dist::BitsOffset(4, 2),
            U32Dist::BitsOffset(6, 18),
        ])
    }

    /// An `F16` field: IEEE half precision, without infinity and NaN.
    fn f16(&mut self) -> crate::Result<f64> {
        let raw = self.read(16)?;
        let sign = if raw >> 15 == 1 { -1.0 } else { 1.0 };
        let exponent = ((raw >> 10) & 31) as i32;
        let mantissa = (raw & 1023) as f64;
        if exponent == 31 {
            return Err(damaged("an infinite or NaN number"));
        }
        Ok(if exponent == 0 {
            sign * mantissa / 1024.0 * 2f64.powi(-14)
        } else {
            sign * (1.0 + mantissa / 1024.0) * 2f64.powi(exponent - 15)
        })
    }
}

/// SizeHeader (the image's and the intrinsic size's).
fn skip_size_header(bits: &mut Bits) -> crate::Result<()> {
    let small = bits.bool()?;
    if small {
        bits.read(5)?;
    } else {
        bits.u32([
            U32Dist::BitsOffset(9, 1),
            U32Dist::BitsOffset(13, 1),
            U32Dist::BitsOffset(18, 1),
            U32Dist::BitsOffset(30, 1),
        ])?;
    }
    let ratio = bits.read(3)?;
    if ratio == 0 {
        if small {
            bits.read(5)?;
        } else {
            bits.u32([
                U32Dist::BitsOffset(9, 1),
                U32Dist::BitsOffset(13, 1),
                U32Dist::BitsOffset(18, 1),
                U32Dist::BitsOffset(30, 1),
            ])?;
        }
    }
    Ok(())
}

fn skip_preview_header(bits: &mut Bits) -> crate::Result<()> {
    let div8 = bits.bool()?;
    let dists = || {
        if div8 {
            [
                U32Dist::Val(16),
                U32Dist::Val(32),
                U32Dist::BitsOffset(5, 1),
                U32Dist::BitsOffset(9, 33),
            ]
        } else {
            [
                U32Dist::BitsOffset(6, 1),
                U32Dist::BitsOffset(8, 65),
                U32Dist::BitsOffset(10, 321),
                U32Dist::BitsOffset(12, 1345),
            ]
        }
    };
    bits.u32(dists())?;
    if bits.read(3)? == 0 {
        bits.u32(dists())?;
    }
    Ok(())
}

fn skip_animation_header(bits: &mut Bits) -> crate::Result<()> {
    bits.u32([
        U32Dist::Val(100),
        U32Dist::Val(1000),
        U32Dist::BitsOffset(10, 1),
        U32Dist::BitsOffset(30, 1),
    ])?;
    bits.u32([
        U32Dist::Val(1),
        U32Dist::Val(1001),
        U32Dist::BitsOffset(8, 1),
        U32Dist::BitsOffset(10, 1),
    ])?;
    bits.u32([
        U32Dist::Val(0),
        U32Dist::Bits(3),
        U32Dist::Bits(16),
        U32Dist::Bits(32),
    ])?;
    bits.bool()?; // have_timecodes
    Ok(())
}

fn skip_bit_depth(bits: &mut Bits) -> crate::Result<()> {
    if bits.bool()? {
        bits.u32([
            U32Dist::Val(32),
            U32Dist::Val(16),
            U32Dist::Val(24),
            U32Dist::BitsOffset(6, 1),
        ])?;
        bits.read(4)?; // exp_bits_minus_one
    } else {
        bits.u32([
            U32Dist::Val(8),
            U32Dist::Val(10),
            U32Dist::Val(12),
            U32Dist::BitsOffset(6, 1),
        ])?;
    }
    Ok(())
}

fn skip_extra_channel_info(bits: &mut Bits) -> crate::Result<()> {
    if bits.bool()? {
        return Ok(()); // all_default
    }
    let kind = bits.enumeration()?;
    skip_bit_depth(bits)?;
    bits.u32([
        U32Dist::Val(0),
        U32Dist::Val(3),
        U32Dist::Val(4),
        U32Dist::BitsOffset(3, 1),
    ])?; // dim_shift
    let name_len = bits.u32([
        U32Dist::Val(0),
        U32Dist::Bits(4),
        U32Dist::BitsOffset(5, 16),
        U32Dist::BitsOffset(10, 48),
    ])?;
    for _ in 0..name_len {
        bits.read(8)?;
    }
    match kind {
        0 => {
            bits.bool()?; // alpha_associated
        }
        2 => {
            for _ in 0..4 {
                bits.f16()?; // spot_color
            }
        }
        5 => {
            bits.u32([
                U32Dist::Val(1),
                U32Dist::Bits(2),
                U32Dist::BitsOffset(4, 3),
                U32Dist::BitsOffset(8, 19),
            ])?; // cfa_channel
        }
        _ => {}
    }
    Ok(())
}

/// A custom chromaticity: two signed `U32` coordinates.
fn skip_custom_xy(bits: &mut Bits) -> crate::Result<()> {
    for _ in 0..2 {
        bits.u32([
            U32Dist::Bits(19),
            U32Dist::BitsOffset(19, 524_288),
            U32Dist::BitsOffset(20, 1_048_576),
            U32Dist::BitsOffset(21, 2_097_152),
        ])?;
    }
    Ok(())
}

fn skip_colour_encoding(bits: &mut Bits) -> crate::Result<()> {
    if bits.bool()? {
        return Ok(()); // all_default
    }
    let want_icc = bits.bool()?;
    let colour_space = bits.enumeration()?;
    if !want_icc {
        let xyb = colour_space == 2;
        let grey = colour_space == 1;
        if !xyb && bits.enumeration()? == 2 {
            skip_custom_xy(bits)?; // custom white point
        }
        if !xyb && !grey && bits.enumeration()? == 2 {
            for _ in 0..3 {
                skip_custom_xy(bits)?; // custom primaries
            }
        }
        // The transfer function is implicit for XYB.
        if !xyb {
            if bits.bool()? {
                bits.read(24)?; // gamma
            } else {
                bits.enumeration()?; // transfer function
            }
        }
        bits.enumeration()?; // rendering intent
    }
    Ok(())
}

/// The image metadata up to the tone mapping bundle, whose intensity
/// target is returned (LV-11).
fn read_intensity_target(bits: &mut Bits) -> crate::Result<Option<f64>> {
    skip_size_header(bits)?;
    if bits.bool()? {
        return Ok(None); // all_default image metadata
    }
    let extra_fields = bits.bool()?;
    if extra_fields {
        bits.read(3)?; // orientation
        if bits.bool()? {
            skip_size_header(bits)?; // intrinsic size
        }
        if bits.bool()? {
            skip_preview_header(bits)?;
        }
        if bits.bool()? {
            skip_animation_header(bits)?;
        }
    }
    skip_bit_depth(bits)?;
    bits.bool()?; // modular_16bit_buffer_sufficient
    let extra_channels = bits.u32([
        U32Dist::Val(0),
        U32Dist::Val(1),
        U32Dist::BitsOffset(4, 2),
        U32Dist::BitsOffset(12, 1),
    ])?;
    for _ in 0..extra_channels {
        skip_extra_channel_info(bits)?;
    }
    bits.bool()?; // xyb_encoded
    skip_colour_encoding(bits)?;
    // The tone mapping bundle is only in the header with extra_fields.
    if !extra_fields || bits.bool()? {
        return Ok(None); // all_default tone mapping
    }
    Ok(Some(bits.f16()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Error;
    use rs_vips::VipsImage;
    use rs_vips::enums::Interpretation;
    use rs_vips::voption::{Setter, VOption};

    fn sample(path: &str) -> Vec<u8> {
        std::fs::read(crate::check::samples_dir().join(path)).expect("sample exists")
    }

    /// The bare codestream inside an ISO BMFF container (test helper, kept
    /// separate from the code under test): `jxlc` content, or the `jxlp`
    /// contents without their 4-byte indexes.
    fn codestream_of(bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut pos = 0usize;
        while pos + 8 <= bytes.len() {
            let size = u32::from_be_bytes(bytes[pos..pos + 4].try_into().unwrap()) as usize;
            let kind = &bytes[pos + 4..pos + 8];
            let end = if size == 0 { bytes.len() } else { pos + size };
            let body = &bytes[pos + 8..end];
            match kind {
                b"jxlc" => out.extend_from_slice(body),
                b"jxlp" => out.extend_from_slice(&body[4..]),
                _ => {}
            }
            pos = end;
        }
        out
    }

    /// A container whose codestream is split over `jxlp` boxes of `chunk`
    /// bytes each.
    fn with_jxlp_boxes(codestream: &[u8], chunk: usize) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&[0, 0, 0, 12, b'J', b'X', b'L', b' ', 0x0D, 0x0A, 0x87, 0x0A]);
        let parts: Vec<&[u8]> = codestream.chunks(chunk).collect();
        for (i, part) in parts.iter().enumerate() {
            let last = i + 1 == parts.len();
            let index = i as u32 | if last { 0x8000_0000 } else { 0 };
            out.extend_from_slice(&(part.len() as u32 + 12).to_be_bytes());
            out.extend_from_slice(b"jxlp");
            out.extend_from_slice(&index.to_be_bytes());
            out.extend_from_slice(part);
        }
        out
    }

    #[test]
    fn a_box_cut_off_after_a_complete_header_is_ignored() {
        let mut bytes = with_jxlp_boxes(&codestream_of(&sample("lr/sample.jxl")), 4096);
        // A last box that says 100 bytes, cut off after its 2-byte body.
        bytes.extend_from_slice(&100u32.to_be_bytes());
        bytes.extend_from_slice(b"jxlp");
        bytes.extend_from_slice(&[0, 0]);
        let nits = intensity_target(&bytes).unwrap().unwrap();
        assert!((nits - 704.0).abs() < 0.5, "{nits}");
        // And a box header itself cut off.
        bytes.truncate(bytes.len() - 7);
        let nits = intensity_target(&bytes).unwrap().unwrap();
        assert!((nits - 704.0).abs() < 0.5, "{nits}");
    }

    fn saved_jxl(stonits: Option<f64>) -> Vec<u8> {
        crate::init().unwrap();
        let data: Vec<f32> = (0..16 * 16 * 3).map(|i| (i % 7) as f32 / 7.0).collect();
        let image = crate::vips::from_floats(&data, 16, 16, 3, Interpretation::Scrgb).unwrap();
        let image = image
            .linear(&[255.0], &[0.0])
            .unwrap()
            .cast(rs_vips::enums::BandFormat::Uchar)
            .unwrap();
        let mut image: VipsImage =
            crate::vips::with_interpretation(&image, Interpretation::Srgb).unwrap();
        if let Some(n) = stonits {
            image.set_double("stonits", n).unwrap();
        }
        image
            .jxlsave_buffer_with_opts(VOption::new().set("lossless", true))
            .unwrap()
    }

    #[test]
    fn s4_reads_704_nits() {
        let nits = intensity_target(&sample("lr/sample.jxl")).unwrap().unwrap();
        assert!((nits - 704.0).abs() < 0.5, "{nits}");
    }

    #[test]
    fn s13_reads_604_nits() {
        let nits = intensity_target(&sample("lr/sample-large.jxl"))
            .unwrap()
            .unwrap();
        assert!((nits - 604.0).abs() < 0.5, "{nits}");
    }

    #[test]
    fn a_file_written_with_stonits_reads_that_value() {
        let nits = intensity_target(&saved_jxl(Some(500.0))).unwrap().unwrap();
        assert!((nits - 500.0).abs() < 0.5, "{nits}");
    }

    #[test]
    fn a_file_without_tone_mapping_fields_reads_none() {
        assert_eq!(intensity_target(&saved_jxl(None)).unwrap(), None);
    }

    #[test]
    fn custom_primaries_read_their_intensity_target() {
        // S12 PQ in DaVinci Wide Gamut: custom white point and primaries.
        let nits = intensity_target(&sample("generated/davinci-wg-pq.jxl"))
            .unwrap()
            .unwrap();
        assert!((nits - 704.0).abs() < 0.5, "{nits}");
    }

    #[test]
    fn an_sdr_file_with_custom_primaries_reads_none() {
        assert_eq!(
            intensity_target(&sample("generated/prophoto-sdr.jxl")).unwrap(),
            None
        );
    }

    #[test]
    fn a_bare_codestream_reads_the_same_as_its_container() {
        // S4's container, with its codestream taken out of the box.
        let bare = codestream_of(&sample("lr/sample.jxl"));
        assert!(bare.starts_with(&[0xFF, 0x0A]));
        let nits = intensity_target(&bare).unwrap().unwrap();
        assert!((nits - 704.0).abs() < 0.5, "{nits}");
    }

    #[test]
    fn a_header_spread_over_jxlp_boxes_is_read() {
        let bare = codestream_of(&sample("lr/sample.jxl"));
        let boxed = with_jxlp_boxes(&bare, 5);
        let nits = intensity_target(&boxed).unwrap().unwrap();
        assert!((nits - 704.0).abs() < 0.5, "{nits}");
    }

    #[test]
    fn a_truncated_header_is_damaged_not_a_panic() {
        let bytes = sample("lr/sample.jxl");
        for len in [0, 1, 2, 5, 11, 12, 20, 30, 40] {
            let result = intensity_target(&bytes[..len.min(bytes.len())]);
            assert!(matches!(result, Err(Error::Damaged(_))), "length {len}");
        }
        let bare = codestream_of(&bytes);
        for len in 0..bare.len().min(12) {
            let result = intensity_target(&bare[..len]);
            assert!(
                matches!(result, Err(Error::Damaged(_))),
                "bare length {len}"
            );
        }
    }

    #[test]
    fn random_bytes_are_damaged_not_a_panic() {
        let mut state = 0x1234_5678_u32;
        for round in 0..50 {
            let bytes: Vec<u8> = (0..64 + round)
                .map(|_| {
                    state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (state >> 24) as u8
                })
                .collect();
            // Any result is fine as long as it returns.
            let _ = intensity_target(&bytes);
        }
        let result = intensity_target(&[0x13; 64]);
        assert!(matches!(result, Err(Error::Damaged(_))));
    }

    #[test]
    fn a_png_is_damaged_not_a_panic() {
        let result = intensity_target(&sample("fh.png"));
        assert!(matches!(result, Err(Error::Damaged(_))));
    }
}
