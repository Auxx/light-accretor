//! Writing results: the colour encoding and tags of REQ-FMT-005 and 006,
//! transparency (REQ-FMT-007), the bit depth (REQ-FMT-008) and the saver
//! options (REQ-FMT-009).
//!
//! Every result is encoded from the working colour space. Its colour
//! metadata is the core's, never the source's: the source's ICC profile,
//! CICP, light levels and gain map are removed from a fresh copy and the
//! result's own are set (LV-13, LV-20, D-1.6, D-2.8).

use rs_vips::VipsImage;
use rs_vips::enums::{
    BandFormat, ForeignHeifCompression, ForeignHeifEncoder, ForeignKeep, ForeignPngFilter,
    ForeignSubsample, ForeignWebpPreset,
};
use rs_vips::voption::{Setter, VOption};

use crate::colour::icc::{self, Standard};
use crate::colour::{self};
use crate::hdr::light;
use crate::hdr::make_gainmap;
use crate::hdr::tonemap::{KneeCurve, tone_map};
use crate::settings::{BitDepth, Format, HdrHandling, Output, PrimariesSetting};
use crate::source::{ColourPrimaries, Encoding, Kept, Working, parallel_pixels, profile_to_scrgb};
use crate::vips;
use crate::{Error, Result};

/// The HDR transfer functions a result can have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HdrTransfer {
    Pq,
    Hlg,
}

impl HdrTransfer {
    pub fn cicp(self) -> i32 {
        match self {
            HdrTransfer::Pq => 16,
            HdrTransfer::Hlg => 18,
        }
    }
}

/// A result's colour encoding (REQ-FMT-005).
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// PQ or HLG, Display P3 or BT.2020, tagged with CICP.
    Hdr {
        transfer: HdrTransfer,
        primaries: Standard,
    },
    /// SDR, sRGB transfer function, with standard primaries.
    Sdr { primaries: Standard },
    /// SDR in the source's own ICC profile (Adobe RGB, custom primaries).
    SdrProfile { profile: Vec<u8> },
}

impl Target {
    pub fn is_hdr(&self) -> bool {
        matches!(self, Target::Hdr { .. })
    }
}

/// The CICP code of a standard's primaries.
pub fn primaries_code(s: Standard) -> i32 {
    match s {
        Standard::Srgb => 1,
        Standard::DisplayP3 => 12,
        Standard::Bt2020 => 9,
    }
}

/// Everything that decides how one source is written for one output.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    pub format: Format,
    pub target: Target,
    /// Bits per channel in the file.
    pub depth: u8,
    pub lossless: bool,
    pub quality: u8,
    pub effort: u8,
    /// Whether the result carries an ICC profile for sRGB (REQ-FMT-005).
    pub srgb_profile: bool,
    pub background: [u8; 3],
    /// The knee (× SDR white) when the result is the tone-mapped SDR result
    /// of an HDR source (REQ-HDR-003); `None` otherwise.
    pub tone_map: Option<f64>,
    /// The result is a gain map JPEG (REQ-HDR-004): a tone-mapped Display P3
    /// base image with a gain map.
    pub gain_map: bool,
}

impl Resolved {
    /// The AVIF matrix coefficients (REQ-FMT-009, LV-8).
    pub fn avif_matrix(&self) -> i32 {
        if self.lossless {
            0
        } else if matches!(
            self.target,
            Target::Hdr {
                primaries: Standard::Bt2020,
                ..
            } | Target::Sdr {
                primaries: Standard::Bt2020
            }
        ) {
            9
        } else {
            1
        }
    }
}

/// Works out the result's colour encoding and bit depth from the output's
/// settings and the source's encoding (REQ-FMT-005, 006, 008, REQ-HDR-001).
pub fn resolve(output: &Output, source: &Encoding) -> Result<Resolved> {
    output.validate()?;
    let format = output.format;
    let mut tone_map = None;
    let mut gain_map = false;
    let target = if source.is_hdr() {
        let primaries = match output.primaries {
            PrimariesSetting::Keep => match &source.kept {
                Kept::Standard(Standard::DisplayP3) => Standard::DisplayP3,
                _ => Standard::Bt2020,
            },
            PrimariesSetting::DisplayP3 => Standard::DisplayP3,
            // HDR results can only use Display P3 or BT.2020 (REQ-FMT-006).
            PrimariesSetting::Bt2020 | PrimariesSetting::Srgb => Standard::Bt2020,
        };
        match output.hdr_handling() {
            HdrHandling::Hlg => Target::Hdr {
                transfer: HdrTransfer::Hlg,
                primaries,
            },
            HdrHandling::Pq => Target::Hdr {
                transfer: HdrTransfer::Pq,
                primaries,
            },
            // An SDR result of an HDR source is tone-mapped, with the SDR
            // result's primaries rules (REQ-HDR-003).
            // A gain map JPEG gives its own base image instead, not
            // tone-mapped, with its own primaries for "keep" (REQ-HDR-007).
            HdrHandling::Sdr if source.gain_map => sdr_target(output, &source.kept),
            HdrHandling::Sdr => {
                tone_map = Some(output.knee);
                sdr_target(output, &tone_mapped_kept(source))
            }
            // A gain map JPEG source keeps its own base image and gain map,
            // with the base image's own primaries: the primaries setting
            // doesn't apply, and nothing is tone-mapped (REQ-HDR-006).
            HdrHandling::GainMap if source.gain_map => {
                gain_map = true;
                let mut own = output.clone();
                own.primaries = PrimariesSetting::Keep;
                sdr_target(&own, &source.kept)
            }
            // The base image is the tone-mapped source in Display P3,
            // whatever the primaries setting (REQ-HDR-004).
            HdrHandling::GainMap => {
                tone_map = Some(output.knee);
                gain_map = true;
                Target::Sdr {
                    primaries: Standard::DisplayP3,
                }
            }
        }
    } else {
        // An SDR source stays SDR, whatever the HDR handling (REQ-HDR-001).
        sdr_target(output, &source.kept)
    };
    let depth = depth(output, &target, source.bits)?;
    Ok(Resolved {
        format,
        depth,
        lossless: output.is_lossless(),
        quality: output.quality(),
        effort: output.effort(),
        srgb_profile: output.srgb_profile,
        background: output.background,
        tone_map,
        gain_map,
        target,
    })
}

/// What "keep" means for the SDR result of an HDR source: the source's own
/// primaries (REQ-FMT-006). `Encoding::kept` holds the HDR rule, which
/// narrows sRGB to BT.2020; the BT.2020 fallback applies here only to
/// Adobe RGB and custom primaries, whose profiles are HDR ones. _(My call
/// for the fallback.)_
fn tone_mapped_kept(source: &Encoding) -> Kept {
    Kept::Standard(match source.primaries {
        ColourPrimaries::Srgb => Standard::Srgb,
        ColourPrimaries::DisplayP3 => Standard::DisplayP3,
        ColourPrimaries::Bt2020 | ColourPrimaries::AdobeRgb | ColourPrimaries::Custom => {
            Standard::Bt2020
        }
    })
}

/// The colour encoding of an SDR result (REQ-FMT-005, 006), with `kept`
/// what "keep" means for it.
fn sdr_target(output: &Output, kept: &Kept) -> Target {
    match output.primaries {
        PrimariesSetting::Keep => match kept {
            Kept::Standard(s) => Target::Sdr { primaries: *s },
            Kept::Profile(p) => Target::SdrProfile { profile: p.clone() },
        },
        PrimariesSetting::Srgb => Target::Sdr {
            primaries: Standard::Srgb,
        },
        PrimariesSetting::DisplayP3 => Target::Sdr {
            primaries: Standard::DisplayP3,
        },
        PrimariesSetting::Bt2020 => Target::Sdr {
            primaries: Standard::Bt2020,
        },
    }
}

/// The bit depth (REQ-FMT-008, LV-1).
fn depth(output: &Output, target: &Target, source_bits: u32) -> Result<u8> {
    let format = output.format;
    let hdr = target.is_hdr();
    let allowed: &[u8] = match (format, hdr) {
        (Format::Png | Format::JpegXl, true) => &[16],
        (Format::Avif, true) => &[10, 12],
        (Format::Jpeg | Format::Webp, true) => &[],
        (f, false) => f.bit_depths(),
    };
    let depth = match output.bit_depth {
        BitDepth::Bits(b) => b,
        BitDepth::Auto => match (format, hdr) {
            (Format::Avif, true) => 10,
            (_, true) => 16,
            (Format::Png | Format::JpegXl, false) if source_bits > 8 => 16,
            (Format::Avif, false) if source_bits > 8 => 10,
            _ => 8,
        },
    };
    if !allowed.contains(&depth) {
        let list = allowed
            .iter()
            .map(|d| d.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        return Err(Error::setting(
            &output.name,
            "bit-depth",
            format!(
                "{depth} isn't available for {} {} results; it allows {list}",
                if hdr { "HDR" } else { "SDR" },
                format
            ),
        ));
    }
    Ok(depth)
}

/// An option value for a saver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opt {
    Int(i32),
    Bool(bool),
}

/// The libvips saver and its options for a result (REQ-FMT-009).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaverOptions {
    pub saver: &'static str,
    pub options: Vec<(&'static str, Opt)>,
}

impl SaverOptions {
    pub fn get(&self, name: &str) -> Option<Opt> {
        self.options
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| *v)
    }
}

/// `keep`: no metadata but the result's own colour metadata, until the
/// metadata presets come (REQ-META, part 3).
const KEEP: i32 = ForeignKeep::Icc as i32;

/// `keep` of a gain map JPEG: the result's ICC profile and its gain map
/// (REQ-HDR-004).
const KEEP_GAIN_MAP: i32 = ForeignKeep::Icc as i32 | ForeignKeep::Gainmap as i32;

pub fn saver_options(r: &Resolved) -> SaverOptions {
    saver_options_keep(r, None)
}

/// [`saver_options`] with the `keep` of the result's metadata
/// (`metadata::for_result`); `None` keeps only the colour metadata.
pub fn saver_options_keep(r: &Resolved, keep: Option<i32>) -> SaverOptions {
    use Opt::*;
    let q = Int(r.quality as i32);
    let (saver, options) = match r.format {
        Format::Png => (
            "pngsave",
            vec![
                ("bitdepth", Int(r.depth as i32)),
                ("compression", Int(r.effort as i32)),
                ("filter", Int(ForeignPngFilter::All as i32)),
                ("interlace", Bool(false)),
                ("palette", Bool(false)),
            ],
        ),
        Format::Jpeg if r.gain_map => ("uhdrsave", vec![("Q", q)]),
        Format::Jpeg => (
            "jpegsave",
            vec![
                ("Q", q),
                ("optimize_coding", Bool(true)),
                ("interlace", Bool(false)),
                ("subsample_mode", Int(ForeignSubsample::Auto as i32)),
            ],
        ),
        Format::Avif => (
            "heifsave",
            vec![
                ("Q", q),
                ("lossless", Bool(r.lossless)),
                ("bitdepth", Int(r.depth as i32)),
                ("effort", Int(r.effort as i32)),
                ("compression", Int(ForeignHeifCompression::Av1 as i32)),
                ("encoder", Int(ForeignHeifEncoder::Aom as i32)),
                ("subsample_mode", Int(ForeignSubsample::Auto as i32)),
            ],
        ),
        Format::JpegXl => (
            "jxlsave",
            vec![
                ("Q", q),
                ("lossless", Bool(r.lossless)),
                ("bitdepth", Int(r.depth as i32)),
                ("effort", Int(r.effort as i32)),
                ("tier", Int(0)),
                ("interlace", Bool(false)),
                ("progressive", Bool(false)),
            ],
        ),
        Format::Webp => (
            "webpsave",
            vec![
                ("Q", q),
                ("lossless", Bool(r.lossless)),
                ("effort", Int(r.effort as i32)),
                ("smart_subsample", Bool(true)),
                ("alpha_q", Int(100)),
                ("exact", Bool(false)),
                ("near_lossless", Bool(false)),
                ("preset", Int(ForeignWebpPreset::Default as i32)),
            ],
        ),
    };
    let mut options = options;
    let default = if saver == "uhdrsave" {
        KEEP_GAIN_MAP
    } else {
        KEEP
    };
    options.push(("keep", Int(keep.unwrap_or(default))));
    SaverOptions { saver, options }
}

/// The format's size limit (REQ-FMT-001).
pub fn check_size(format: Format, w: i32, h: i32) -> Result<()> {
    if let Some(limit) = format.size_limit()
        && (w > limit || h > limit)
    {
        return Err(Error::TooLarge {
            format: format.name(),
            width: w,
            height: h,
            limit,
        });
    }
    Ok(())
}

/// Encodes the working image for the result: flattens transparency for
/// JPEG, converts the colour, adds alpha back, and sets the result's own
/// colour metadata. The image is ready for the saver.
///
/// `peak` is the source's peak, × SDR white, found on the full-size image
/// before resizing; it is only used when the result is tone-mapped
/// (`r.tone_map`), and then a missing peak counts as SDR white.
pub fn encode(working: &Working, r: &Resolved, peak: Option<f64>) -> Result<VipsImage> {
    check_size(r.format, working.width(), working.height())?;
    let mut rgb = working.rgb.copy()?;
    let mut alpha = match &working.alpha {
        Some(a) => Some(a.clamp_with_opts(VOption::new().set("min", 0.0).set("max", 1.0))?),
        None => None,
    };
    // A gain map JPEG: the base image, the gain map and their metadata, made
    // together from the source's colour and alpha (REQ-HDR-004).
    if r.gain_map {
        let knee = r
            .tone_map
            .ok_or_else(|| Error::Vips("a gain map JPEG has no knee".into()))?;
        let curve = KneeCurve::new(knee, peak.unwrap_or(1.0));
        return make_gainmap::make(&rgb, alpha.as_ref(), r.background, curve);
    }
    // Tone mapping before flattening, so that the background keeps its
    // colour (REQ-HDR-003, REQ-FMT-007).
    if let Some(knee) = r.tone_map {
        rgb = tone_map_rgb(&rgb, &r.target, KneeCurve::new(knee, peak.unwrap_or(1.0)))?;
    }
    if r.format == Format::Jpeg
        && let Some(a) = alpha.take()
    {
        rgb = flatten(&rgb, &a, r.background)?;
    }

    // Colour.
    let file_depth = if r.depth > 8 { 16 } else { 8 };
    let encoded = match &r.target {
        Target::Hdr {
            transfer,
            primaries,
        } => to_cicp(
            &clip_to_gamut(&rgb, *primaries)?,
            primaries_code(*primaries),
            transfer.cicp(),
            16,
        )?,
        Target::Sdr { primaries } => to_cicp(&rgb, primaries_code(*primaries), 13, file_depth)?,
        Target::SdrProfile { profile } => {
            let mut xyz = vips::copy(&rgb.scRGB2XYZ()?)?;
            vips::remove_colour_metadata(&mut xyz);
            xyz.set_blob_copy("icc-profile-data", profile)?;
            xyz.icc_export_with_opts(
                VOption::new()
                    .set("pcs", 1)
                    .set("intent", 1)
                    .set("depth", file_depth),
            )?
        }
    };

    // Transparency.
    let encoded = match alpha {
        Some(a) => {
            let format = encoded.get_format()?;
            let max = if format == BandFormat::Ushort {
                65535.0
            } else {
                255.0
            };
            let a = a.linear(&[max], &[0.0])?.cast(format)?;
            let joined = VipsImage::bandjoin(&[encoded.copy()?, a])?;
            vips::with_interpretation(&joined, encoded.get_interpretation()?)?
        }
        None => encoded,
    };

    // heifsave keeps the top bits of 16-bit values (v >> 6 for 10 bit), which
    // truncates; scaled like this, it stores the nearest 10- or 12-bit code.
    let encoded = if r.format == Format::Avif && (r.depth == 10 || r.depth == 12) {
        let shift = 16 - r.depth as u32;
        let max = ((1u32 << r.depth) - 1) as f64;
        let scale = max * (1u32 << shift) as f64 / 65535.0;
        let offset = (1u32 << (shift - 1)) as f64;
        let scaled = encoded
            .linear(&[scale], &[offset])?
            .round(rs_vips::enums::OperationRound::Floor)?
            .cast(BandFormat::Ushort)?;
        vips::with_interpretation(&scaled, encoded.get_interpretation()?)?
    } else {
        encoded
    };

    // Tags.
    let mut out = vips::copy(&encoded)?;
    vips::remove_colour_metadata(&mut out);
    let set_cicp = |out: &mut VipsImage, p: i32, t: i32, m: i32| -> Result<()> {
        out.set_int("cicp-colour-primaries", p)?;
        out.set_int("cicp-transfer-characteristics", t)?;
        out.set_int("cicp-matrix-coefficients", m)?;
        out.set_int("cicp-full-range-flag", 1)?;
        Ok(())
    };
    let matrix = if r.format == Format::Avif {
        r.avif_matrix()
    } else {
        0
    };
    match &r.target {
        Target::Hdr {
            transfer,
            primaries,
        } => {
            set_cicp(
                &mut out,
                primaries_code(*primaries),
                transfer.cicp(),
                matrix,
            )?;
            set_light_levels(&mut out, r, *transfer, *primaries)?;
        }
        Target::Sdr { primaries } => {
            let with_profile = *primaries != Standard::Srgb || r.srgb_profile;
            match r.format {
                Format::Png => {
                    set_cicp(&mut out, primaries_code(*primaries), 13, 0)?;
                    if with_profile {
                        out.set_blob_copy("icc-profile-data", &icc::write(*primaries))?;
                    }
                }
                Format::Avif | Format::JpegXl => {
                    set_cicp(&mut out, primaries_code(*primaries), 13, matrix)?
                }
                Format::Jpeg | Format::Webp => {
                    if with_profile {
                        out.set_blob_copy("icc-profile-data", &icc::write(*primaries))?;
                    }
                }
            }
        }
        Target::SdrProfile { profile } => {
            out.set_blob_copy("icc-profile-data", profile)?;
            if r.format == Format::Avif {
                out.set_int("cicp-matrix-coefficients", matrix)?;
            }
        }
    }
    Ok(out)
}

/// Sets the result's own light levels (REQ-HDR-002, D-2.8): `clli-*` for HDR
/// PNG and AVIF, `stonits` for HDR JPEG XL. They come from the pixels the
/// file will hold: the encoded signal, after the gamut and HLG clips and the
/// quantisation to the file's depth, decoded back in the result's primaries.
/// The source's `clli-*` was removed with the rest of its colour metadata.
fn set_light_levels(
    out: &mut VipsImage,
    r: &Resolved,
    transfer: HdrTransfer,
    primaries: Standard,
) -> Result<()> {
    if !matches!(r.format, Format::Png | Format::Avif | Format::JpegXl) {
        return Ok(());
    }
    let mut signal = out.extract_band_with_opts(0, VOption::new().set("n", 3))?;
    if r.format == Format::Avif && (r.depth == 10 || r.depth == 12) {
        // Back from the shifted codes to the 16-bit signal they mean.
        let shift = 16 - r.depth as u32;
        let max = ((1u32 << r.depth) - 1) as f64;
        signal = signal
            .linear(&[1.0 / (1u32 << shift) as f64], &[0.0])?
            .round(rs_vips::enums::OperationRound::Floor)?
            .linear(&[65535.0 / max], &[0.5])?
            .round(rs_vips::enums::OperationRound::Floor)?
            .cast(BandFormat::Ushort)?;
    }
    let mut signal = vips::with_interpretation(&signal, rs_vips::enums::Interpretation::Rgb16)?;
    vips::remove_colour_metadata(&mut signal);
    signal.set_int("cicp-colour-primaries", primaries_code(primaries))?;
    signal.set_int("cicp-transfer-characteristics", transfer.cicp())?;
    signal.set_int("cicp-matrix-coefficients", 0)?;
    signal.set_int("cicp-full-range-flag", 1)?;
    let linear = signal.CICP2scRGB()?;
    let to = colour::convert(&colour::BT709, &primaries.primaries());
    let flat: Vec<f64> = to.iter().flatten().copied().collect();
    let in_primaries = linear.recomb(&VipsImage::new_matrix_from_array(3, 3, &flat)?)?;
    let levels = light::measure(&vips::floats(&in_primaries)?);
    match r.format {
        Format::JpegXl => out.set_double("stonits", light::intensity_target(transfer, &levels))?,
        _ => {
            out.set_int(
                "clli-max-content-light-level",
                levels.max_cll.round() as i32,
            )?;
            out.set_int(
                "clli-max-frame-average-light-level",
                levels.max_fall.round() as i32,
            )?;
        }
    }
    Ok(())
}

/// Tone-maps scRGB pixels in the result's primaries (REQ-HDR-003, D-2.5):
/// the curve works on max(R,G,B) there. The colours outside the gamut are
/// clipped later, by the SDR path.
fn tone_map_rgb(rgb: &VipsImage, target: &Target, curve: KneeCurve) -> Result<VipsImage> {
    let (to, back) = match target {
        Target::Sdr { primaries } => {
            let p = primaries.primaries();
            (
                colour::convert(&colour::BT709, &p),
                colour::convert(&p, &colour::BT709),
            )
        }
        Target::SdrProfile { profile } => {
            let back = icc::parse(profile)
                .and_then(|p| profile_to_scrgb(&p))
                .ok_or_else(|| Error::Damaged("the ICC profile has no colorants".into()))?;
            (colour::inverse(&back), back)
        }
        Target::Hdr { .. } => return Ok(rgb.copy()?),
    };
    let (w, h) = (rgb.get_width() as usize, rgb.get_height() as usize);
    let input = vips::floats(rgb)?;
    let mut buf = vec![0f32; input.len()];
    let apply = |m: colour::Mat| {
        move |i: &[f32], o: &mut [f32]| {
            let v = colour::mul(&m, [i[0] as f64, i[1] as f64, i[2] as f64]);
            o.copy_from_slice(&[v[0] as f32, v[1] as f32, v[2] as f32]);
        }
    };
    parallel_pixels(&input, &mut buf, apply(to));
    tone_map(&mut buf, &curve);
    let mut out = input;
    parallel_pixels(&buf, &mut out, apply(back));
    vips::from_floats(&out, w, h, 3, rs_vips::enums::Interpretation::Scrgb)
}

/// Clips colours outside the target's gamut (negative components in its
/// primaries) to it, in linear light. `scRGB2CICP` clips only after HLG's
/// inverse OOTF, which changes the brightness of such colours (LV-6).
fn clip_to_gamut(rgb: &VipsImage, target: Standard) -> Result<VipsImage> {
    if target == Standard::Srgb {
        return Ok(rgb.clamp_with_opts(VOption::new().set("min", 0.0).set("max", f64::MAX))?);
    }
    let p = target.primaries();
    let matrix = |m: colour::Mat| -> Result<VipsImage> {
        let flat: Vec<f64> = m.iter().flatten().copied().collect();
        Ok(VipsImage::new_matrix_from_array(3, 3, &flat)?)
    };
    let to = matrix(colour::convert(&colour::BT709, &p))?;
    let back = matrix(colour::convert(&p, &colour::BT709))?;
    let clipped = rgb
        .recomb(&to)?
        .clamp_with_opts(VOption::new().set("min", 0.0).set("max", f64::MAX))?
        .recomb(&back)?;
    vips::with_interpretation(&clipped, rs_vips::enums::Interpretation::Scrgb)
}

/// scRGB → CICP at 8 or 16 bit.
fn to_cicp(rgb: &VipsImage, primaries: i32, transfer: i32, depth: i32) -> Result<VipsImage> {
    Ok(rgb.scRGB2CICP_with_opts(
        VOption::new()
            .set("colour_primaries", primaries)
            .set("transfer_characteristics", transfer)
            .set("depth", depth),
    )?)
}

/// Flattens transparency onto an sRGB background colour, in linear light
/// (REQ-FMT-007, D-3.4).
fn flatten(rgb: &VipsImage, alpha: &VipsImage, background: [u8; 3]) -> Result<VipsImage> {
    let bg = background.map(|c| colour::srgb_decode(c as f64 / 255.0));
    let over = rgb.multiply(alpha)?;
    let under = alpha
        .linear(&[-1.0], &[1.0])?
        .linear(&bg, &[0.0, 0.0, 0.0])?;
    let flat = over.add(&under)?;
    vips::with_interpretation(&flat, rs_vips::enums::Interpretation::Scrgb)
}

/// Saves an encoded image to memory with the saver's options.
pub fn save(image: &VipsImage, options: &SaverOptions) -> Result<Vec<u8>> {
    let mut o = VOption::new();
    for (name, value) in &options.options {
        o = match value {
            Opt::Int(v) => o.set(name, *v),
            Opt::Bool(v) => o.set(name, *v),
        };
    }
    let bytes = match options.saver {
        "pngsave" => image.pngsave_buffer_with_opts(o)?,
        "jpegsave" => image.jpegsave_buffer_with_opts(o)?,
        "uhdrsave" => image.uhdrsave_buffer_with_opts(o)?,
        "heifsave" => image.heifsave_buffer_with_opts(o)?,
        "jxlsave" => image.jxlsave_buffer_with_opts(o)?,
        "webpsave" => image.webpsave_buffer_with_opts(o)?,
        other => return Err(Error::Vips(format!("unknown saver {other}"))),
    };
    Ok(bytes)
}
