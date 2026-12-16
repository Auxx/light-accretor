//! Making gain map JPEGs from HDR sources: the base image and the
//! full-resolution gain map (REQ-HDR-004, D-2.6).
//!
//! Two multithreaded passes over the source's `f32` pixels, which are read
//! from the bytes libvips wrote, so that no second full-size copy exists. The
//! first makes the 8-bit base image and finds each band's smallest and
//! largest gain; the second quantises the gain map from the base image's
//! codes. The gain is never stored as `f32`.

use rs_vips::VipsImage;
use rs_vips::enums::{BandFormat, Interpretation};

use crate::Result;
use crate::colour::icc::{self, Standard};
use crate::colour::{self, BT709, DISPLAY_P3};
use crate::hdr::tonemap::KneeCurve;
use crate::vips;

/// The offset of both images in the gain formula (REQ-HDR-004): 1/64.
const OFFSET: f32 = 1.0 / 64.0;

/// The least a band's range of log2 gain can be, so the encoding is defined.
const MIN_RANGE: f32 = 1e-3;

type Rows = [[f32; 3]; 3];

/// The base image of a gain map JPEG (8 bit, Display P3, with the core's
/// profile) carrying its gain map and the `gainmap-*` fields, ready for
/// `uhdrsave` (REQ-HDR-004).
///
/// `rgb` is linear BT.709 scRGB, `alpha` (0 to 1) is flattened onto
/// `background`, an sRGB colour, after the base image is tone-mapped with
/// `curve`: the background keeps its colour, and the gain there is 0.
pub fn make(
    rgb: &VipsImage,
    alpha: Option<&VipsImage>,
    background: [u8; 3],
    curve: KneeCurve,
) -> Result<VipsImage> {
    let (w, h) = (rgb.get_width() as usize, rgb.get_height() as usize);
    let pixels = w * h;
    let colour_bytes = rgb.cast(BandFormat::Float)?.write_to_memory();
    let alpha_bytes = match alpha {
        Some(a) => Some(a.cast(BandFormat::Float)?.write_to_memory()),
        None => None,
    };

    let to: Rows = matrix(colour::convert(&BT709, &DISPLAY_P3));
    let bg_linear = background.map(|c| colour::srgb_decode(f64::from(c) / 255.0));
    let bg_p3 =
        colour::mul(&colour::convert(&BT709, &DISPLAY_P3), bg_linear).map(|v| (v as f32).max(0.0));
    let decode: Vec<f32> = (0..256)
        .map(|i| colour::srgb_decode(f64::from(i) / 255.0) as f32)
        .collect();
    let ctx = Ctx {
        to,
        bg: bg_p3,
        curve,
        decode,
        colour: &colour_bytes,
        alpha: alpha_bytes.as_deref(),
    };

    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let per = pixels.div_ceil(threads).max(1024);

    // Pass 1: the base image and the range of each band's gain.
    let mut base = vec![0u8; pixels * 3];
    let ranges: Vec<([f32; 3], [f32; 3])> = std::thread::scope(|scope| {
        let handles: Vec<_> = base
            .chunks_mut(per * 3)
            .enumerate()
            .map(|(n, part)| {
                let ctx = &ctx;
                scope.spawn(move || ctx.base_and_range(n * per, part))
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("a gain map thread panicked"))
            .collect()
    });
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
    for (l, h) in ranges {
        for c in 0..3 {
            lo[c] = lo[c].min(l[c]);
            hi[c] = hi[c].max(h[c]);
        }
    }
    if pixels == 0 {
        lo = [0.0; 3];
        hi = [0.0; 3];
    }
    for c in 0..3 {
        if hi[c] - lo[c] < MIN_RANGE {
            hi[c] = lo[c] + MIN_RANGE;
        }
    }

    // Pass 2: the gain map, 8 bits per band between its smallest and largest.
    let mut map = vec![0u8; pixels * 3];
    std::thread::scope(|scope| {
        for (n, (part, codes)) in map
            .chunks_mut(per * 3)
            .zip(base.chunks(per * 3))
            .enumerate()
        {
            let ctx = &ctx;
            scope.spawn(move || ctx.quantise(n * per, codes, part, lo, hi));
        }
    });
    drop(ctx);
    drop(colour_bytes);

    let mut image = vips::with_interpretation(
        &VipsImage::new_from_memory_copy(&base, w as i32, h as i32, 3, BandFormat::Uchar)?,
        Interpretation::Srgb,
    )?;
    drop(base);
    let gain_map = vips::with_interpretation(
        &VipsImage::new_from_memory_copy(&map, w as i32, h as i32, 3, BandFormat::Uchar)?,
        Interpretation::Srgb,
    )?;
    drop(map);

    let max_boost = hi.map(|v| f64::from(v).exp2());
    let min_boost = lo.map(|v| f64::from(v).exp2());
    let offset = f64::from(OFFSET);
    image.set_blob_copy("icc-profile-data", &icc::write(Standard::DisplayP3))?;
    image.set_array_double("gainmap-max-content-boost", &max_boost)?;
    image.set_array_double("gainmap-min-content-boost", &min_boost)?;
    image.set_array_double("gainmap-gamma", &[1.0; 3])?;
    image.set_array_double("gainmap-offset-sdr", &[offset; 3])?;
    image.set_array_double("gainmap-offset-hdr", &[offset; 3])?;
    image.set_double("gainmap-hdr-capacity-min", 1.0)?;
    image.set_double(
        "gainmap-hdr-capacity-max",
        max_boost.iter().cloned().fold(1.0, f64::max),
    )?;
    image.set_int("gainmap-use-base-cg", 1)?;
    image.set_image("gainmap", &gain_map)?;
    Ok(image)
}

fn matrix(m: colour::Mat) -> Rows {
    m.map(|r| r.map(|v| v as f32))
}

/// What both passes read.
struct Ctx<'a> {
    /// BT.709 → Display P3.
    to: Rows,
    /// The background in linear Display P3.
    bg: [f32; 3],
    curve: KneeCurve,
    /// The sRGB transfer function decoded, per 8-bit code.
    decode: Vec<f32>,
    /// `f32` pixels, 3 bands, native endian.
    colour: &'a [u8],
    /// `f32` alpha, 1 band.
    alpha: Option<&'a [u8]>,
}

impl Ctx<'_> {
    /// The source pixel `i` in linear Display P3 with negatives clipped, and
    /// its alpha.
    fn p3(&self, i: usize) -> ([f32; 3], f32) {
        let at = |k: usize| {
            let o = (3 * i + k) * 4;
            f32::from_ne_bytes([
                self.colour[o],
                self.colour[o + 1],
                self.colour[o + 2],
                self.colour[o + 3],
            ])
        };
        let px = [at(0), at(1), at(2)];
        let p3 = self
            .to
            .map(|r| (r[0] * px[0] + r[1] * px[1] + r[2] * px[2]).clamp(0.0, f32::MAX));
        let a = match self.alpha {
            Some(b) => {
                let o = i * 4;
                f32::from_ne_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]).clamp(0.0, 1.0)
            }
            None => 1.0,
        };
        (p3, a)
    }

    fn flatten(&self, p3: [f32; 3], a: f32) -> [f32; 3] {
        if a >= 1.0 {
            return p3;
        }
        [0, 1, 2].map(|c| p3[c] * a + self.bg[c] * (1.0 - a))
    }

    /// The gain of one band: log2((HDR + 1/64) / (SDR + 1/64)).
    fn gain(&self, hdr: f32, code: u8) -> f32 {
        ((hdr + OFFSET) / (self.decode[code as usize] + OFFSET)).log2()
    }

    /// Pass 1 over the pixels from `first`: writes the base image's codes
    /// and returns the smallest and largest gain per band.
    fn base_and_range(&self, first: usize, base: &mut [u8]) -> ([f32; 3], [f32; 3]) {
        let mut lo = [f32::MAX; 3];
        let mut hi = [f32::MIN; 3];
        for (k, out) in base.as_chunks_mut::<3>().0.iter_mut().enumerate() {
            let (p3, a) = self.p3(first + k);
            let m = p3[0].max(p3[1]).max(p3[2]);
            let scale = if m > 0.0 {
                (self.curve.map(f64::from(m)) / f64::from(m)) as f32
            } else {
                0.0
            };
            let sdr = self.flatten(p3.map(|v| v * scale), a);
            let hdr = self.flatten(p3, a);
            for c in 0..3 {
                out[c] = encode_srgb(sdr[c]);
                let g = self.gain(hdr[c], out[c]);
                lo[c] = lo[c].min(g);
                hi[c] = hi[c].max(g);
            }
        }
        (lo, hi)
    }

    /// Pass 2 over the pixels from `first`.
    fn quantise(&self, first: usize, base: &[u8], map: &mut [u8], lo: [f32; 3], hi: [f32; 3]) {
        let codes = base.as_chunks::<3>().0;
        for (k, (codes, out)) in codes.iter().zip(map.as_chunks_mut::<3>().0).enumerate() {
            let (p3, a) = self.p3(first + k);
            let hdr = self.flatten(p3, a);
            for c in 0..3 {
                let g = self.gain(hdr[c], codes[c]);
                let t = (g - lo[c]) / (hi[c] - lo[c]);
                out[c] = (t * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

/// Linear (clipped to 0 to 1) → the 8-bit sRGB code.
fn encode_srgb(v: f32) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let e = if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (e * 255.0).round() as u8
}
