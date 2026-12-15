//! `make-refs`: synthetic scRGB images with known values.
//!
//! - `ramp`: top half a grey ramp from 0 to 10× SDR white, bottom half from
//!   0 to 1× (v = max · t^2.2, so the dark end gets more room).
//! - `patches`: white, the sRGB, Display P3 and BT.2020 primaries, and the
//!   P3 and BT.2020 secondaries, with the largest channel at 1× SDR white
//!   (top row) and 4× (bottom row). Most of them are outside sRGB.
//! - `detail`: fine patterns for the resize checks in Task 6.
//!
//! Each is written as a float `.v` file (scRGB) and as a 16-bit PQ BT.2020
//! PNG with a `cICP` chunk, encoded by this spike rather than by libvips, so
//! that the HTML page has a reference that doesn't depend on what is tested.

use std::path::Path;

use anyhow::Result;
use rs_vips::VipsImage;
use rs_vips::enums::{BandFormat, Interpretation};
use rs_vips::voption::{Setter, VOption};

use crate::colour::{self, BT709, BT2020, P3, Primaries, Rgb};

pub struct Reference {
    pub name: String,
    pub width: usize,
    pub height: usize,
    /// Linear BT.709, 1.0 = SDR white, RGB interleaved.
    pub data: Vec<f32>,
}

impl Reference {
    pub fn pixel(&self, i: usize) -> Rgb {
        [self.data[3 * i] as f64, self.data[3 * i + 1] as f64, self.data[3 * i + 2] as f64]
    }

    pub fn to_vips(&self) -> Result<VipsImage> {
        let bytes: Vec<u8> = self.data.iter().flat_map(|v| v.to_le_bytes()).collect();
        let img = VipsImage::new_from_memory_copy(&bytes, self.width as i32, self.height as i32, 3, BandFormat::Float)?;
        Ok(img.copy_with_opts(VOption::new().set("interpretation", Interpretation::Scrgb as i32))?)
    }
}

pub fn all() -> Vec<Reference> {
    vec![ramp(), patches(), detail()]
}

/// The references the round trip uses.
pub fn for_roundtrip() -> Vec<Reference> {
    vec![ramp(), patches()]
}

fn ramp() -> Reference {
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
    Reference { name: "ramp".into(), width: w, height: h, data }
}

pub const PATCH: usize = 64;

/// (label, primaries, colour in those primaries)
pub fn patch_list() -> Vec<(&'static str, Primaries, Rgb)> {
    let mut v = vec![("white", BT709, [1.0, 1.0, 1.0])];
    for (p, prefix) in [(BT709, "sRGB"), (P3, "P3"), (BT2020, "2020")] {
        let names: &[(&str, Rgb)] = if prefix == "sRGB" {
            &[("R", [1.0, 0.0, 0.0]), ("G", [0.0, 1.0, 0.0]), ("B", [0.0, 0.0, 1.0])]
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
            let label: &'static str = Box::leak(format!("{prefix} {n}").into_boxed_str());
            v.push((label, p, *c));
        }
    }
    v
}

fn patches() -> Reference {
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
    Reference { name: "patches".into(), width: w, height: h, data }
}

fn detail() -> Reference {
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
                (true, false) => if (x + y) % 2 == 0 { 0.2 } else { 1.0 },
                // zone plate, 0 … 4
                (false, false) => {
                    let (cx, cy) = ((x - w / 2) as f64 - 128.0, (y - h / 2) as f64 - 128.0);
                    2.0 + 2.0 * ((cx * cx + cy * cy) * std::f64::consts::PI / 256.0).cos()
                }
            };
            data.extend_from_slice(&[v as f32; 3]);
        }
    }
    Reference { name: "detail".into(), width: w, height: h, data }
}

pub fn run(out: &Path) -> Result<()> {
    let dir = out.join("refs");
    std::fs::create_dir_all(&dir)?;
    for r in all() {
        let v = dir.join(format!("{}.v", r.name));
        r.to_vips()?.write_to_file(v.to_str().unwrap())?;
        let png = dir.join(format!("{}-pq.png", r.name));
        write_pq_png(&r, &png)?;
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for v in &r.data {
            lo = lo.min(*v);
            hi = hi.max(*v);
        }
        println!(
            "{}: {}×{}, values {lo:.3} … {hi:.3} → {}, {}",
            r.name,
            r.width,
            r.height,
            v.display(),
            png.display()
        );
    }
    Ok(())
}

/// 16-bit PQ BT.2020 PNG with a `cICP` chunk (9/16/0/1), encoded here.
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
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut enc = png::Encoder::new(file, r.width as u32, r.height as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Sixteen);
    let mut w = enc.write_header()?;
    // cICP must come before IDAT.
    w.write_chunk(png::chunk::ChunkType(*b"cICP"), &[9, 16, 0, 1])?;
    w.write_image_data(&bytes)?;
    w.finish()?;
    Ok(())
}
