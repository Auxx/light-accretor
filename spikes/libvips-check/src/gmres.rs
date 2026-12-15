//! `gainmap-res`: the gain map's resolution and filtering (D-2.6, an open
//! question of the MVP, for REQ-HDR).
//!
//! For each HDR source: the base image is the knee tone map (0.75, peak =
//! 99.9th percentile) in Display P3, 8 bit, as in Task 9. The 3-band gain
//! map, log2((HDR + 1/64) / (SDR + 1/64)) per channel in Display P3, is
//! computed at full resolution and then reduced to 1/2 or 1/4 with one of
//! these filters:
//!
//! - `point`: the top-left pixel of each block (Task 9's prototype);
//! - `box`: the mean of the block's log gains;
//! - `max`: the largest log gain in the block, per channel;
//! - `box+max`: the max where some pixel of the block needs more than 1.4×
//!   its base (log2 gain > 0.5, a highlight), else the mean. (A cheap way to
//!   keep speculars without a halo everywhere.)
//!
//! Each is saved with `uhdrsave` (Q 90), loaded again, rendered at full boost
//! with `UHDR2scRGB` (bilinear upsampling, as viewers do) and compared with
//! the source clipped to Display P3.
//!
//! Writes `out/gmres/…` and `out/gmres.md`.

use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context, Result};
use rs_vips::VipsImage;
use rs_vips::enums::{BandFormat, Interpretation};
use rs_vips::voption::{Setter, VOption};

use crate::colour::{self, BT709, BT2020, P3};
use crate::refs::{self, Reference};
use crate::roundtrip;
use crate::tonemap::{Curve, Mapper};

const K: f32 = 1.0 / 64.0;

#[derive(Clone, Copy, PartialEq)]
enum Filter {
    Point,
    Box,
    Max,
    BoxMax,
}

impl Filter {
    fn name(self) -> &'static str {
        match self {
            Filter::Point => "point",
            Filter::Box => "box",
            Filter::Max => "max",
            Filter::BoxMax => "box+max",
        }
    }
}

struct Prepared {
    w: usize,
    h: usize,
    /// Expected HDR: the source clipped to P3 (≥ 0), back in BT.709.
    want: Vec<f32>,
    /// Base image, sRGB-encoded P3, 8 bit.
    base: Vec<u8>,
    /// Full-resolution log2 gain per channel.
    gain: Vec<f32>,
    /// log2 gain of a pixel at SDR white with an unclipped base: 0.
    peak: f64,
}

fn prepare(r: &Reference) -> Prepared {
    let (w, h) = (r.width, r.height);
    let to = colour::convert(&BT709, &P3);
    let back = colour::convert(&P3, &BT709);
    let mut m: Vec<f32> = r.data.chunks_exact(3).map(|p| p[0].max(p[1]).max(p[2])).collect();
    m.sort_by(|a, b| a.total_cmp(b));
    let peak = (m[(m.len() * 999 / 1000).min(m.len() - 1)] as f64).max(1.0);
    let mapper = Mapper::new(Curve::Knee(0.75, peak));
    let oetf = |v: f64| if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    let eotf = |v: f64| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    let mut want = Vec::with_capacity(w * h * 3);
    let mut base = Vec::with_capacity(w * h * 3);
    let mut gain = Vec::with_capacity(w * h * 3);
    for i in 0..w * h {
        let p3 = colour::mul(&to, r.pixel(i)).map(|v| v.max(0.0));
        want.extend(colour::mul(&back, p3).map(|v| v as f32));
        let mx = p3[0].max(p3[1]).max(p3[2]);
        let f = if mx > 0.0 { mapper.map(mx) / mx } else { 0.0 };
        for c in 0..3 {
            let q = (oetf((p3[c] * f).clamp(0.0, 1.0)) * 255.0).round();
            base.push(q as u8);
            let sdr = eotf(q / 255.0);
            gain.push((((p3[c] as f32) + K) / (sdr as f32 + K)).log2());
        }
    }
    Prepared { w, h, want, base, gain, peak }
}

/// Reduce the full-resolution log gain by `s` with `f`.
fn reduce(p: &Prepared, s: usize, f: Filter) -> (Vec<f32>, usize, usize) {
    if s == 1 {
        return (p.gain.clone(), p.w, p.h);
    }
    let (gw, gh) = (p.w.div_ceil(s), p.h.div_ceil(s));
    let mut out = vec![0f32; gw * gh * 3];
    for gy in 0..gh {
        for gx in 0..gw {
            for c in 0..3 {
                let (mut sum, mut n, mut mx) = (0f32, 0f32, f32::MIN);
                for y in gy * s..((gy + 1) * s).min(p.h) {
                    for x in gx * s..((gx + 1) * s).min(p.w) {
                        let v = p.gain[3 * (y * p.w + x) + c];
                        sum += v;
                        n += 1.0;
                        mx = mx.max(v);
                    }
                }
                let mean = sum / n;
                out[3 * (gy * gw + gx) + c] = match f {
                    Filter::Point => p.gain[3 * (gy * s * p.w + gx * s) + c],
                    Filter::Box => mean,
                    Filter::Max => mx,
                    // A block with a highlight (some pixel needs more than
                    // its base can give, i.e. gain > ~0 above white) keeps
                    // the max; flat blocks keep the mean.
                    Filter::BoxMax => {
                        if mx > 0.5 { mx } else { mean }
                    }
                };
            }
        }
    }
    (out, gw, gh)
}

struct Row {
    source: String,
    variant: String,
    gm: String,
    de_max: f64,
    de_p99: f64,
    de_mean: f64,
    peak_ratio: f64,
    p999_ratio: f64,
    over: f64,
    size: u64,
}

fn de(want: &[f32], got: &[f32]) -> (f64, f64, f64, f64) {
    let to2020 = colour::convert(&BT709, &BT2020);
    let n = want.len() / 3;
    let mut all = Vec::with_capacity(n);
    let (mut mx, mut sum, mut over) = (0f64, 0f64, 0usize);
    for i in 0..n {
        let p = [want[3 * i] as f64, want[3 * i + 1] as f64, want[3 * i + 2] as f64];
        let q = [got[3 * i] as f64, got[3 * i + 1] as f64, got[3 * i + 2] as f64];
        let d = colour::delta_e_itp(colour::itp(p, &to2020), colour::itp(q, &to2020));
        let yp = 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
        let yq = 0.2126 * q[0] + 0.7152 * q[1] + 0.0722 * q[2];
        if yp >= 1.0 / colour::SDR_WHITE_NITS {
            mx = mx.max(d);
        }
        // Halo: brighter than the source by more than 10% and above SDR white.
        if yq > 1.0 && yq > 1.1 * yp {
            over += 1;
        }
        sum += d;
        all.push(d);
    }
    all.sort_by(|a, b| a.total_cmp(b));
    (mx, all[(n * 99 / 100).min(n - 1)], sum / n as f64, 100.0 * over as f64 / n as f64)
}

fn maxes(d: &[f32]) -> (f64, f64) {
    let mut m: Vec<f32> = d.chunks_exact(3).map(|p| p[0].max(p[1]).max(p[2])).collect();
    m.sort_by(|a, b| a.total_cmp(b));
    (m[m.len() - 1] as f64, m[(m.len() * 999 / 1000).min(m.len() - 1)] as f64)
}

fn one(out: &Path, name: &str, p: &Prepared, s: usize, f: Filter, p3_icc: &[u8]) -> Result<Row> {
    let (g, gw, gh) = reduce(p, s, f);
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
    for px in g.chunks_exact(3) {
        for c in 0..3 {
            lo[c] = lo[c].min(px[c]);
            hi[c] = hi[c].max(px[c]);
        }
    }
    for c in 0..3 {
        if hi[c] - lo[c] < 1e-3 {
            hi[c] = lo[c] + 1e-3;
        }
    }
    let gm: Vec<u8> = g
        .chunks_exact(3)
        .flat_map(|px| [0, 1, 2].map(|c| (((px[c] - lo[c]) / (hi[c] - lo[c])) * 255.0).round().clamp(0.0, 255.0) as u8))
        .collect();
    let mut img = VipsImage::new_from_memory_copy(&p.base, p.w as i32, p.h as i32, 3, BandFormat::Uchar)?
        .copy_with_opts(VOption::new().set("interpretation", Interpretation::Srgb as i32))?;
    let gm_img = VipsImage::new_from_memory_copy(&gm, gw as i32, gh as i32, 3, BandFormat::Uchar)?
        .copy_with_opts(VOption::new().set("interpretation", Interpretation::Srgb as i32))?;
    let max_boost = hi.map(|v| (v as f64).exp2());
    let min_boost = lo.map(|v| (v as f64).exp2());
    img.set_blob_copy("icc-profile-data", p3_icc)?;
    img.set_array_double("gainmap-max-content-boost", &max_boost)?;
    img.set_array_double("gainmap-min-content-boost", &min_boost)?;
    img.set_array_double("gainmap-gamma", &[1.0, 1.0, 1.0])?;
    img.set_array_double("gainmap-offset-sdr", &[K as f64; 3])?;
    img.set_array_double("gainmap-offset-hdr", &[K as f64; 3])?;
    img.set_double("gainmap-hdr-capacity-min", 1.0)?;
    img.set_double("gainmap-hdr-capacity-max", max_boost.iter().cloned().fold(1.0, f64::max))?;
    img.set_int("gainmap-use-base-cg", 1)?;
    img.set_image("gainmap", &gm_img)?;
    let rel = format!("gmres/{name}-{s}-{}.jpg", f.name().replace('+', "-"));
    let path = out.join(&rel);
    img.uhdrsave_with_opts(path.to_str().unwrap(), VOption::new().set("Q", 90))?;
    let back = VipsImage::new_from_file(path.to_str().unwrap())?;
    let g2 = back.get_gainmap().context("no gain map")?;
    let got = roundtrip::floats(&back.UHDR2scRGB()?)?;
    let (de_max, de_p99, de_mean, over) = de(&p.want, &got);
    let (wm, w999) = maxes(&p.want);
    let (gm_, g999) = maxes(&got);
    Ok(Row {
        source: name.into(),
        variant: if s == 1 { "full".into() } else { format!("1/{s} {}", f.name()) },
        gm: format!("{}×{}", g2.get_width(), g2.get_height()),
        de_max,
        de_p99,
        de_mean,
        peak_ratio: gm_ / wm,
        p999_ratio: g999 / w999,
        over,
        size: std::fs::metadata(&path)?.len(),
    })
}

/// Small speculars: 1×1, 2×2 and 3×3 dots at 8× SDR white on a textured
/// 0.2–0.6 background, plus a 1-px bright line.
fn speculars() -> Reference {
    let (w, h) = (512usize, 256usize);
    let mut data = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        for x in 0..w {
            let t = 0.4 + 0.2 * ((x as f64 * 0.07).sin() * (y as f64 * 0.05).cos());
            data.extend([t as f32, (t * 0.9) as f32, (t * 0.8) as f32]);
        }
    }
    let mut set = |x: usize, y: usize, v: f32| data[3 * (y * w + x)..3 * (y * w + x) + 3].copy_from_slice(&[v, v * 0.95, v * 0.85]);
    for (i, size) in [1usize, 2, 3].iter().enumerate() {
        for k in 0..8 {
            let (x0, y0) = (20 + k * 60 + i * 7, 30 + i * 70 + (k % 3));
            for dy in 0..*size {
                for dx in 0..*size {
                    set(x0 + dx, y0 + dy, 8.0);
                }
            }
        }
    }
    for x in 10..500 {
        set(x, 240, 6.0);
    }
    Reference { name: "speculars".into(), width: w, height: h, data }
}

pub fn run(out: &Path, samples: &Path) -> Result<()> {
    std::fs::create_dir_all(out.join("gmres"))?;
    let p3_icc = VipsImage::new_from_file(samples.join("lr/sample-sdr2.jpg").to_str().unwrap())?.get_blob("icc-profile-data")?;
    let mut sources: Vec<Reference> = refs::for_roundtrip();
    sources.push(crate::resizing::highlights());
    sources.push(speculars());
    for (id, file) in [
        ("S1", "resolve/pq.png"),
        ("S2", "resolve/hlg.png"),
        ("S3", "lr/sample.avif"),
        ("S4", "lr/sample.jxl"),
        ("S7", "fh.png"),
        ("S13", "lr/sample-large.jxl"),
    ] {
        let mut img = VipsImage::new_from_file(samples.join(file).to_str().unwrap())?;
        if id == "S1" || id == "S2" {
            // Resolve PNGs: CICP from the ICC profile's cicp tag.
            img = img.copy()?;
            let _ = img.remove("icc-profile-data");
            img.set_int("cicp-colour-primaries", 9)?;
            img.set_int("cicp-transfer-characteristics", if id == "S1" { 16 } else { 18 })?;
            img.set_int("cicp-matrix-coefficients", 0)?;
            img.set_int("cicp-full-range-flag", 1)?;
        }
        let lin = roundtrip::decode(&img)?.image;
        sources.push(Reference {
            name: id.into(),
            width: lin.get_width() as usize,
            height: lin.get_height() as usize,
            data: roundtrip::floats(&lin)?,
        });
    }

    let mut rows = Vec::new();
    for r in &sources {
        let p = prepare(r);
        eprintln!("{}: {}×{}, peak {:.2}", r.name, p.w, p.h, p.peak);
        let mut variants = vec![(1, Filter::Point)];
        for s in [2, 4] {
            for f in [Filter::Point, Filter::Box, Filter::Max, Filter::BoxMax] {
                variants.push((s, f));
            }
        }
        for (s, f) in variants {
            let row = one(out, &r.name, &p, s, f, &p3_icc)?;
            eprintln!(
                "  {:<14} gm {:<10} ΔE max {:6.2} p99 {:5.2} mean {:5.2} peak {:5.3} p99.9 {:5.3} over {:5.2}% {} KB",
                row.variant,
                row.gm,
                row.de_max,
                row.de_p99,
                row.de_mean,
                row.peak_ratio,
                row.p999_ratio,
                row.over,
                row.size / 1024
            );
            rows.push(row);
        }
    }

    let mut md = String::from(
        "# Gain map resolution and filtering\n\nBase: knee 0.75 → Display P3 8 bit. Gain map: 3 bands, computed at full resolution, then reduced. uhdrsave Q 90; rendered with UHDR2scRGB at full boost; compared with the source clipped to P3. *peak*: max of max(R,G,B) of the rendition / of the source; *p99.9*: the same for the 99.9th percentile; *over*: pixels above SDR white and more than 10% brighter than the source (halo).\n\n| Source | Gain map | Size | ΔE ITP max | p99 | mean | peak | p99.9 | over | File |\n| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |\n",
    );
    for r in &rows {
        let _ = writeln!(
            md,
            "| {} | {} | {} | {:.2} | {:.2} | {:.2} | {:.3} | {:.3} | {:.2}% | {} KB |",
            r.source, r.variant, r.gm, r.de_max, r.de_p99, r.de_mean, r.peak_ratio, r.p999_ratio, r.over, r.size / 1024
        );
    }
    std::fs::write(out.join("gmres.md"), &md)?;
    println!("{md}");
    Ok(())
}
