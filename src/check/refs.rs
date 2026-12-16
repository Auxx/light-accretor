//! The synthetic references (from the spike's `refs.rs` and `resizing.rs`),
//! all linear BT.709 floats with 1.0 = SDR white = 203 nits:
//!
//! - `ramp`: top half a grey ramp from 0 to 10× SDR white, bottom half from
//!   0 to 1× (v = max · t^2.2, so the dark end gets more room);
//! - `patches`: white, the sRGB, Display P3 and BT.2020 primaries, and the
//!   P3 and BT.2020 secondaries, with the largest channel at 1× SDR white
//!   (top row) and 4× (bottom row);
//! - `detail`: fine patterns for the resize checks (REQ-SIZE-004);
//! - `highlights`: an 8×8 square and a 1-pixel line at 10× SDR white on
//!   0.18 grey (REQ-SIZE-004).

use std::path::Path;

use rs_vips::enums::Interpretation;

use crate::colour::{self, BT709, BT2020, DISPLAY_P3, Primaries, Rgb};
use crate::source::Working;
use crate::{Error, Result, vips};

/// A linear BT.709 image, RGB interleaved.
#[derive(Clone, Debug)]
pub struct Reference {
    pub name: String,
    pub width: usize,
    pub height: usize,
    pub data: Vec<f32>,
}

impl Reference {
    pub fn pixel(&self, i: usize) -> Rgb {
        [
            self.data[3 * i] as f64,
            self.data[3 * i + 1] as f64,
            self.data[3 * i + 2] as f64,
        ]
    }

    /// The reference as the core's working image.
    pub fn to_working(&self) -> Result<Working> {
        Ok(Working {
            rgb: vips::from_floats(
                &self.data,
                self.width,
                self.height,
                3,
                Interpretation::Scrgb,
            )?,
            alpha: None,
        })
    }

    /// A reference from a working image's colour (alpha is dropped).
    pub fn from_working(name: &str, w: &Working) -> Result<Reference> {
        let data = vips::floats(&w.rgb)?;
        Ok(Reference {
            name: name.to_string(),
            width: w.width() as usize,
            height: w.height() as usize,
            data,
        })
    }
}

pub fn ramp() -> Reference {
    let (w, h) = (1024, 64);
    let mut data = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        let max = if y < h / 2 { 10.0 } else { 1.0 };
        for x in 0..w {
            let t = x as f64 / (w - 1) as f64;
            let v = (max * t.powf(2.2)) as f32;
            data.extend_from_slice(&[v, v, v]);
        }
    }
    Reference {
        name: "ramp".into(),
        width: w,
        height: h,
        data,
    }
}

/// The side of a patch.
pub const PATCH: usize = 64;

/// (label, primaries, colour in those primaries)
pub fn patch_list() -> Vec<(String, Primaries, Rgb)> {
    let mut v = vec![("white".to_string(), BT709, [1.0, 1.0, 1.0])];
    for (p, prefix) in [(BT709, "sRGB"), (DISPLAY_P3, "P3"), (BT2020, "2020")] {
        let names: &[(&str, Rgb)] = if prefix == "sRGB" {
            &[
                ("R", [1.0, 0.0, 0.0]),
                ("G", [0.0, 1.0, 0.0]),
                ("B", [0.0, 0.0, 1.0]),
            ]
        } else {
            &[
                ("R", [1.0, 0.0, 0.0]),
                ("G", [0.0, 1.0, 0.0]),
                ("B", [0.0, 0.0, 1.0]),
                ("C", [0.0, 1.0, 1.0]),
                ("M", [1.0, 0.0, 1.0]),
                ("Y", [1.0, 1.0, 0.0]),
            ]
        };
        for (n, c) in names {
            v.push((format!("{prefix} {n}"), p, *c));
        }
    }
    v
}

pub fn patches() -> Reference {
    let list = patch_list();
    let (w, h) = (list.len() * PATCH, 2 * PATCH);
    let mut data = vec![0.0f32; w * h * 3];
    for (col, (_, p, c)) in list.iter().enumerate() {
        let lin = colour::mul(&colour::convert(p, &BT709), *c);
        for (row, k) in [1.0, 4.0].iter().enumerate() {
            for y in row * PATCH..(row + 1) * PATCH {
                for x in col * PATCH..(col + 1) * PATCH {
                    let i = 3 * (y * w + x);
                    for ch in 0..3 {
                        data[i + ch] = (lin[ch] * k) as f32;
                    }
                }
            }
        }
    }
    Reference {
        name: "patches".into(),
        width: w,
        height: h,
        data,
    }
}

pub fn detail() -> Reference {
    let (w, h) = (512, 512);
    let mut data = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        for x in 0..w {
            let v: f64 = match (x < w / 2, y < h / 2) {
                // 1-pixel vertical lines, 0 / 1: average 0.5
                (true, true) => (x % 2) as f64,
                // 1-pixel vertical lines, 0 / 4: average 2
                (false, true) => 4.0 * (x % 2) as f64,
                // 1-pixel checkerboard, 0.2 / 1.0: average 0.6
                (true, false) => {
                    if (x + y) % 2 == 0 {
                        0.2
                    } else {
                        1.0
                    }
                }
                // zone plate, 0 … 4
                (false, false) => {
                    let (cx, cy) = ((x - w / 2) as f64 - 128.0, (y - h / 2) as f64 - 128.0);
                    2.0 + 2.0 * ((cx * cx + cy * cy) * std::f64::consts::PI / 256.0).cos()
                }
            };
            data.extend_from_slice(&[v as f32; 3]);
        }
    }
    Reference {
        name: "detail".into(),
        width: w,
        height: h,
        data,
    }
}

pub fn highlights() -> Reference {
    let (w, h) = (256usize, 256usize);
    let mut data = vec![0.18f32; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            let bright = ((64..72).contains(&x) && (64..72).contains(&y))
                || (x == 180 && (32..224).contains(&y));
            if bright {
                data[3 * (y * w + x)..3 * (y * w + x) + 3].copy_from_slice(&[10.0; 3]);
            }
        }
    }
    Reference {
        name: "highlights".into(),
        width: w,
        height: h,
        data,
    }
}

/// A 16-bit PQ BT.2020 PNG with a `cICP` chunk (9/16/0/1), written by the
/// check's own code rather than by libvips, so that the browser check has a
/// reference that doesn't depend on what is tested (REQ-CLI-005).
pub fn write_pq_png(r: &Reference, path: &Path) -> Result<()> {
    let to2020 = colour::convert(&BT709, &BT2020);
    let mut bytes = Vec::with_capacity(r.width * r.height * 6);
    for i in 0..r.width * r.height {
        let c = colour::mul(&to2020, r.pixel(i));
        for v in c {
            let s = colour::pq_encode(v.max(0.0) * colour::SDR_WHITE_NITS);
            bytes.extend_from_slice(&((s * 65535.0).round() as u16).to_be_bytes());
        }
    }
    let io = |e: std::io::Error| Error::Io {
        path: path.display().to_string(),
        source: e,
    };
    let png = |e: png::EncodingError| Error::Io {
        path: path.display().to_string(),
        source: std::io::Error::other(e.to_string()),
    };
    let file = std::io::BufWriter::new(std::fs::File::create(path).map_err(io)?);
    let mut enc = png::Encoder::new(file, r.width as u32, r.height as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Sixteen);
    enc.set_compression(png::Compression::Fast);
    let mut w = enc.write_header().map_err(png)?;
    // cICP must come before IDAT.
    w.write_chunk(png::chunk::ChunkType(*b"cICP"), &[9, 16, 0, 1])
        .map_err(png)?;
    w.write_image_data(&bytes).map_err(png)?;
    w.finish().map_err(png)?;
    Ok(())
}
