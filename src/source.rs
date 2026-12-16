//! Reading source images: which files the core accepts (REQ-FMT-001), how
//! it recognises their colour encoding (REQ-FMT-002) and how it decodes them
//! into the working colour space (REQ-FMT-003), with the orientation applied
//! (REQ-META-005).

use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};

use rs_vips::VipsImage;
use rs_vips::enums::{BandFormat, FailOn, Interpretation};
use rs_vips::voption::{Setter, VOption};

use crate::colour::icc::{self, Standard};
use crate::colour::{self, Mat, Primaries};
use crate::vips;
use crate::{Error, Result};

/// The loaders a source may be opened with (REQ-FMT-001), in the order of
/// `ALLOWED_LOADERS` in `lib.rs`, their classes.
pub const LOADERS: &[&str] = &[
    "pngload", "jpegload", "uhdrload", "jxlload", "webpload", "heifload",
];

/// A source's transfer function, as recognised.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transfer {
    Srgb,
    /// BT.709's (or BT.601's) SDR curve, from CICP 1, 6, 14 or 15.
    Bt709,
    Pq,
    Hlg,
    /// Linear light (CICP 8, as libvips writes float JPEG XL).
    Linear,
    /// The ICC profile's own curve (Adobe RGB's gamma, ProPhoto's 1.8, …).
    Profile,
}

impl Transfer {
    fn from_cicp(code: i32) -> Option<Transfer> {
        Some(match code {
            13 => Transfer::Srgb,
            1 | 6 | 14 | 15 => Transfer::Bt709,
            16 => Transfer::Pq,
            18 => Transfer::Hlg,
            8 => Transfer::Linear,
            _ => return None,
        })
    }

    pub fn is_hdr(self) -> bool {
        matches!(self, Transfer::Pq | Transfer::Hlg | Transfer::Linear)
    }
}

impl fmt::Display for Transfer {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Transfer::Srgb => "sRGB",
            Transfer::Bt709 => "BT.709",
            Transfer::Pq => "PQ",
            Transfer::Hlg => "HLG",
            Transfer::Linear => "linear",
            Transfer::Profile => "the profile's",
        })
    }
}

/// A source's colour primaries, as recognised.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColourPrimaries {
    Srgb,
    DisplayP3,
    Bt2020,
    AdobeRgb,
    /// Any other primaries, from an ICC profile.
    Custom,
}

impl ColourPrimaries {
    fn from_cicp(code: i32) -> Option<ColourPrimaries> {
        Some(match code {
            1 => ColourPrimaries::Srgb,
            12 => ColourPrimaries::DisplayP3,
            9 => ColourPrimaries::Bt2020,
            _ => return None,
        })
    }

    fn from_standard(s: Standard) -> ColourPrimaries {
        match s {
            Standard::Srgb => ColourPrimaries::Srgb,
            Standard::DisplayP3 => ColourPrimaries::DisplayP3,
            Standard::Bt2020 => ColourPrimaries::Bt2020,
        }
    }

    fn of_profile(p: &icc::Profile) -> ColourPrimaries {
        [Standard::Srgb, Standard::DisplayP3, Standard::Bt2020]
            .into_iter()
            .find(|s| p.has_primaries(&s.primaries()))
            .map(ColourPrimaries::from_standard)
            .unwrap_or(if p.is_adobe_rgb() {
                ColourPrimaries::AdobeRgb
            } else {
                ColourPrimaries::Custom
            })
    }
}

impl fmt::Display for ColourPrimaries {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            ColourPrimaries::Srgb => "sRGB",
            ColourPrimaries::DisplayP3 => "Display P3",
            ColourPrimaries::Bt2020 => "BT.2020",
            ColourPrimaries::AdobeRgb => "Adobe RGB",
            ColourPrimaries::Custom => "custom",
        })
    }
}

/// Where the transfer function and primaries came from: the steps of
/// REQ-FMT-002 (D-2.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// 1: the `cicp-*` fields.
    Cicp = 1,
    /// 2: the `cicp` tag inside the ICC profile.
    IccCicpTag = 2,
    /// 3: the ICC profile itself.
    Icc = 3,
    /// 5: nothing, so sRGB. (Step 4, the gain map, is [`Encoding::gain_map`].)
    Default = 5,
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Step::Cicp => "CICP (step 1)",
            Step::IccCicpTag => "the ICC profile's cicp tag (step 2)",
            Step::Icc => "the ICC profile (step 3)",
            Step::Default => "nothing (step 5)",
        })
    }
}

/// What "keep the source's primaries" means for an SDR result
/// (REQ-FMT-005, REQ-FMT-006).
#[derive(Clone, Debug, PartialEq)]
pub enum Kept {
    /// sRGB, Display P3 or BT.2020 with the sRGB transfer function.
    Standard(Standard),
    /// The source's own ICC profile (Adobe RGB, custom primaries).
    Profile(Vec<u8>),
}

/// A source's colour encoding (REQ-FMT-002).
#[derive(Clone, Debug)]
pub struct Encoding {
    pub transfer: Transfer,
    pub primaries: ColourPrimaries,
    pub step: Step,
    /// Step 4: the source is a gain map JPEG; `transfer` and `primaries`
    /// are its base image's.
    pub gain_map: bool,
    /// The CICP primaries and transfer function codes the source is decoded
    /// with: steps 1 and 2, and standard ICC profiles.
    pub cicp: Option<(i32, i32)>,
    /// The source's ICC profile, parsed.
    pub profile: Option<icc::Profile>,
    /// The source's ICC profile matches this standard encoding.
    pub standard: Option<Standard>,
    /// What "keep" means for an SDR result.
    pub kept: Kept,
    /// Bits per channel: 8, 10, 12, 16 or 32 (float).
    pub bits: u32,
}

impl Encoding {
    /// PQ, HLG and linear sources, and gain map JPEGs, are HDR (REQ-FMT-002).
    pub fn is_hdr(&self) -> bool {
        self.gain_map || self.transfer.is_hdr()
    }
}

/// An open source image.
pub struct Source {
    pub path: PathBuf,
    /// The libvips loader that opened it (`pngload`, …).
    pub loader: String,
    /// The image as loaded: not rotated, not decoded.
    pub image: VipsImage,
    pub encoding: Encoding,
}

/// The decoded image in the working colour space (D-2.1): `rgb` is 3-band
/// scRGB float, `alpha` (if any) 1-band float from 0 to 1. Upright.
#[derive(Clone)]
pub struct Working {
    pub rgb: VipsImage,
    pub alpha: Option<VipsImage>,
}

impl Working {
    pub fn width(&self) -> i32 {
        self.rgb.get_width()
    }

    pub fn height(&self) -> i32 {
        self.rgb.get_height()
    }
}

// ---------------------------------------------------------------- sniffing

/// What a file's first bytes say.
#[derive(Debug, PartialEq, Eq)]
enum Sniff {
    /// One of the supported formats (by name).
    Supported(&'static str),
    /// Another format the core recognises, by name.
    Other(&'static str),
    Unknown,
}

fn sniff(head: &[u8]) -> Sniff {
    let starts = |s: &[u8]| head.starts_with(s);
    if starts(b"\x89PNG\r\n\x1a\n") {
        return Sniff::Supported("PNG");
    }
    if starts(&[0xFF, 0xD8, 0xFF]) {
        return Sniff::Supported("JPEG");
    }
    if starts(&[0xFF, 0x0A]) || starts(b"\0\0\0\x0cJXL \r\n\x87\n") {
        return Sniff::Supported("JPEG XL");
    }
    if starts(b"RIFF") && head.get(8..12) == Some(b"WEBP") {
        return Sniff::Supported("WebP");
    }
    if head.get(4..8) == Some(b"ftyp") {
        let brand = head.get(8..12).unwrap_or_default();
        return match brand {
            b"avif" | b"avis" => Sniff::Supported("AVIF"),
            b"heic" | b"heix" | b"heim" | b"heis" | b"hevc" | b"hevx" | b"hevm" | b"hevs" => {
                Sniff::Other("HEIF (HEVC)")
            }
            // mif1/msf1 are either; heifload tells (`heif-compression`).
            b"mif1" | b"msf1" => Sniff::Supported("HEIF"),
            _ => Sniff::Other("an ISO media file (MP4, MOV, …)"),
        };
    }
    let other = [
        (&b"II*\0"[..], "TIFF"),
        (b"MM\0*", "TIFF"),
        (b"GIF87a", "GIF"),
        (b"GIF89a", "GIF"),
        (b"BM", "BMP"),
        (b"%PDF", "PDF"),
        (b"8BPS", "Photoshop (PSD)"),
        (b"\x76\x2f\x31\x01", "OpenEXR"),
        (b"#?RADIANCE", "Radiance HDR"),
        (b"#?RGBE", "Radiance HDR"),
        (b"\0\0\x01\0", "ICO"),
        (b"\0\0\0\x0cjP  ", "JPEG 2000"),
        (b"\xff\x4f\xff\x51", "JPEG 2000"),
        (b"<svg", "SVG"),
        (b"qoif", "QOI"),
    ];
    for (sig, name) in other {
        if starts(sig) {
            return Sniff::Other(name);
        }
    }
    let text = String::from_utf8_lossy(head);
    if text.trim_start().starts_with("<?xml") && text.contains("<svg") {
        return Sniff::Other("SVG");
    }
    if head.len() >= 2 && head[0] == b'P' && (b'1'..=b'7').contains(&head[1]) {
        return Sniff::Other("PNM");
    }
    Sniff::Unknown
}

const UNKNOWN: &str = "not an image in a supported format";

// ---------------------------------------------------------------- opening

impl Source {
    /// Opens a source image, decides whether it's supported, and recognises
    /// its colour encoding. Pixels are decoded lazily, by [`Source::decode`].
    pub fn open(path: &Path) -> Result<Source> {
        crate::init()?;
        let io = |e: std::io::Error| Error::Io {
            path: path.display().to_string(),
            source: e,
        };
        let mut head = Vec::with_capacity(64);
        std::fs::File::open(path)
            .map_err(io)?
            .take(64)
            .read_to_end(&mut head)
            .map_err(io)?;
        let sniffed = sniff(&head);
        if let Sniff::Other(name) = sniffed {
            return Err(Error::NotSupported(name.to_string()));
        }
        let name = path
            .to_str()
            .ok_or_else(|| Error::NotSupported("the file name isn't valid Unicode".into()))?;
        // libvips reads options from a file name's "[…]"; never let a name
        // pass any.
        if name.ends_with(']') {
            return Err(Error::NotSupported(
                "file names that end with ']' aren't supported".into(),
            ));
        }
        let class = vips::find_loader(name).ok_or_else(|| match sniffed {
            Sniff::Supported(format) => {
                Error::Damaged(format!("a {format} file libvips can't open"))
            }
            _ => Error::NotSupported(UNKNOWN.into()),
        })?;
        // The loader comes from its class, not from the image's `vips-loader`
        // field: libvips caches the image by file name, and decoding a gain
        // map JPEG's base image rewrites that field to `jpegload_buffer`.
        let loader = crate::ALLOWED_LOADERS
            .iter()
            .zip(LOADERS)
            .find(|(a, _)| class.starts_with(*a))
            .map(|(_, l)| (*l).to_string())
            .ok_or_else(|| Error::NotSupported(UNKNOWN.into()))?;
        let image = VipsImage::new_from_file_with_opts(
            name,
            VOption::new().set("fail_on", FailOn::Truncated as i32),
        )
        .map_err(|e| Error::Damaged(vips::take_error(&e.to_string())))?;
        if loader == "heifload" {
            // A HEIF with HEVC opens, and fails only when its pixels are
            // decoded (LV-12).
            match vips::string(&image, "heif-compression").as_deref() {
                Some("av1") => {}
                Some("hevc") => return Err(Error::NotSupported("HEIF (HEVC)".into())),
                Some(other) => return Err(Error::NotSupported(format!("HEIF ({other})"))),
                None => return Err(Error::NotSupported("HEIF".into())),
            }
        }
        let encoding = recognise(&image, &loader)?;
        Ok(Source {
            path: path.to_path_buf(),
            loader,
            image,
            encoding,
        })
    }

    /// The source's size after orientation (REQ-META-005).
    pub fn upright_size(&self) -> (i32, i32) {
        let (w, h) = (self.image.get_width(), self.image.get_height());
        if self.orientation() >= 5 {
            (h, w)
        } else {
            (w, h)
        }
    }

    /// The EXIF orientation, 1–8 (1 when there is none).
    pub fn orientation(&self) -> i32 {
        vips::int(&self.image, "orientation")
            .filter(|o| (1..=8).contains(o))
            .unwrap_or(1)
    }

    /// Decodes the image into the working colour space, upright
    /// (REQ-FMT-003, REQ-META-005). Lazy: the pixels are computed when a
    /// result is written. A gain map JPEG gives its base image, decoded like
    /// any SDR source (REQ-HDR-007); its HDR rendition is
    /// [`crate::hdr::gainmap::rendition`].
    pub fn decode(&self) -> Result<Working> {
        let image = self.image.autorot()?;
        let image = if self.loader == "heifload" {
            full_range(&image, self.encoding.bits)?
        } else {
            image
        };
        decode(&image, &self.encoding)
    }

    /// Decodes the whole image once to find out whether it's damaged; the
    /// decoder's reason when it is.
    pub fn damage(&self) -> Option<String> {
        match self.image.avg() {
            Ok(_) => None,
            Err(e) => Some(vips::take_error(&e.to_string())),
        }
    }
}

/// `heifload` gives 10- and 12-bit AVIF as 16-bit values shifted left
/// (1023 → 65472), which decode about 0.1% too dark; this scales them to
/// the full 16-bit range.
fn full_range(image: &VipsImage, bits: u32) -> Result<VipsImage> {
    if image.get_format()? != BandFormat::Ushort || !(bits == 10 || bits == 12) {
        return Ok(image.copy()?);
    }
    let top = (((1u32 << bits) - 1) << (16 - bits)) as f64;
    let scaled = image
        .linear(&[65535.0 / top], &[0.0])?
        .cast(BandFormat::Ushort)?;
    vips::with_interpretation(&scaled, image.get_interpretation()?)
}

// ---------------------------------------------------------------- recognition

fn bits(image: &VipsImage) -> Result<u32> {
    if let Some(b) = vips::int(image, "bits-per-sample") {
        return Ok(b as u32);
    }
    Ok(match image.get_format()? {
        BandFormat::Uchar | BandFormat::Char => 8,
        BandFormat::Ushort | BandFormat::Short => 16,
        _ => 32,
    })
}

/// Recognises the colour encoding in the order of D-2.3 (REQ-FMT-002).
pub fn recognise(image: &VipsImage, loader: &str) -> Result<Encoding> {
    let profile = vips::blob(image, "icc-profile-data").and_then(|b| icc::parse(&b));
    let icc_bytes = vips::blob(image, "icc-profile-data");
    let gain_map =
        loader == "uhdrload" || vips::has(image, "gainmap-data") || vips::has(image, "gainmap");
    let bits = bits(image)?;
    let cmyk_or_grey = image.get_interpretation()? == Interpretation::Cmyk
        || profile
            .as_ref()
            .is_some_and(|p| p.colour_space == "CMYK" || p.colour_space == "GRAY");
    let base = Encoding {
        transfer: Transfer::Srgb,
        primaries: ColourPrimaries::Srgb,
        step: Step::Default,
        gain_map,
        cicp: None,
        profile: profile.clone(),
        standard: profile.as_ref().and_then(|p| p.standard()),
        kept: Kept::Standard(Standard::Srgb),
        bits,
    };

    // A CMYK JPEG without a profile goes through libvips' default CMYK
    // profile (REQ-FMT-001).
    if image.get_interpretation()? == Interpretation::Cmyk && profile.is_none() {
        return Ok(Encoding {
            transfer: Transfer::Profile,
            step: Step::Icc,
            ..base
        });
    }

    // 1. The cicp-* fields, when neither value is 2 ("unspecified", LV-4).
    let p = vips::int(image, "cicp-colour-primaries");
    let t = vips::int(image, "cicp-transfer-characteristics");
    if let (Some(p), Some(t)) = (p, t)
        && let (Some(primaries), Some(transfer)) =
            (ColourPrimaries::from_cicp(p), Transfer::from_cicp(t))
    {
        return Ok(cicp_encoding(base, Step::Cicp, primaries, transfer, (p, t)));
    }

    // 2. The ICC profile's cicp tag (LV-10).
    if let Some([p, t, ..]) = profile.as_ref().and_then(|p| p.cicp) {
        let (p, t) = (p as i32, t as i32);
        if let (Some(primaries), Some(transfer)) =
            (ColourPrimaries::from_cicp(p), Transfer::from_cicp(t))
        {
            return Ok(cicp_encoding(
                base,
                Step::IccCicpTag,
                primaries,
                transfer,
                (p, t),
            ));
        }
    }

    // 3. The ICC profile itself.
    if let (Some(prof), Some(bytes)) = (&profile, icc_bytes) {
        let mut e = Encoding {
            step: Step::Icc,
            ..base
        };
        if cmyk_or_grey {
            // Greyscale and CMYK sources are processed as RGB; "keep" gives
            // sRGB (REQ-FMT-001).
            e.transfer = Transfer::Profile;
            e.primaries = ColourPrimaries::Srgb;
            e.kept = Kept::Standard(Standard::Srgb);
            return Ok(e);
        }
        if let Some(s) = prof.standard() {
            // A standard profile counts as that standard encoding, and is
            // decoded like one: libvips' CICP maths, not lcms, which is less
            // accurate near black.
            e.transfer = Transfer::Srgb;
            e.primaries = ColourPrimaries::from_standard(s);
            e.kept = Kept::Standard(s);
            e.cicp = Some((crate::encode::primaries_code(s), 13));
            return Ok(e);
        }
        e.primaries = ColourPrimaries::of_profile(prof);
        e.transfer = if prof.is_pq() || t == Some(16) {
            Transfer::Pq
        } else if prof.is_hlg() || t == Some(18) {
            Transfer::Hlg
        } else {
            Transfer::Profile
        };
        e.kept = if e.transfer.is_hdr() {
            Kept::Standard(hdr_primaries(e.primaries))
        } else {
            Kept::Profile(bytes)
        };
        return Ok(e);
    }

    // 4 is the gain map, already noted; 5: sRGB.
    Ok(base)
}

fn cicp_encoding(
    base: Encoding,
    step: Step,
    primaries: ColourPrimaries,
    transfer: Transfer,
    codes: (i32, i32),
) -> Encoding {
    let standard = match primaries {
        ColourPrimaries::DisplayP3 => Standard::DisplayP3,
        ColourPrimaries::Bt2020 => Standard::Bt2020,
        _ => Standard::Srgb,
    };
    let kept = if transfer.is_hdr() {
        Kept::Standard(hdr_primaries(primaries))
    } else {
        Kept::Standard(standard)
    };
    Encoding {
        transfer,
        primaries,
        step,
        cicp: Some(codes),
        kept,
        ..base
    }
}

/// HDR results can only use Display P3 or BT.2020 (REQ-FMT-006).
pub fn hdr_primaries(p: ColourPrimaries) -> Standard {
    if p == ColourPrimaries::DisplayP3 {
        Standard::DisplayP3
    } else {
        Standard::Bt2020
    }
}

// ---------------------------------------------------------------- decoding

const PCS_XYZ: i32 = 1;
const INTENT_RELATIVE: i32 = 1;

/// The largest value of a band format, for scaling to 0–1.
fn format_max(format: BandFormat) -> f64 {
    match format {
        BandFormat::Uchar | BandFormat::Char => 255.0,
        BandFormat::Ushort | BandFormat::Short => 65535.0,
        _ => 1.0,
    }
}

/// Splits off the alpha band, if any, as float 0–1.
fn split_alpha(image: &VipsImage) -> Result<(VipsImage, Option<VipsImage>)> {
    let bands = image.get_bands();
    let colour_bands = if image.get_interpretation()? == Interpretation::Cmyk {
        4
    } else if bands >= 3 {
        3
    } else {
        1
    };
    if bands <= colour_bands {
        return Ok((image.copy()?, None));
    }
    let colour = image.extract_band_with_opts(0, VOption::new().set("n", colour_bands))?;
    let max = format_max(image.get_format()?);
    let alpha = image
        .extract_band(colour_bands)?
        .cast(BandFormat::Float)?
        .linear(&[1.0 / max], &[0.0])?;
    Ok((colour, Some(alpha)))
}

/// Three bands of the same image, for greyscale sources.
fn to_rgb(image: &VipsImage) -> Result<VipsImage> {
    if image.get_bands() == 1 {
        let joined = VipsImage::bandjoin(&[image.copy()?, image.copy()?, image.copy()?])?;
        return Ok(joined);
    }
    Ok(image.copy()?)
}

/// The interpretation libvips needs to read RGB pixels of this format.
fn rgb_interpretation(format: BandFormat) -> Interpretation {
    match format {
        BandFormat::Ushort | BandFormat::Short => Interpretation::Rgb16,
        BandFormat::Float | BandFormat::Double => Interpretation::Scrgb,
        _ => Interpretation::Srgb,
    }
}

/// Decodes an upright, loaded image into the working colour space.
pub fn decode(image: &VipsImage, e: &Encoding) -> Result<Working> {
    let (colour, alpha) = split_alpha(image)?;
    let rgb = match (e.step, e.cicp) {
        (_, Some((p, t))) => decode_cicp(&colour, p, t)?,
        (Step::Icc, _) if e.transfer == Transfer::Pq || e.transfer == Transfer::Hlg => {
            let profile = e.profile.as_ref().expect("an ICC encoding has a profile");
            decode_hdr_profile(&colour, profile, e.transfer)?
        }
        (Step::Icc, _) => {
            let opts = VOption::new()
                .set("embedded", true)
                .set("pcs", PCS_XYZ)
                .set("intent", INTENT_RELATIVE);
            colour.icc_import_with_opts(opts)?.XYZ2scRGB()?
        }
        _ => decode_default(&colour)?,
    };
    let rgb = if rgb.get_format()? == BandFormat::Float {
        vips::with_interpretation(&rgb, Interpretation::Scrgb)?
    } else {
        vips::with_interpretation(&rgb.cast(BandFormat::Float)?, Interpretation::Scrgb)?
    };
    Ok(Working { rgb, alpha })
}

/// Steps 1 and 2: `CICP2scRGB`, with all four CICP fields set on a fresh
/// copy (LV-3, D-1.6), and float PQ or HLG quantised to 16 bit first (LV-2).
fn decode_cicp(colour: &VipsImage, p: i32, t: i32) -> Result<VipsImage> {
    let rgb = to_rgb(colour)?;
    let format = rgb.get_format()?;
    let ready = if matches!(format, BandFormat::Float | BandFormat::Double) && (t == 16 || t == 18)
    {
        rgb.linear(&[65535.0], &[0.0])?.cast(BandFormat::Ushort)?
    } else {
        rgb
    };
    let mut ready = vips::with_interpretation(&ready, rgb_interpretation(ready.get_format()?))?;
    vips::remove(&mut ready, "icc-profile-data");
    ready.set_int("cicp-colour-primaries", p)?;
    ready.set_int("cicp-transfer-characteristics", t)?;
    ready.set_int("cicp-matrix-coefficients", 0)?;
    ready.set_int("cicp-full-range-flag", 1)?;
    Ok(ready.CICP2scRGB()?)
}

/// Step 5: sRGB (or already scRGB, for float images libvips made).
fn decode_default(colour: &VipsImage) -> Result<VipsImage> {
    let rgb = to_rgb(colour)?;
    let format = rgb.get_format()?;
    if matches!(format, BandFormat::Float | BandFormat::Double) {
        return Ok(rgb.cast(BandFormat::Float)?);
    }
    let ready = vips::with_interpretation(&rgb, rgb_interpretation(format))?;
    Ok(ready.sRGB2scRGB()?)
}

/// The matrix from a profile's RGB to scRGB (BT.709, D65): its D50
/// colorants, Bradford to D65, then XYZ → BT.709.
pub fn profile_to_scrgb(profile: &icc::Profile) -> Option<Mat> {
    let pcs = profile.colorants?;
    let to_d65 = colour::bradford_xyz(colour::ICC_D50_XYZ, colour::xyz(colour::D65));
    let to_709 = colour::inverse(&colour::to_xyz(&colour::BT709));
    Some(colour::matmul(&to_709, &colour::matmul(&to_d65, &pcs)))
}

/// The primaries of a profile, from its colorants (white D65 after
/// adaptation).
fn profile_primaries(profile: &icc::Profile) -> Option<Primaries> {
    let [r, g, b] = profile.colorant_xy()?;
    // The colorants are D50-adapted; adapt them back to D65.
    let to_d65 = colour::bradford_xyz(colour::ICC_D50_XYZ, colour::xyz(colour::D65));
    let back = |xy: (f64, f64)| colour::xy(colour::mul(&to_d65, colour::xyz(xy)));
    Some(Primaries {
        name: "custom",
        r: back(r),
        g: back(g),
        b: back(b),
        white: colour::D65,
    })
}

/// HDR with custom primaries in an ICC profile: the core's own matrix and
/// PQ or HLG curve, because lcms is inaccurate with PQ profiles (LV-5).
fn decode_hdr_profile(
    colour: &VipsImage,
    profile: &icc::Profile,
    transfer: Transfer,
) -> Result<VipsImage> {
    let m = profile_to_scrgb(profile)
        .ok_or_else(|| Error::Damaged("the HDR ICC profile has no colorants".into()))?;
    let lum = profile_primaries(profile)
        .map(|p| colour::luminance(&p))
        .unwrap_or_else(|| colour::luminance(&colour::BT2020));
    let rgb = to_rgb(colour)?;
    let (w, h) = (rgb.get_width() as usize, rgb.get_height() as usize);
    let max = format_max(rgb.get_format()?);
    let signal = vips::floats(&rgb)?;
    let mut out = vec![0f32; signal.len()];
    parallel_pixels(&signal, &mut out, |s, o| {
        let e = [s[0] as f64 / max, s[1] as f64 / max, s[2] as f64 / max];
        let lin = match transfer {
            Transfer::Pq => e.map(|v| colour::pq_decode(v) / colour::SDR_WHITE_NITS),
            _ => colour::hlg_ootf(e.map(colour::hlg_inverse_oetf), lum),
        };
        let v = colour::mul(&m, lin);
        o.copy_from_slice(&[v[0] as f32, v[1] as f32, v[2] as f32]);
    });
    vips::from_floats(&out, w, h, 3, Interpretation::Scrgb)
}

/// Runs `f` on every 3-channel pixel of `input`, writing `output`, on all
/// cores.
pub fn parallel_pixels<F>(input: &[f32], output: &mut [f32], f: F)
where
    F: Fn(&[f32], &mut [f32]) + Sync,
{
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    let pixels = input.len() / 3;
    let per = pixels.div_ceil(threads).max(1024) * 3;
    std::thread::scope(|scope| {
        for (inp, out) in input.chunks(per).zip(output.chunks_mut(per)) {
            let f = &f;
            scope.spawn(move || {
                let outs = out.as_chunks_mut::<3>().0;
                for (i, o) in inp.as_chunks::<3>().0.iter().zip(outs) {
                    f(i, o);
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_signatures() {
        assert_eq!(sniff(b"II*\0rest"), Sniff::Other("TIFF"));
        assert_eq!(sniff(b"GIF89a.."), Sniff::Other("GIF"));
        assert_eq!(
            sniff(b"\0\0\0\x18ftypheic\0\0\0\0"),
            Sniff::Other("HEIF (HEVC)")
        );
        assert_eq!(sniff(b"\0\0\0\x1cftypavif"), Sniff::Supported("AVIF"));
        assert_eq!(sniff(b"hello, world"), Sniff::Unknown);
        assert_eq!(sniff(&[0xFF, 0xD8, 0xFF, 0xE0]), Sniff::Supported("JPEG"));
    }
}
