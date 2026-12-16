//! Gain map application (REQ-HDR-005, ISO 21496-1): the metadata of a gain
//! map JPEG, the weight for a display headroom, the gain map applied to the
//! base image, and the HDR rendition of a gain map JPEG source.

use rs_vips::VipsImage;
use rs_vips::enums::{BandFormat, Interpretation};

use crate::colour::icc::Standard;
use crate::colour::{self, BT709};
use crate::source::{self, Kept, Source, Working};
use crate::{Error, Result, vips};

/// A gain map's metadata (ISO 21496-1), per channel where it has three.
#[derive(Clone, Debug, PartialEq)]
pub struct GainMapMeta {
    pub min_content_boost: [f64; 3],
    pub max_content_boost: [f64; 3],
    pub gamma: [f64; 3],
    pub offset_sdr: [f64; 3],
    pub offset_hdr: [f64; 3],
    pub hdr_capacity_min: f64,
    pub hdr_capacity_max: f64,
    pub use_base_colour_space: bool,
}

/// A `gainmap-*` field of one or three values; one value applies to all
/// three channels.
fn per_channel(image: &VipsImage, name: &str) -> Result<[f64; 3]> {
    if !vips::has(image, name) {
        return Err(Error::Damaged(format!("the gain map has no {name}")));
    }
    let v = image.get_array_double(name)?;
    match v.as_slice() {
        [a] => Ok([*a; 3]),
        [a, b, c] => Ok([*a, *b, *c]),
        _ => Err(Error::Damaged(format!(
            "the gain map's {name} has {} values",
            v.len()
        ))),
    }
}

impl GainMapMeta {
    /// Reads the `gainmap-*` fields of a `uhdrload`ed image.
    pub fn read(image: &VipsImage) -> Result<GainMapMeta> {
        let capacity = |name: &str| {
            vips::double(image, name)
                .ok_or_else(|| Error::Damaged(format!("the gain map has no {name}")))
        };
        Ok(GainMapMeta {
            min_content_boost: per_channel(image, "gainmap-min-content-boost")?,
            max_content_boost: per_channel(image, "gainmap-max-content-boost")?,
            gamma: per_channel(image, "gainmap-gamma")?,
            offset_sdr: per_channel(image, "gainmap-offset-sdr")?,
            offset_hdr: per_channel(image, "gainmap-offset-hdr")?,
            hdr_capacity_min: capacity("gainmap-hdr-capacity-min")?,
            hdr_capacity_max: capacity("gainmap-hdr-capacity-max")?,
            use_base_colour_space: vips::int(image, "gainmap-use-base-cg").unwrap_or(1) != 0,
        })
    }
}

/// The ISO 21496-1 weight for a display headroom (× SDR white).
pub fn weight(meta: &GainMapMeta, headroom: f64) -> f64 {
    if meta.hdr_capacity_max <= meta.hdr_capacity_min {
        return 1.0;
    }
    let lo = meta.hdr_capacity_min.max(1.0).log2();
    let hi = meta.hdr_capacity_max.log2();
    if hi <= lo {
        return 1.0;
    }
    ((headroom.log2() - lo) / (hi - lo)).clamp(0.0, 1.0)
}

/// Applies a gain map (1 or 3 bands, any size, upsampled bilinearly) to
/// the base image's linear RGB pixels, at a weight.
///
/// `base` and the returned pixels are linear light in the base image's own
/// colour primaries (1.0 = SDR white), interleaved RGB; the caller converts
/// to and from them. A 1-band map uses channel 0's gain and metadata for
/// all three channels. Rows are computed on all cores.
#[allow(clippy::too_many_arguments)]
pub fn apply(
    base: &[f32],
    width: usize,
    height: usize,
    map: &[u8],
    map_width: usize,
    map_height: usize,
    bands: usize,
    meta: &GainMapMeta,
    weight: f64,
) -> Vec<f32> {
    let mut out = vec![0f32; width * height * 3];
    if width == 0 || height == 0 || map_width == 0 || map_height == 0 || bands == 0 {
        return out;
    }
    let mono = bands == 1;
    // Per channel: the metadata index, the gain map band and the log2 boosts
    // already multiplied by the weight.
    let k: [usize; 3] = if mono { [0; 3] } else { [0, 1, 2] };
    let min_log = k.map(|c| meta.min_content_boost[c].log2() * weight);
    let max_log = k.map(|c| meta.max_content_boost[c].log2() * weight);

    // Bilinear sample positions with pixel centres aligned, clamped at the
    // edges: (index 0, index 1, fraction) per column and per row.
    let axis = |n: usize, m: usize| -> Vec<(usize, usize, f32)> {
        (0..n)
            .map(|i| {
                let f = ((i as f64 + 0.5) * m as f64 / n as f64 - 0.5).clamp(0.0, (m - 1) as f64);
                let i0 = f.floor() as usize;
                (i0, (i0 + 1).min(m - 1), (f - i0 as f64) as f32)
            })
            .collect()
    };
    let cols = axis(width, map_width);
    let rows = axis(height, map_height);

    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    let rows_per = height.div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for (chunk, y0) in out
            .chunks_mut(rows_per * width * 3)
            .zip((0..).step_by(rows_per))
        {
            let (cols, rows) = (&cols, &rows);
            scope.spawn(move || {
                for (dy, row) in chunk.chunks_mut(width * 3).enumerate() {
                    let (ya, yb, fy) = rows[y0 + dy];
                    let base_row = &base[(y0 + dy) * width * 3..][..width * 3];
                    for (x, (o, b)) in row
                        .as_chunks_mut::<3>()
                        .0
                        .iter_mut()
                        .zip(base_row.as_chunks::<3>().0)
                        .enumerate()
                    {
                        let (xa, xb, fx) = cols[x];
                        for c in 0..3 {
                            let band = if mono { 0 } else { c };
                            let at = |x: usize, y: usize| {
                                map[(y * map_width + x) * bands + band] as f32 / 255.0
                            };
                            let top = at(xa, ya) * (1.0 - fx) + at(xb, ya) * fx;
                            let bottom = at(xa, yb) * (1.0 - fx) + at(xb, yb) * fx;
                            let mut g = (top * (1.0 - fy) + bottom * fy) as f64;
                            let m = k[c];
                            if meta.gamma[m] != 1.0 {
                                g = g.powf(1.0 / meta.gamma[m]);
                            }
                            let log_boost = min_log[c] * (1.0 - g) + max_log[c] * g;
                            o[c] = ((b[c] as f64 + meta.offset_sdr[m]) * log_boost.exp2()
                                - meta.offset_hdr[m]) as f32;
                        }
                    }
                }
            });
        }
    });
    out
}

/// Pixels multiplied by a 3×3 matrix, on all cores.
fn convert_pixels(pixels: &[f32], m: &colour::Mat) -> Vec<f32> {
    let mut out = vec![0f32; pixels.len()];
    source::parallel_pixels(pixels, &mut out, |i, o| {
        let v = colour::mul(m, [i[0] as f64, i[1] as f64, i[2] as f64]);
        o.copy_from_slice(&[v[0] as f32, v[1] as f32, v[2] as f32]);
    });
    out
}

/// The HDR rendition of a gain map JPEG source at full boost (REQ-HDR-005):
/// the base image with the core's own gain map application at the weight of
/// the file's `hdr-capacity-max` (1), as upright scRGB. The gain map has no
/// alpha, so neither has the rendition.
pub fn rendition(source: &Source) -> Result<Working> {
    let image = &source.image;
    let meta = GainMapMeta::read(image)?;
    let gain_map = image
        .get_gainmap()
        .ok_or_else(|| Error::Damaged("the gain map JPEG has no gain map".into()))?;
    let gain_map = if gain_map.get_format()? == BandFormat::Uchar {
        gain_map.copy()?
    } else {
        gain_map.cast(BandFormat::Uchar)?
    };
    let (mw, mh, bands) = (
        gain_map.get_width() as usize,
        gain_map.get_height() as usize,
        gain_map.get_bands() as usize,
    );
    let map = gain_map.write_to_memory();

    // The base image, not rotated, in scRGB (BT.709).
    let base = source::decode(&image.copy()?, &source.encoding)?;
    let (w, h) = (base.width() as usize, base.height() as usize);
    let pixels = vips::floats(&base.rgb)?;

    // The gain applies in the base image's own primaries (ISO 21496-1 with
    // `use_base_colour_space`). Primaries that aren't a standard one (an
    // Adobe RGB or custom profile) fall back to applying in BT.709.
    let primaries = match &source.encoding.kept {
        Kept::Standard(s) => s.primaries(),
        Kept::Profile(_) => Standard::Srgb.primaries(),
    };
    let (to, back) = (
        colour::convert(&BT709, &primaries),
        colour::convert(&primaries, &BT709),
    );
    let applied = apply(
        &convert_pixels(&pixels, &to),
        w,
        h,
        &map,
        mw,
        mh,
        bands,
        &meta,
        weight(&meta, meta.hdr_capacity_max),
    );
    let hdr = convert_pixels(&applied, &back);

    // The source's orientation, as `Source::decode` applies it (REQ-META-005).
    let mut rgb = vips::from_floats(&hdr, w, h, 3, Interpretation::Scrgb)?;
    rgb.set_int("orientation", source.orientation())?;
    Ok(Working {
        rgb: vips::with_interpretation(&rgb.autorot()?, Interpretation::Scrgb)?,
        alpha: None,
    })
}
