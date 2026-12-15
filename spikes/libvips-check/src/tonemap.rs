//! `tonemap`: HDR → SDR.
//!
//! 1. Confirm that libvips has no tone mapping: `scRGB2sRGB` clips.
//! 2. libultrahdr's tone mapper (Reinhard on max(R,G,B), the base image of
//!    `uhdrsave` from scRGB), reimplemented here and checked against real
//!    libultrahdr base images.
//! 3. A prototype: the ITU-R BT.2390 EETF on max(R,G,B), from the source's
//!    peak to SDR white (203 nits), hue-preserving.
//! 4. Speed on S13 (36 MP): Rust over a memory buffer (1 and N threads) and
//!    the Reinhard curve built from libvips arithmetic.
//! 5. The source's peak brightness: metadata (CLLI) vs measured.
//!
//! Writes `out/tm/…`, `out/tonemap.md` and `out/tonemap.tsv` (for `html`).

use std::fmt::Write as _;
use std::path::Path;
use std::time::Instant;

use anyhow::Result;
use rs_vips::VipsImage;
use rs_vips::enums::Kernel;
use rs_vips::voption::{Setter, VOption};

use crate::colour::{self, BT709, BT2020};
use crate::refs::{self, Reference};
use crate::roundtrip;

// ------------------------------------------------------------ curves

#[derive(Clone, Copy, Debug)]
pub(crate) enum Curve {
    /// What `scRGB2sRGB` does: clip at SDR white.
    Clip,
    /// libultrahdr's `ReinhardMap` with this headroom (× SDR white).
    Reinhard(f64),
    /// BT.2390 EETF from a source peak (× SDR white) down to SDR white.
    Bt2390(f64),
    /// Identity up to a knee (× SDR white), then extended Reinhard on the
    /// part above it, mapping the source peak to SDR white. Keeps the SDR
    /// range as it is and compresses only the highlights.
    Knee(f64, f64),
}

impl Curve {
    fn name(&self) -> String {
        match self {
            Curve::Clip => "clip (scRGB2sRGB)".into(),
            Curve::Reinhard(h) => format!("Reinhard, headroom {h:.2}"),
            Curve::Bt2390(p) => format!("BT.2390 EETF, source peak {p:.2}"),
            Curve::Knee(k, p) => format!("knee at {k:.2}, roll-off to source peak {p:.2}"),
        }
    }
    fn slug(&self) -> String {
        match self {
            Curve::Clip => "clip".into(),
            Curve::Reinhard(h) => format!("reinhard-{h:.1}"),
            Curve::Bt2390(p) => format!("bt2390-{p:.1}"),
            Curve::Knee(k, p) => format!("knee-{k:.2}-{p:.1}"),
        }
    }
}

/// Maps the max(R,G,B) of a pixel (× SDR white) to its SDR value.
pub(crate) struct Mapper {
    curve: Curve,
    // BT.2390 constants, in PQ.
    pq_lw: f64,
    max_lum: f64,
    ks: f64,
}

impl Mapper {
    pub(crate) fn new(curve: Curve) -> Mapper {
        let mut m = Mapper { curve, pq_lw: 0.0, max_lum: 0.0, ks: 0.0 };
        if let Curve::Bt2390(peak) = curve {
            m.pq_lw = colour::pq_encode(peak * colour::SDR_WHITE_NITS);
            m.max_lum = colour::pq_encode(colour::SDR_WHITE_NITS) / m.pq_lw;
            m.ks = 1.5 * m.max_lum - 0.5;
        }
        m
    }

    pub(crate) fn map(&self, y: f64) -> f64 {
        match self.curve {
            Curve::Clip => y.min(1.0),
            Curve::Reinhard(h) => y * (1.0 + y / (h * h)) / (1.0 + y),
            Curve::Bt2390(peak) => {
                if peak <= 1.0 {
                    return y.min(1.0);
                }
                // Normalised PQ of the input, relative to the source peak.
                let e1 = colour::pq_encode(y * colour::SDR_WHITE_NITS) / self.pq_lw;
                let e2 = if e1 < self.ks {
                    e1
                } else {
                    let t = (e1.min(1.0) - self.ks) / (1.0 - self.ks);
                    let (t2, t3) = (t * t, t * t * t);
                    (2.0 * t3 - 3.0 * t2 + 1.0) * self.ks + (t3 - 2.0 * t2 + t) * (1.0 - self.ks) + (-2.0 * t3 + 3.0 * t2) * self.max_lum
                };
                (colour::pq_decode(e2 * self.pq_lw) / colour::SDR_WHITE_NITS).min(1.0)
            }
            Curve::Knee(k, peak) => {
                if y <= k {
                    return y;
                }
                if peak <= 1.0 {
                    return y.min(1.0);
                }
                // Excess over the knee, in units of the room left (1 - k).
                let t = (y - k) / (1.0 - k);
                let tp = (peak - k) / (1.0 - k);
                (k + (1.0 - k) * t * (1.0 + t / (tp * tp)) / (1.0 + t)).min(1.0)
            }
        }
    }
}

/// Tone-maps interleaved RGB in place: scale each pixel so its max(R,G,B)
/// follows the curve (keeps hue and saturation; negative components, i.e.
/// outside BT.709, are left for the gamut clip at encode time).
fn tonemap_buffer(data: &mut [f32], curve: Curve, threads: usize) {
    let m = Mapper::new(curve);
    let px = data.len() / 3;
    let chunk = px.div_ceil(threads.max(1)) * 3;
    std::thread::scope(|s| {
        for part in data.chunks_mut(chunk.max(3)) {
            let m = &m;
            s.spawn(move || {
                for p in part.chunks_exact_mut(3) {
                    let y = p[0].max(p[1]).max(p[2]) as f64;
                    if y > 0.0 {
                        let k = (m.map(y) / y) as f32;
                        p[0] *= k;
                        p[1] *= k;
                        p[2] *= k;
                    }
                }
            });
        }
    });
}

/// The Reinhard curve built from libvips arithmetic (stays lazy, threaded
/// by libvips).
fn reinhard_vips(img: &VipsImage, h: f64) -> Result<VipsImage> {
    let r = img.extract_band(0)?;
    let g = img.extract_band(1)?;
    let b = img.extract_band(2)?;
    let m = r.maxpair(&g)?.maxpair(&b)?;
    // f(m)/m = (1 + m/h²) / (1 + m)
    let num = m.linear(&[1.0 / (h * h)], &[1.0])?;
    let den = m.linear(&[1.0], &[1.0])?;
    let k = num.divide(&den)?;
    Ok(img.extract_band_with_opts(0, VOption::new().set("n", 3))?.multiply(&k)?)
}

// ------------------------------------------------------------ helpers

fn to_ref(name: &str, img: &VipsImage) -> Result<Reference> {
    Ok(Reference {
        name: name.into(),
        width: img.get_width() as usize,
        height: img.get_height() as usize,
        data: roundtrip::floats(img)?,
    })
}

fn from_ref(r: &Reference) -> Result<VipsImage> {
    r.to_vips()
}

/// 8-bit sRGB JPEG (Q 90) of a BT.709 linear image, no colour metadata
/// left over from the source (LV-13).
fn save_sdr(r: &Reference, path: &Path) -> Result<()> {
    let img = from_ref(r)?.scRGB2sRGB()?;
    let mut img = img.copy()?;
    for f in ["icc-profile-data", "cicp-colour-primaries", "cicp-transfer-characteristics", "cicp-matrix-coefficients", "cicp-full-range-flag"] {
        let _ = img.remove(f);
    }
    img.jpegsave_with_opts(path.to_str().unwrap(), VOption::new().set("Q", 90))?;
    Ok(())
}

/// Luminance stats in × SDR white: max of max(R,G,B), its 99.9th and 99th
/// percentiles.
fn peaks(data: &[f32]) -> (f64, f64, f64) {
    let mut m: Vec<f32> = data.chunks_exact(3).map(|p| p[0].max(p[1]).max(p[2])).collect();
    m.sort_by(|a, b| a.total_cmp(b));
    let n = m.len();
    (m[n - 1] as f64, m[(n * 999 / 1000).min(n - 1)] as f64, m[(n * 99 / 100).min(n - 1)] as f64)
}

fn de(a: &[f32], b: &[f32]) -> (f64, f64) {
    let to2020 = colour::convert(&BT709, &BT2020);
    let n = a.len() / 3;
    let mut all: Vec<f64> = (0..n)
        .map(|i| {
            let p = [a[3 * i] as f64, a[3 * i + 1] as f64, a[3 * i + 2] as f64];
            let q = [b[3 * i] as f64, b[3 * i + 1] as f64, b[3 * i + 2] as f64];
            colour::delta_e_itp(colour::itp(p, &to2020), colour::itp(q, &to2020))
        })
        .collect();
    let mean = all.iter().sum::<f64>() / n as f64;
    all.sort_by(|x, y| x.total_cmp(y));
    (mean, all[(n * 99 / 100).min(n - 1)])
}

/// Decoded SDR (BT.709 linear, clipped to 0…1) of a tone-mapped buffer, as
/// it ends up in an 8-bit sRGB file.
fn as_sdr(data: &[f32]) -> Vec<f32> {
    data.iter().map(|v| v.clamp(0.0, 1.0)).collect()
}

// ------------------------------------------------------------ run

struct Item {
    source: String,
    label: String,
    file: String,
    text: String,
}

pub fn run(out: &Path, samples: &Path) -> Result<()> {
    std::fs::create_dir_all(out.join("tm"))?;
    let mut md = String::new();
    let mut items: Vec<Item> = Vec::new();

    // ---- 1. libvips clips
    md.push_str("## libvips without tone mapping\n\n");
    let ramp = refs::for_roundtrip().into_iter().find(|r| r.name == "ramp").unwrap();
    let s = from_ref(&ramp)?.scRGB2sRGB()?;
    let bytes = s.write_to_memory();
    let at = |v: f64| {
        let x = ((v / 10.0).powf(1.0 / 2.2) * 1023.0).round() as usize;
        bytes[3 * x]
    };
    let _ = writeln!(
        md,
        "`scRGB2sRGB` on the ramp (top row, 0–10× SDR white): 0.5× → {}, 1× → {}, 2× → {}, 4× → {}, 10× → {} (of 255). Everything above SDR white clips to 255. libvips 8.19.0 has no HDR → SDR tone mapping operation (`vips -l`: only `tonelut`, a Lab tone curve).\n",
        at(0.5),
        at(1.0),
        at(2.0),
        at(4.0),
        at(10.0)
    );

    // ---- sources (display size)
    let mut sources: Vec<(String, Reference, String, Option<f64>)> = Vec::new();
    for r in refs::for_roundtrip() {
        sources.push((r.name.clone(), r.clone_ref(), format!("refs/{}-pq.png", r.name), None));
    }
    for (id, file) in [("S3", "lr/sample.avif"), ("S4", "lr/sample.jxl"), ("S7", "fh.png"), ("S13", "lr/sample-large.jxl")] {
        let img = VipsImage::new_from_file(samples.join(file).to_str().unwrap())?;
        let clli = roundtrip::int(&img, "clli-max-content-light-level").map(|n| n as f64 / colour::SDR_WHITE_NITS);
        let mut lin = roundtrip::decode(&img)?.image;
        if lin.get_width() > 1600 {
            lin = lin.resize_with_opts(1600.0 / lin.get_width() as f64, VOption::new().set("kernel", Kernel::Mitchell as i32))?;
        }
        // The page shows the source as a PQ PNG written by the spike.
        let r = to_ref(id, &lin)?;
        let png = format!("tm/{id}-source-pq.png");
        refs::write_pq_png(&r, &out.join(&png))?;
        sources.push((id.into(), r, png, clli));
    }

    // ---- 5. peaks
    md.push_str("## The source's peak brightness\n\nMeasured on the display-size image (S7 and S13 are shrunk to 1600 wide, which averages small highlights away). MaxCLL is defined on the source's own RGB (BT.2020 here), so it's measured both ways.\n\n| Source | CLLI MaxCLL (metadata) | Max of max(R,G,B), BT.709 | Max of max(R,G,B), BT.2020 | 99.9th percentile (BT.709) | 99th percentile |\n| --- | --- | --- | --- | --- | --- |\n");
    for (name, r, _, clli) in &sources {
        let (mx, p999, p99) = peaks(&r.data);
        let to2020 = colour::convert(&BT709, &BT2020);
        let mx2020 = r
            .data
            .chunks_exact(3)
            .map(|p| colour::mul(&to2020, [p[0] as f64, p[1] as f64, p[2] as f64]).iter().cloned().fold(f64::MIN, f64::max))
            .fold(0.0, f64::max);
        let c = clli.map(|v| format!("{:.2}× ({:.0} nits)", v, v * colour::SDR_WHITE_NITS)).unwrap_or_else(|| "–".into());
        let _ = writeln!(
            md,
            "| {name} | {c} | {mx:.2}× ({:.0} nits) | {mx2020:.2}× ({:.0} nits) | {p999:.2}× | {p99:.2}× |",
            mx * colour::SDR_WHITE_NITS,
            mx2020 * colour::SDR_WHITE_NITS
        );
    }
    md.push('\n');

    // ---- 2 + 3. curves, against libultrahdr's base image
    md.push_str("## Curves\n\nAll on max(R,G,B), keeping hue. SDR value of a grey at 0.5 / 1 / 2 / 4 / 8× SDR white for each curve (BT.2390 with a source peak of 10×):\n\n");
    for c in [Curve::Clip, Curve::Reinhard(10000.0 / 203.0), Curve::Reinhard(10.0), Curve::Bt2390(10.0), Curve::Bt2390(5.0), Curve::Knee(0.75, 10.0)] {
        let m = Mapper::new(c);
        let _ = writeln!(
            md,
            "- {}: {:.3} / {:.3} / {:.3} / {:.3} / {:.3}",
            c.name(),
            m.map(0.5),
            m.map(1.0),
            m.map(2.0),
            m.map(4.0),
            m.map(8.0)
        );
    }
    md.push_str("\n| Source | Curve | ΔE ITP vs libultrahdr's base image (mean / p99) | SDR mean luminance (× SDR white) |\n| --- | --- | --- | --- |\n");
    for (name, r, ref_img, _) in &sources {
        let (peak, _, _) = peaks(&r.data);
        let peak = peak.max(1.0);
        // libultrahdr: uhdrsave from scRGB, then the base image.
        let uhdr_rel = format!("tm/{name}-libultrahdr.jpg");
        from_ref(r)?.uhdrsave_with_opts(out.join(&uhdr_rel).to_str().unwrap(), VOption::new().set("Q", 95))?;
        let base_img = VipsImage::new_from_file(out.join(&uhdr_rel).to_str().unwrap())?;
        let base = roundtrip::floats(&roundtrip::decode(&base_img)?.image)?;
        // A plain JPEG of the base alone, for viewing it as SDR.
        let base_rel = format!("tm/{name}-libultrahdr-base.jpg");
        let mut b = base_img.copy()?;
        for f in ["gainmap-data", "gainmap", "gainmap-max-content-boost", "gainmap-min-content-boost", "gainmap-gamma", "gainmap-offset-sdr", "gainmap-offset-hdr"] {
            let _ = b.remove(f);
        }
        b.jpegsave_with_opts(out.join(&base_rel).to_str().unwrap(), VOption::new().set("Q", 95))?;
        let lum = |d: &[f32]| d.chunks_exact(3).map(|p| 0.2126 * p[0] as f64 + 0.7152 * p[1] as f64 + 0.0722 * p[2] as f64).sum::<f64>() / (d.len() / 3) as f64;
        let _ = writeln!(md, "| {name} | libultrahdr base image (uhdrsave from scRGB) | – | {:.3} |", lum(&base));
        items.push(Item {
            source: name.clone(),
            label: "libultrahdr base image".into(),
            file: base_rel,
            text: format!("Reinhard with headroom 49.26 (libultrahdr's own); mean luminance {:.3}", lum(&base)),
        });

        for c in [Curve::Clip, Curve::Reinhard(10000.0 / 203.0), Curve::Reinhard(peak), Curve::Bt2390(peak), Curve::Knee(0.75, peak)] {
            let mut d = r.data.clone();
            tonemap_buffer(&mut d, c, 8);
            let sdr = as_sdr(&d);
            let (mean, p99) = de(&base, &sdr);
            let rel = format!("tm/{name}-{}.jpg", c.slug());
            save_sdr(&Reference { name: String::new(), width: r.width, height: r.height, data: d }, &out.join(&rel))?;
            let _ = writeln!(md, "| {name} | {} | {mean:.2} / {p99:.2} | {:.3} |", c.name(), lum(&sdr));
            items.push(Item {
                source: name.clone(),
                label: c.name(),
                file: rel,
                text: format!("mean luminance {:.3}; ΔE ITP vs libultrahdr's base: mean {mean:.2}, p99 {p99:.2}", lum(&sdr)),
            });
        }
        items.push(Item { source: name.clone(), label: "HDR source (PQ)".into(), file: ref_img.clone(), text: "for comparison, on an HDR display".into() });
    }
    md.push('\n');

    // ---- 4. speed on S13
    md.push_str("## Speed on S13 (7360×4912, 36 MP)\n\n| Step | Time |\n| --- | --- |\n");
    let t0 = Instant::now();
    let s13 = VipsImage::new_from_file(samples.join("lr/sample-large.jxl").to_str().unwrap())?;
    let lin = roundtrip::decode(&s13)?.image;
    let mut buf = roundtrip::floats(&lin)?;
    let t_load = t0.elapsed();
    let (peak, _, _) = peaks(&buf);
    let mut times = Vec::new();
    for (curve, threads) in [(Curve::Reinhard(peak), 1), (Curve::Knee(0.75, peak), 1), (Curve::Bt2390(peak), 1), (Curve::Bt2390(peak), num_threads())] {
        let mut d = buf.clone();
        let t = Instant::now();
        tonemap_buffer(&mut d, curve, threads);
        times.push((format!("{} in Rust, {threads} thread(s)", curve.name()), t.elapsed()));
    }
    let t = Instant::now();
    let v = reinhard_vips(&lin, peak)?;
    let _ = v.write_to_memory();
    times.push(("Reinhard with libvips arithmetic (maxpair, linear, divide, multiply), evaluated to memory".to_string(), t.elapsed()));
    let t = Instant::now();
    tonemap_buffer(&mut buf, Curve::Bt2390(peak), num_threads());
    let r = Reference { name: String::new(), width: lin.get_width() as usize, height: lin.get_height() as usize, data: buf };
    save_sdr(&r, &out.join("tm/S13-full-bt2390.jpg"))?;
    let t_save = t.elapsed();
    let _ = writeln!(md, "| Load S13 (jxlload), decode to scRGB, copy to a Rust buffer | {:.2} s |", t_load.as_secs_f64());
    let _ = writeln!(md, "| (S13 at full size: peak max(R,G,B) {peak:.2}× = {:.0} nits) | |", peak * colour::SDR_WHITE_NITS);
    for (l, d) in &times {
        let _ = writeln!(md, "| {l} | {:.2} s |", d.as_secs_f64());
    }
    let _ = writeln!(md, "| BT.2390 ({} threads), buffer back to libvips, scRGB2sRGB, JPEG Q 90 | {:.2} s |", num_threads(), t_save.as_secs_f64());
    let _ = writeln!(md, "\nMachine: {} logical CPUs.", num_threads());

    std::fs::write(out.join("tonemap.md"), &md)?;
    let mut tsv = String::from("source\tlabel\tfile\ttext\n");
    for i in &items {
        let _ = writeln!(tsv, "{}\t{}\t{}\t{}", i.source, i.label, i.file, i.text.replace('\t', " "));
    }
    std::fs::write(out.join("tonemap.tsv"), tsv)?;
    println!("{md}");
    Ok(())
}

fn num_threads() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4)
}

trait CloneRef {
    fn clone_ref(&self) -> Reference;
}

impl CloneRef for Reference {
    fn clone_ref(&self) -> Reference {
        Reference { name: self.name.clone(), width: self.width, height: self.height, data: self.data.clone() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bt2390_keeps_shadows_and_maps_peak_to_white() {
        let m = Mapper::new(Curve::Bt2390(10.0));
        assert!((m.map(0.1) - 0.1).abs() < 1e-3);
        assert!((m.map(10.0) - 1.0).abs() < 1e-3);
        // monotonic
        let mut last = 0.0;
        for i in 1..1000 {
            let v = m.map(i as f64 / 100.0);
            assert!(v >= last - 1e-9);
            last = v;
        }
    }

    #[test]
    fn knee_is_identity_below_and_maps_peak_to_white() {
        let m = Mapper::new(Curve::Knee(0.75, 4.0));
        assert!((m.map(0.5) - 0.5).abs() < 1e-12);
        assert!((m.map(4.0) - 1.0).abs() < 1e-9);
        // slope 1 at the knee
        let d = (m.map(0.75 + 1e-6) - m.map(0.75)) / 1e-6;
        assert!((d - 1.0).abs() < 1e-3);
    }

    #[test]
    fn reinhard_matches_libultrahdr_formula() {
        let m = Mapper::new(Curve::Reinhard(49.26));
        assert!((m.map(1.0) - 0.5002).abs() < 1e-3);
    }
}
