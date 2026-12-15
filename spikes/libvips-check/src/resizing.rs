//! `resize`: resizing HDR images.
//!
//! 1. Kernels: `resize` of scRGB float references with every libvips kernel.
//!    Do values above SDR white survive, does fine detail keep its average
//!    brightness (the gamma-space resize bug), how much ringing is there
//!    around bright highlights?
//! 2. `thumbnail_image` against `resize`, for scRGB, CICP (PQ), ICC and
//!    float JPEG XL input, with and without `linear`.
//! 3. The fits Light Accretor offers, and `size: down` (no enlarging).
//!
//! Writes `out/resize.md` and PQ PNGs of the ringing test to `out/rs/`.

use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context, Result};
use rs_vips::VipsImage;
use rs_vips::enums::{Interesting, Kernel, Size};
use rs_vips::voption::{Setter, VOption};

use crate::colour::{self, BT709, BT2020};
use crate::refs::{self, Reference};
use crate::roundtrip;

const KERNELS: &[(&str, Kernel)] = &[
    ("nearest", Kernel::Nearest),
    ("linear", Kernel::Linear),
    ("cubic", Kernel::Cubic),
    ("mitchell", Kernel::Mitchell),
    ("lanczos2", Kernel::Lanczos2),
    ("lanczos3", Kernel::Lanczos3),
    ("mks2013", Kernel::Mks2013),
    ("mks2021", Kernel::Mks2021),
];

/// 256×256 at 0.18 (mid grey) with an 8×8 square and a 1-pixel vertical
/// line at 10× SDR white: highlights to ring around.
pub(crate) fn highlights() -> Reference {
    let (w, h) = (256usize, 256usize);
    let mut data = vec![0.18f32; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            let bright = (x >= 64 && x < 72 && y >= 64 && y < 72) || (x == 180 && y >= 32 && y < 224);
            if bright {
                data[3 * (y * w + x)..3 * (y * w + x) + 3].copy_from_slice(&[10.0; 3]);
            }
        }
    }
    Reference { name: "highlights".into(), width: w, height: h, data }
}

fn detail() -> Reference {
    refs::all().into_iter().find(|r| r.name == "detail").unwrap()
}

/// Mean of the first channel over a rectangle.
fn mean(img: &[f32], w: usize, x0: usize, y0: usize, x1: usize, y1: usize) -> f64 {
    let mut s = 0.0;
    for y in y0..y1 {
        for x in x0..x1 {
            s += img[3 * (y * w + x)] as f64;
        }
    }
    s / ((x1 - x0) * (y1 - y0)) as f64
}

/// Average brightness of the detail quadrants after a resize, relative to
/// the original (in %). Skips a margin at the quadrant borders.
fn quadrant_errors(orig: &Reference, out: &[f32], ow: usize, oh: usize) -> [f64; 4] {
    let (w, h) = (orig.width, orig.height);
    let q = |img: &[f32], iw: usize, ih: usize, qx: usize, qy: usize| {
        let (mx, my) = (iw / 16, ih / 16);
        let (x0, y0) = (qx * iw / 2 + mx, qy * ih / 2 + my);
        mean(img, iw, x0, y0, x0 + iw / 2 - 2 * mx, y0 + ih / 2 - 2 * my)
    };
    let mut e = [0.0; 4];
    for (i, (qx, qy)) in [(0, 0), (1, 0), (0, 1), (1, 1)].iter().enumerate() {
        let a = q(&orig.data, w, h, *qx, *qy);
        let b = q(out, ow, oh, *qx, *qy);
        e[i] = 100.0 * (b - a) / a;
    }
    e
}

fn floats_of(img: &VipsImage) -> Result<(Vec<f32>, usize, usize)> {
    Ok((roundtrip::floats(img)?, img.get_width() as usize, img.get_height() as usize))
}

pub fn run(out: &Path, samples: &Path) -> Result<()> {
    std::fs::create_dir_all(out.join("rs"))?;
    let mut md = String::new();
    kernels(out, &mut md)?;
    thumbnail_vs_resize(&mut md, out, samples)?;
    fits(&mut md, samples)?;
    std::fs::write(out.join("resize.md"), &md)?;
    println!("{md}");
    Ok(())
}

// ------------------------------------------------------------ 1. kernels

fn kernels(out: &Path, md: &mut String) -> Result<()> {
    let det = detail();
    let hl = highlights();
    let det_img = det.to_vips()?;
    let hl_img = hl.to_vips()?;
    refs::write_pq_png(&hl, &out.join("rs/highlights-pq.png"))?;

    md.push_str("## Kernels (`resize` on scRGB float)\n\n");
    md.push_str("Detail: average brightness of each quadrant after the resize, relative to before (1-px lines 0/1, lines 0/4, checkerboard 0.2/1, zone plate 0–4). Highlights: an 8×8 square and a 1-px line at 10× SDR white on 0.18 grey; *peak* is the brightest output pixel, *undershoot* how far the darkest pixel falls below the grey (negative values = below black), *energy* the total light after/before.\n\n");
    md.push_str("| Kernel | Scale | Detail quadrants (Δ %) | Max (detail) | Min (detail) | Highlights: peak | Undershoot vs 0.18 grey | Energy | NaN/Inf |\n| --- | --- | --- | --- | --- | --- | --- | --- | --- |\n");
    for (name, k) in KERNELS {
        for scale in [0.5, 0.3, 0.125] {
            let o = || VOption::new().set("kernel", *k as i32);
            let d = det_img.resize_with_opts(scale, o())?;
            let (dv, dw, dh) = floats_of(&d)?;
            let qe = quadrant_errors(&det, &dv, dw, dh);
            let dmax = dv.iter().cloned().fold(f32::MIN, f32::max);
            let dmin = dv.iter().cloned().fold(f32::MAX, f32::min);
            let r = hl_img.resize_with_opts(scale, o())?;
            let (rv, rw, rh) = floats_of(&r)?;
            let bad = dv.iter().chain(&rv).filter(|v| !v.is_finite()).count();
            let peak = rv.iter().cloned().fold(f32::MIN, f32::max);
            let low = rv.iter().cloned().fold(f32::MAX, f32::min);
            let e_in: f64 = hl.data.iter().map(|v| *v as f64).sum();
            let e_out: f64 = rv.iter().map(|v| *v as f64).sum::<f64>() * (hl.width * hl.height) as f64 / (rw * rh) as f64;
            let _ = writeln!(
                md,
                "| {name} | {scale} | {:+.1} / {:+.1} / {:+.1} / {:+.1} | {:.2} | {:.2} | {:.2} | {:.3} ({:+.0}% of the grey) | {:.3} | {bad} |",
                qe[0], qe[1], qe[2], qe[3], dmax, dmin, peak, 0.18 - low, 100.0 * (low - 0.18) / 0.18, e_out / e_in
            );
            if scale == 0.3 {
                let rr = Reference { name: String::new(), width: rw, height: rh, data: rv };
                refs::write_pq_png(&rr, &out.join(format!("rs/highlights-{name}.png")))?;
            }
        }
    }

    // The gamma-space resize bug: resizing encoded signal values.
    md.push_str("\n### Resizing encoded values instead of linear light (lanczos3, 0.5)\n\n| Image resized | Detail quadrants (Δ %) |\n| --- | --- |\n");
    let lin = det_img.resize_with_opts(0.5, VOption::new().set("kernel", Kernel::Lanczos3 as i32))?;
    let (lv, lw, lh) = floats_of(&lin)?;
    let q = quadrant_errors(&det, &lv, lw, lh);
    let _ = writeln!(md, "| scRGB (linear light) | {:+.1} / {:+.1} / {:+.1} / {:+.1} |", q[0], q[1], q[2], q[3]);
    for (label, prim, tf, depth) in [("PQ BT.2020, 16 bit", 9, 16, 16), ("HLG BT.2020, 16 bit", 9, 18, 16), ("sRGB, 8 bit", 1, 13, 8)] {
        let enc = det_img.scRGB2CICP_with_opts(
            VOption::new().set("colour_primaries", prim).set("transfer_characteristics", tf).set("depth", depth),
        )?;
        let small = enc.resize_with_opts(0.5, VOption::new().set("kernel", Kernel::Lanczos3 as i32))?;
        let dec = roundtrip::decode(&small)?;
        let (v, w, h) = floats_of(&dec.image)?;
        let q = quadrant_errors(&det, &v, w, h);
        let _ = writeln!(md, "| {label} (signal values) | {:+.1} / {:+.1} / {:+.1} / {:+.1} |", q[0], q[1], q[2], q[3]);
    }
    md.push('\n');
    Ok(())
}

// ------------------------------------------------------------ 2. thumbnail

fn describe(img: &VipsImage) -> String {
    let cicp = match (roundtrip::int(img, "cicp-colour-primaries"), roundtrip::int(img, "cicp-transfer-characteristics")) {
        (Some(p), Some(t)) => format!(", CICP {p}/{t}"),
        _ => String::new(),
    };
    let icc = if img.get_typeof("icc-profile-data").map(|t| t != 0).unwrap_or(false) { ", ICC" } else { "" };
    format!(
        "{}×{} {:?} {:?}{cicp}{icc}",
        img.get_width(),
        img.get_height(),
        img.get_format().map(|f| format!("{f:?}")).unwrap_or_default(),
        img.get_interpretation().map(|f| format!("{f:?}")).unwrap_or_default()
    )
    .replace('"', "")
}

fn thumbnail_vs_resize(md: &mut String, out: &Path, samples: &Path) -> Result<()> {
    md.push_str("## `thumbnail_image` vs `resize`\n\nEach input is shrunk to half its width. *Expected*: the input decoded to scRGB, then `resize` (lanczos3). ΔE ITP is between the decoded thumbnail and that.\n\n| Input | Mode | Output | Peak (× SDR white) | ΔE ITP vs expected |\n| --- | --- | --- | --- | --- |\n");
    let to2020 = colour::convert(&BT709, &BT2020);
    let det = detail();
    let rt = out.join("rt/ramp");
    let mut inputs: Vec<(String, VipsImage)> = vec![("detail, scRGB float".into(), det.to_vips()?)];
    let det_pq = det
        .to_vips()?
        .scRGB2CICP_with_opts(VOption::new().set("colour_primaries", 9).set("transfer_characteristics", 16).set("depth", 16))?;
    inputs.push(("detail, PQ BT.2020 16 bit (CICP)".into(), det_pq));
    for (label, file) in [("S7 fh.png (PQ, cICP)", "fh.png"), ("S12 prophoto-sdr.jxl (16 bit, ICC)", "generated/prophoto-sdr.jxl")] {
        inputs.push((label.into(), VipsImage::new_from_file(samples.join(file).to_str().unwrap())?));
    }
    let float_jxl = rt.join("jxl-float-pq-bt2020-lossless.jxl");
    if float_jxl.exists() {
        inputs.push(("ramp, float PQ JPEG XL (CICP)".into(), VipsImage::new_from_file(float_jxl.to_str().unwrap())?));
    }
    for (label, img) in &inputs {
        let w = img.get_width();
        let expected = roundtrip::decode(img)?.image;
        let s = (w / 2) as f64 / w as f64;
        let exp = expected.resize_with_opts(s, VOption::new().set("kernel", Kernel::Lanczos3 as i32))?;
        let (ev, _, _) = floats_of(&exp)?;
        for linear in [false, true] {
            let mode = if linear { "linear" } else { "default" };
            let line = (|| -> Result<String> {
                let t = img.thumbnail_image_with_opts(w / 2, VOption::new().set("linear", linear))?;
                let dec = roundtrip::decode(&t)?;
                let (tv, tw, th) = floats_of(&dec.image)?;
                let (ew, eh) = (exp.get_width() as usize, exp.get_height() as usize);
                let de = if (tw, th) == (ew, eh) {
                    let mut sum = 0.0;
                    let mut max: f64 = 0.0;
                    for i in 0..tw * th {
                        let a = [ev[3 * i] as f64, ev[3 * i + 1] as f64, ev[3 * i + 2] as f64];
                        let b = [tv[3 * i] as f64, tv[3 * i + 1] as f64, tv[3 * i + 2] as f64];
                        let d = colour::delta_e_itp(colour::itp(a, &to2020), colour::itp(b, &to2020));
                        sum += d;
                        max = max.max(d);
                    }
                    format!("mean {:.2}, max {:.1}", sum / (tw * th) as f64, max)
                } else {
                    format!("size differs ({tw}×{th} vs {ew}×{eh})")
                };
                let peak = tv.chunks_exact(3).map(|p| 0.2126 * p[0] as f64 + 0.7152 * p[1] as f64 + 0.0722 * p[2] as f64).fold(0.0, f64::max);
                Ok(format!("{} | {:.2} | {de}", describe(&t), peak))
            })()
            .unwrap_or_else(|e| format!("ERROR {} | | ", e.to_string().replace('\n', " ")));
            let _ = writeln!(md, "| {label} ({}) | {mode} | {line} |", describe(img));
        }
    }
    md.push('\n');
    Ok(())
}

// ------------------------------------------------------------ 3. fits

/// A fit applied with plain operations on an scRGB image (no colour
/// conversion), never enlarging.
fn fit(img: &VipsImage, how: &str) -> Result<VipsImage> {
    let (w, h) = (img.get_width() as f64, img.get_height() as f64);
    let k = || VOption::new().set("kernel", Kernel::Lanczos3 as i32);
    let down = |s: f64| -> Result<VipsImage> { if s < 1.0 { Ok(img.resize_with_opts(s, k())?) } else { Ok(img.copy()?) } };
    Ok(match how {
        "box 1000×1000" => down((1000.0 / w).min(1000.0 / h))?,
        "long edge 1000" => down(1000.0 / w.max(h))?,
        "25 %" => down(0.25)?,
        "fill 500×500, centre" | "fill 500×500, attention" => {
            let r = down((500.0 / w).max(500.0 / h))?;
            let (cw, ch) = (r.get_width().min(500), r.get_height().min(500));
            if how.ends_with("centre") {
                r.extract_area((r.get_width() - cw) / 2, (r.get_height() - ch) / 2, cw, ch)?
            } else {
                r.smartcrop_with_opts(cw, ch, VOption::new().set("interesting", Interesting::Attention as i32))?
            }
        }
        _ => unreachable!(),
    })
}

/// The same fit with `thumbnail_image` (`size: down`).
fn fit_thumbnail(img: &VipsImage, how: &str) -> Result<VipsImage> {
    // thumbnail rotates by EXIF orientation first, so sizes refer to the
    // upright image.
    let up = img.autorot()?;
    let (w, h) = (up.get_width(), up.get_height());
    let o = || VOption::new().set("size", Size::Down as i32);
    Ok(match how {
        "box 1000×1000" => img.thumbnail_image_with_opts(1000, o().set("height", 1000))?,
        "long edge 1000" => img.thumbnail_image_with_opts(1000, o().set("height", 1000))?,
        "25 %" => img.thumbnail_image_with_opts((w / 4).max(1), o().set("height", (h / 4).max(1)))?,
        "fill 500×500, centre" => img.thumbnail_image_with_opts(500, o().set("height", 500).set("crop", Interesting::Centre as i32))?,
        "fill 500×500, attention" => {
            img.thumbnail_image_with_opts(500, o().set("height", 500).set("crop", Interesting::Attention as i32))?
        }
        _ => unreachable!(),
    })
}

fn fits(md: &mut String, samples: &Path) -> Result<()> {
    md.push_str("## Fits (never enlarging)\n\n*Plain*: `resize` (lanczos3) + `extract_area` / `smartcrop` on the decoded scRGB image. *Thumbnail*: `thumbnail_image` with `size: down` on the loaded image.\n\n| Input | Fit | Plain | Thumbnail |\n| --- | --- | --- | --- |\n");
    let fits = ["box 1000×1000", "long edge 1000", "25 %", "fill 500×500, centre", "fill 500×500, attention"];
    for (label, file) in [
        ("S7 3840×2160 PQ", "fh.png"),
        ("S10 rotated (orientation 6)", "generated/android2-rotated.jpg"),
        ("S14 24×24", "settings.png"),
        ("S14 cropped to 24×12", "settings.png"),
    ] {
        let mut img = VipsImage::new_from_file(samples.join(file).to_str().unwrap())?;
        if label.contains("24×12") {
            img = img.extract_area(0, 6, 24, 12)?;
        }
        // The core rotates upright first.
        let lin = roundtrip::decode(&img)?.image.autorot()?;
        for f in fits {
            let p = fit(&lin, f).map(|r| describe(&r)).unwrap_or_else(|e| format!("ERROR {e}"));
            let t = fit_thumbnail(&img, f).map(|r| describe(&r)).unwrap_or_else(|e| format!("ERROR {e}"));
            let _ = writeln!(md, "| {label} | {f} | {p} | {t} |");
        }
    }
    // smartcrop on an HDR scRGB image: where does attention look?
    let s7 = roundtrip::decode(&VipsImage::new_from_file(samples.join("fh.png").to_str().unwrap())?)?.image;
    let small = s7.resize(0.25)?;
    let (mut x, mut y) = (0, 0);
    let c = small.smartcrop_with_opts(
        300,
        300,
        VOption::new().set("interesting", Interesting::Attention as i32).set("attention_x", &mut x).set("attention_y", &mut y),
    );
    let _ = writeln!(
        md,
        "\n`smartcrop` attention on S7 (scRGB, 960×540): {} (attention point {x}, {y}).",
        c.map(|r| describe(&r)).context("smartcrop").unwrap_or_else(|e| format!("ERROR {e}"))
    );
    Ok(())
}
