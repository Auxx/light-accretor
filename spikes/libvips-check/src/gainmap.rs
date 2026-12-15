//! `gainmap`: what libvips (libultrahdr) does with gain map JPEGs.
//!
//! 1. Read: S5 and S8 through `uhdrload` + `UHDR2scRGB`, checked against
//!    this spike's own ISO 21496-1 gain application (`apply_gain`), which
//!    can also render for a given display headroom.
//! 2. Resize: `thumbnail`, plain `resize`, `resize` with the gain map resized
//!    by hand, and cropping, saved with `uhdrsave`, checked for the gain map
//!    and for the HDR look.
//! 3. Create from PQ/HLG: libultrahdr's own base image and gain map (the
//!    scRGB path of `uhdrsave`) with its options, and our own base image and
//!    gain map (the SDR + gain map path).
//! 4. Gain map JPEG → PQ / HLG AVIF and JPEG XL.
//!
//! Writes `out/gm/…`, `out/gainmap.md` and `out/gainmap.tsv` (for `html`).

use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context, Result, bail};
use rs_vips::VipsImage;
use rs_vips::enums::{BandFormat, Interpretation};
use rs_vips::voption::{Setter, VOption};

use crate::colour::{self, BT709, BT2020, P3, Primaries, Rgb};
use crate::refs::{self, Reference};
use crate::roundtrip::{self, Bits, Combo, Fmt, Tf};

const GM_FIELDS: &[&str] = &[
    "gainmap-max-content-boost",
    "gainmap-min-content-boost",
    "gainmap-gamma",
    "gainmap-offset-sdr",
    "gainmap-offset-hdr",
];

// ------------------------------------------------------------ helpers

struct Meta {
    max: [f64; 3],
    min: [f64; 3],
    gamma: [f64; 3],
    off_sdr: [f64; 3],
    off_hdr: [f64; 3],
    cap_min: f64,
    cap_max: f64,
    use_base_cg: i32,
}

fn arr3(img: &VipsImage, name: &str) -> Result<[f64; 3]> {
    let v = img.get_array_double(name).with_context(|| name.to_string())?;
    if v.len() != 3 {
        bail!("{name}: {} values", v.len());
    }
    Ok([v[0], v[1], v[2]])
}

fn meta(img: &VipsImage) -> Result<Meta> {
    Ok(Meta {
        max: arr3(img, "gainmap-max-content-boost")?,
        min: arr3(img, "gainmap-min-content-boost")?,
        gamma: arr3(img, "gainmap-gamma")?,
        off_sdr: arr3(img, "gainmap-offset-sdr")?,
        off_hdr: arr3(img, "gainmap-offset-hdr")?,
        cap_min: img.get_double("gainmap-hdr-capacity-min")?,
        cap_max: img.get_double("gainmap-hdr-capacity-max")?,
        use_base_cg: img.get_int("gainmap-use-base-cg").unwrap_or(1),
    })
}

impl Meta {
    fn short(&self) -> String {
        let f = |a: [f64; 3]| {
            if a[0] == a[1] && a[1] == a[2] { format!("{:.3}", a[0]) } else { format!("{:.3}/{:.3}/{:.3}", a[0], a[1], a[2]) }
        };
        format!(
            "max boost {}, min boost {}, gamma {}, offsets {}/{}, capacity {:.2}–{:.2}, base gamut {}",
            f(self.max),
            f(self.min),
            f(self.gamma),
            f(self.off_sdr),
            f(self.off_hdr),
            self.cap_min,
            self.cap_max,
            self.use_base_cg
        )
    }
}

fn has(img: &VipsImage, name: &str) -> bool {
    img.get_typeof(name).map(|t| t != 0).unwrap_or(false)
}

fn bytes_u8(img: &VipsImage) -> Result<Vec<u8>> {
    let img = if img.get_format()? != BandFormat::Uchar { img.cast(BandFormat::Uchar)? } else { img.copy()? };
    Ok(img.write_to_memory())
}

fn to_ref(name: String, img: &VipsImage) -> Result<Reference> {
    Ok(Reference {
        name,
        width: img.get_width() as usize,
        height: img.get_height() as usize,
        data: roundtrip::floats(img)?,
    })
}

/// The base image's primaries, from its ICC profile description.
fn base_primaries(img: &VipsImage) -> Primaries {
    let desc = img
        .get_blob("icc-profile-data")
        .ok()
        .and_then(|b| crate::icc::parse(&b))
        .and_then(|p| p.description)
        .unwrap_or_default();
    if desc.contains("P3") { P3 } else { BT709 }
}

/// ISO 21496-1 gain application, written independently of libvips.
/// `base` is linear BT.709 (1.0 = SDR white). The gain applies in the
/// base's primaries (`use_base_cg`), bilinearly upsampled from the gain map.
/// `weight` is the ISO 21496-1 weight (1 = full boost).
#[allow(clippy::too_many_arguments)]
fn apply_gain(base: &Reference, gm: &[u8], gw: usize, gh: usize, bands: usize, m: &Meta, prim: &Primaries, weight: f64) -> Vec<f32> {
    let to = colour::convert(&BT709, prim);
    let back = colour::convert(prim, &BT709);
    let (w, h) = (base.width, base.height);
    let mut out = Vec::with_capacity(w * h * 3);
    let sample = |x: f64, y: f64, c: usize| -> f64 {
        // pixel centres aligned, clamp at the edges
        let fx = ((x + 0.5) * gw as f64 / w as f64 - 0.5).clamp(0.0, (gw - 1) as f64);
        let fy = ((y + 0.5) * gh as f64 / h as f64 - 0.5).clamp(0.0, (gh - 1) as f64);
        let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(gw - 1), (y0 + 1).min(gh - 1));
        let (ax, ay) = (fx - x0 as f64, fy - y0 as f64);
        let p = |x: usize, y: usize| gm[(y * gw + x) * bands + c] as f64 / 255.0;
        (p(x0, y0) * (1.0 - ax) + p(x1, y0) * ax) * (1.0 - ay) + (p(x0, y1) * (1.0 - ax) + p(x1, y1) * ax) * ay
    };
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let mono = bands == 1;
            let px = if mono { base.pixel(i) } else { colour::mul(&to, base.pixel(i)) };
            let mut o = [0.0; 3];
            for c in 0..3 {
                let k = if mono { 1 } else { c };
                let mut g = sample(x as f64, y as f64, if mono { 0 } else { c });
                if m.gamma[k] != 1.0 {
                    g = g.powf(1.0 / m.gamma[k]);
                }
                let boost = (m.min[k].log2() * (1.0 - g) + m.max[k].log2() * g) * weight;
                o[c] = (px[c] + m.off_sdr[k]) * boost.exp2() - m.off_hdr[k];
            }
            let o = if mono { o } else { colour::mul(&back, o) };
            out.extend(o.map(|v| v as f32));
        }
    }
    out
}

/// ISO 21496-1 weight for a display headroom (linear, e.g. 4 = 2 stops).
fn weight(m: &Meta, headroom: f64) -> f64 {
    let (lo, hi) = (m.cap_min.max(1.0).log2(), m.cap_max.log2());
    if hi <= lo {
        return 1.0;
    }
    ((headroom.log2() - lo) / (hi - lo)).clamp(0.0, 1.0)
}

#[derive(Default)]
struct Err {
    max: f64,
    p99: f64,
    mean: f64,
}

/// ΔE ITP between two linear BT.709 images (1.0 = 203 nits); max counts
/// pixels of at least 1 nit.
fn diff(a: &[f32], b: &[f32]) -> Err {
    let to2020 = colour::convert(&BT709, &BT2020);
    let n = a.len() / 3;
    let mut all = Vec::with_capacity(n);
    let mut e = Err::default();
    for i in 0..n {
        let p = [a[3 * i] as f64, a[3 * i + 1] as f64, a[3 * i + 2] as f64];
        let q = [b[3 * i] as f64, b[3 * i + 1] as f64, b[3 * i + 2] as f64];
        let de = colour::delta_e_itp(colour::itp(p, &to2020), colour::itp(q, &to2020));
        if 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2] >= 1.0 / colour::SDR_WHITE_NITS {
            e.max = e.max.max(de);
        }
        e.mean += de;
        all.push(de);
    }
    e.mean /= n.max(1) as f64;
    all.sort_by(|x, y| x.total_cmp(y));
    e.p99 = all.get(n * 99 / 100).copied().unwrap_or(0.0);
    e
}

fn peak(data: &[f32]) -> f64 {
    data.chunks_exact(3)
        .map(|p| 0.2126 * p[0] as f64 + 0.7152 * p[1] as f64 + 0.0722 * p[2] as f64)
        .fold(0.0, f64::max)
}

fn de_str(e: &Err) -> String {
    format!("ΔE ITP max {:.2} / p99 {:.2} / mean {:.2}", e.max, e.p99, e.mean)
}

/// One line of the HTML/TSV output: an image file to show over a reference.
struct Item {
    section: String,
    label: String,
    file: String,
    ref_img: String,
    text: String,
}

struct Ctx<'a> {
    out: &'a Path,
    md: String,
    items: Vec<Item>,
}

impl Ctx<'_> {
    fn item(&mut self, section: &str, label: &str, file: &str, ref_img: &str, text: &str) {
        self.items.push(Item {
            section: section.into(),
            label: label.into(),
            file: file.into(),
            ref_img: ref_img.into(),
            text: text.replace(['\t', '\n'], " "),
        });
    }
    fn path(&self, rel: &str) -> String {
        self.out.join(rel).to_str().unwrap().to_string()
    }
}

// ------------------------------------------------------------ run

pub fn run(out: &Path, samples: &Path) -> Result<()> {
    std::fs::create_dir_all(out.join("gm"))?;
    let mut cx = Ctx { out, md: String::new(), items: Vec::new() };
    read(&mut cx, samples)?;
    resize(&mut cx, samples)?;
    create(&mut cx, samples)?;
    to_pq_hlg(&mut cx, samples)?;
    std::fs::write(out.join("gainmap.md"), &cx.md)?;
    let mut tsv = String::from("section\tlabel\tfile\tref_img\ttext\n");
    for i in &cx.items {
        let _ = writeln!(tsv, "{}\t{}\t{}\t{}\t{}", i.section, i.label, i.file, i.ref_img, i.text);
    }
    std::fs::write(out.join("gainmap.tsv"), tsv)?;
    println!("{}", cx.md);
    Ok(())
}

const SAMPLES: &[(&str, &str)] = &[("S5", "lr/sample.jpg"), ("S8", "android.jpg")];

// ------------------------------------------------------------ 1. read

fn read(cx: &mut Ctx, samples: &Path) -> Result<()> {
    cx.md.push_str("## Read\n\n| Sample | Base | Gain map | Metadata | HDR peak (UHDR2scRGB) | Own gain application at full weight vs UHDR2scRGB | Own rendering at 2× headroom |\n| --- | --- | --- | --- | --- | --- | --- |\n");
    for (id, file) in SAMPLES {
        let src = VipsImage::new_from_file(samples.join(file).to_str().unwrap())?;
        let m = meta(&src)?;
        let gm = src.get_gainmap().context("no gain map")?;
        let (gw, gh, gb) = (gm.get_width() as usize, gm.get_height() as usize, gm.get_bands() as usize);
        let hdr = src.UHDR2scRGB()?;
        let hdr_ref = to_ref(format!("{id} HDR"), &hdr)?;
        let base = roundtrip::decode(&src)?;
        let base_ref = to_ref(format!("{id} base"), &base.image)?;
        let prim = base_primaries(&src);
        let gmb = bytes_u8(&gm)?;
        let mine = apply_gain(&base_ref, &gmb, gw, gh, gb, &m, &prim, 1.0);
        let e = diff(&hdr_ref.data, &mine);
        let w2 = weight(&m, 2.0);
        let half = apply_gain(&base_ref, &gmb, gw, gh, gb, &m, &prim, w2);

        // PQ PNGs (encoded by the spike) of the libvips rendition and of
        // ours at 2× headroom, to compare with the original in Chrome.
        let full_png = format!("gm/{id}-uhdr2scrgb-pq.png");
        refs::write_pq_png(&hdr_ref, &out_path(cx, &full_png))?;
        let half_png = format!("gm/{id}-own-2x-pq.png");
        let half_ref = Reference { name: String::new(), width: hdr_ref.width, height: hdr_ref.height, data: half };
        refs::write_pq_png(&half_ref, &out_path(cx, &half_png))?;

        let p = peak(&hdr_ref.data);
        let _ = writeln!(
            cx.md,
            "| {id} `{file}` | {}×{} {} | {gw}×{gh}, {gb} band(s) | {} | {:.2}× SDR white ({:.0} nits at 203) | {} | weight {:.2}, peak {:.2}× |",
            src.get_width(),
            src.get_height(),
            prim.name,
            m.short(),
            p,
            p * colour::SDR_WHITE_NITS,
            de_str(&e),
            w2,
            peak(&half_ref.data)
        );
        let orig = format!("../../../samples/{file}");
        cx.item("Read", &format!("{id}: original gain map JPEG"), &orig, &full_png, "Top: the original as Chrome shows it. Bottom: libvips' HDR rendition (UHDR2scRGB) as a PQ PNG written by the spike. They should look the same on an HDR display.");
        cx.item("Read", &format!("{id}: own rendering at 2× headroom (weight {w2:.2})"), &half_png, &full_png, "Top: the gain map applied with weight for a 2× headroom display (the spike's own code). Bottom: full boost.");
    }
    cx.md.push('\n');
    Ok(())
}

fn out_path(cx: &Ctx, rel: &str) -> std::path::PathBuf {
    cx.out.join(rel)
}

// ------------------------------------------------------------ 2. resize

/// HDR rendition of a gain map JPEG file.
fn hdr_of(path: &str) -> Result<(VipsImage, VipsImage)> {
    let img = VipsImage::new_from_file(path)?;
    let hdr = img.UHDR2scRGB()?;
    Ok((img, hdr))
}

fn resize(cx: &mut Ctx, samples: &Path) -> Result<()> {
    cx.md.push_str("## Resize, keeping the gain map\n\n| Sample | Method | Result size | Gain map in the result | HDR look vs the original's HDR, resized the same way |\n| --- | --- | --- | --- | --- |\n");
    for (id, file) in SAMPLES {
        let path = samples.join(file);
        let src = VipsImage::new_from_file(path.to_str().unwrap())?;
        let (w, h) = (src.get_width(), src.get_height());
        let src_hdr = src.UHDR2scRGB()?;
        let tw = 400;
        let s = tw as f64 / w as f64;
        let (cw, ch) = (300, 300);
        let cs = (cw as f64 / w as f64).max(ch as f64 / h as f64);

        // (label, result image, expected HDR)
        let mut cases: Vec<(&str, Result<VipsImage>, Result<VipsImage>)> = Vec::new();
        let exp_resize = || -> Result<VipsImage> { Ok(src_hdr.resize(s)?) };
        let exp_crop = || -> Result<VipsImage> {
            let r = src_hdr.resize(cs)?;
            let (rw, rh) = (r.get_width(), r.get_height());
            Ok(r.extract_area((rw - cw) / 2, (rh - ch) / 2, cw, ch)?)
        };
        cases.push(("no resize, saved again (baseline)", src.copy().map_err(Into::into), Ok(src_hdr.copy()?)));
        cases.push(("thumbnail_image (width 400)", src.thumbnail_image(tw).map_err(Into::into), exp_resize()));
        cases.push((
            "thumbnail_image (width 400, linear)",
            src.thumbnail_image_with_opts(tw, VOption::new().set("linear", true)).map_err(Into::into),
            exp_resize(),
        ));
        cases.push(("resize (gain map untouched)", src.resize(s).map_err(Into::into), exp_resize()));
        cases.push((
            "resize + gain map resized by hand",
            (|| -> Result<VipsImage> {
                // `resize` results come from libvips' operation cache and
                // are shared; metadata may only be changed on a private copy.
                let mut r = src.resize(s)?.copy()?;
                let gm = src.get_gainmap().context("gain map")?;
                // Keep the gain map's scale factor: shrink it by the same s.
                let gm2 = gm.resize(s)?;
                r.remove("gainmap-data")?;
                r.set_image("gainmap", &gm2)?;
                Ok(r)
            })(),
            exp_resize(),
        ));
        cases.push((
            "thumbnail_image 300×300, crop centre",
            src.thumbnail_image_with_opts(cw, VOption::new().set("height", ch).set("crop", 1)).map_err(Into::into),
            exp_crop(),
        ));
        cases.push((
            "resize + extract_area (gain map untouched)",
            (|| -> Result<VipsImage> {
                let r = src.resize(cs)?;
                let (rw, rh) = (r.get_width(), r.get_height());
                Ok(r.extract_area((rw - cw) / 2, (rh - ch) / 2, cw, ch)?)
            })(),
            exp_crop(),
        ));

        for (i, (label, result, expected)) in cases.into_iter().enumerate() {
            let rel = format!("gm/{id}-resize-{i}.jpg");
            let line = (|| -> Result<String> {
                let img = result?;
                let mut note = String::new();
                if has(&img, "gainmap") {
                    let g = img.get_gainmap().context("gainmap")?;
                    let _ = write!(note, "image carries a processed gain map {}×{}; ", g.get_width(), g.get_height());
                } else if has(&img, "gainmap-data") {
                    let g = img.get_gainmap().context("gainmap")?;
                    let _ = write!(note, "image carries the original gain map {}×{}; ", g.get_width(), g.get_height());
                }
                img.uhdrsave_with_opts(&cx.path(&rel), VOption::new().set("Q", 90))?;
                let (re, re_hdr) = hdr_of(&cx.path(&rel))?;
                let g = re.get_gainmap().context("no gain map in the result")?;
                let e = diff(&roundtrip::floats(&expected?)?, &roundtrip::floats(&re_hdr)?);
                Ok(format!(
                    "{}×{} | {}{}×{}, scale factor {} | {}",
                    re.get_width(),
                    re.get_height(),
                    note,
                    g.get_width(),
                    g.get_height(),
                    re.get_int("gainmap-scale-factor").unwrap_or(0),
                    de_str(&e)
                ))
            })()
            .unwrap_or_else(|e| format!("– | ERROR {} | –", e.to_string().replace('\n', " ")));
            let _ = writeln!(cx.md, "| {id} | {label} | {line} |");
            cx.item("Resize", &format!("{id}: {label}"), &rel, &format!("../../../samples/{file}"), &line);
        }
    }
    cx.md.push('\n');
    Ok(())
}

// ------------------------------------------------------------ 3. create

fn create(cx: &mut Ctx, samples: &Path) -> Result<()> {
    // Sources: the synthetic references and two real PQ samples.
    let mut sources: Vec<(String, VipsImage, String)> = Vec::new();
    for r in refs::for_roundtrip() {
        sources.push((r.name.clone(), r.to_vips()?, format!("refs/{}-pq.png", r.name)));
    }
    for (id, file) in [("S3", "lr/sample.avif"), ("S4", "lr/sample.jxl")] {
        let img = VipsImage::new_from_file(samples.join(file).to_str().unwrap())?;
        sources.push((id.to_string(), roundtrip::decode(&img)?.image, format!("../../../samples/{file}")));
    }

    cx.md.push_str("## Create from PQ/HLG with libultrahdr (uhdrsave from scRGB)\n\n| Source | Options | Gain map | Metadata | Base image: SDR value where the source is 0.5 / 1 / 2 / 4 / 8× SDR white | HDR rendition vs the source (clipped to BT.709) | Size |\n| --- | --- | --- | --- | --- | --- | --- |\n");
    let opts: Vec<(&str, Box<dyn Fn() -> VOption<'static>>)> = vec![
        ("defaults (Q 75, scale factor 2)", Box::new(|| VOption::new())),
        ("Q 90", Box::new(|| VOption::new().set("Q", 90))),
        ("Q 90, gainmap_scale_factor 1", Box::new(|| VOption::new().set("Q", 90).set("gainmap_scale_factor", 1))),
        ("Q 90, gainmap_scale_factor 4", Box::new(|| VOption::new().set("Q", 90).set("gainmap_scale_factor", 4))),
        ("Q 90, max_content_boost 4", Box::new(|| VOption::new().set("Q", 90).set("max_content_boost", 4.0))),
        ("Q 90, peak_brightness 1000", Box::new(|| VOption::new().set("Q", 90).set("peak_brightness", 1000.0))),
    ];
    for (name, src, ref_img) in &sources {
        let src_ref = to_ref(name.clone(), src)?;
        let clipped: Vec<f32> = src_ref.data.iter().map(|v| v.max(0.0)).collect();
        for (i, (label, o)) in opts.iter().enumerate() {
            // Only the full set of options for the ramp; defaults and Q 90 elsewhere.
            if name != "ramp" && i > 1 {
                continue;
            }
            let rel = format!("gm/create-{}-{i}.jpg", name.replace(' ', "-"));
            let line = (|| -> Result<String> {
                src.uhdrsave_with_opts(&cx.path(&rel), o())?;
                let (re, re_hdr) = hdr_of(&cx.path(&rel))?;
                let m = meta(&re)?;
                let g = re.get_gainmap().context("no gain map")?;
                let base = roundtrip::floats(&roundtrip::decode(&re)?.image)?;
                let curve = if name == "ramp" {
                    // Top row of the ramp: v = 10 t^2.2.
                    [0.5f64, 1.0, 2.0, 4.0, 8.0]
                        .iter()
                        .map(|v| {
                            let x = ((v / 10.0).powf(1.0 / 2.2) * 1023.0).round() as usize;
                            format!("{:.2}", base[3 * x + 1])
                        })
                        .collect::<Vec<_>>()
                        .join(" / ")
                } else {
                    "–".into()
                };
                let got = roundtrip::floats(&re_hdr)?;
                let e = diff(&clipped, &got);
                let unclipped = diff(&src_ref.data, &got);
                Ok(format!(
                    "{}×{}, {} band(s) | {} | {curve} | {} (vs the unclipped source: mean {:.2}, p99 {:.2}) | {} bytes",
                    g.get_width(),
                    g.get_height(),
                    g.get_bands(),
                    m.short(),
                    de_str(&e),
                    unclipped.mean,
                    unclipped.p99,
                    std::fs::metadata(cx.path(&rel)).map(|m| m.len()).unwrap_or(0)
                ))
            })()
            .unwrap_or_else(|e| format!("ERROR {} | | | |", e.to_string().replace('\n', " ")));
            let _ = writeln!(cx.md, "| {name} | {label} | {line} |");
            cx.item("Create with libultrahdr", &format!("{name}: {label}"), &rel, ref_img, &line);
        }
    }
    cx.md.push('\n');

    // Our own base image and gain map.
    let p3_icc = std::fs::read(samples.join("lr/sample-sdr2.jpg")).ok().and_then(|_| {
        VipsImage::new_from_file(samples.join("lr/sample-sdr2.jpg").to_str().unwrap())
            .ok()
            .and_then(|i| i.get_blob("icc-profile-data").ok())
    });
    let p3_icc = p3_icc.context("no Display P3 profile in S11")?;
    cx.md.push_str("## Create with our own base image and gain map (uhdrsave from SDR + gain map)\n\nBase: the source clipped to Display P3, sRGB transfer, 8 bit, with S11's Display P3 profile. Gain: log2((HDR + 1/64) / (SDR + 1/64)), per channel in Display P3 (3 bands) or on luminance (1 band), full resolution, gamma 1, Q 90.\n\n| Source | Gain map | Metadata written | Result's metadata | HDR rendition vs the source (clipped to P3) | SDR base vs the source clipped to P3 | Size |\n| --- | --- | --- | --- | --- | --- | --- |\n");
    for (name, src, ref_img) in &sources {
        for bands in [3usize, 1] {
            let rel = format!("gm/own-{}-{bands}.jpg", name.replace(' ', "-"));
            let line = (|| -> Result<String> {
                let (img, written, want_hdr, want_sdr) = own_gainmap(src, bands, &p3_icc)?;
                img.uhdrsave_with_opts(&cx.path(&rel), VOption::new().set("Q", 90))?;
                let (re, re_hdr) = hdr_of(&cx.path(&rel))?;
                let m = meta(&re)?;
                let g = re.get_gainmap().context("no gain map")?;
                let base = roundtrip::floats(&roundtrip::decode(&re)?.image)?;
                Ok(format!(
                    "{}×{}, {} band(s) | {} | {} | {} | {} | {} bytes",
                    g.get_width(),
                    g.get_height(),
                    g.get_bands(),
                    written,
                    m.short(),
                    de_str(&diff(&want_hdr, &roundtrip::floats(&re_hdr)?)),
                    de_str(&diff(&want_sdr, &base)),
                    std::fs::metadata(cx.path(&rel)).map(|m| m.len()).unwrap_or(0)
                ))
            })()
            .unwrap_or_else(|e| format!("ERROR {} | | | | |", e.to_string().replace('\n', " ")));
            let _ = writeln!(cx.md, "| {name} | {line} |");
            cx.item("Create with our own gain map", &format!("{name}: {bands}-band gain map"), &rel, ref_img, &line);
        }
    }
    cx.md.push('\n');

    // HDR re-encode of a gain map JPEG: S5 → UHDR2scRGB → uhdrsave.
    cx.md.push_str("## Re-encode a gain map JPEG through scRGB\n\n| Sample | Metadata | Result |\n| --- | --- | --- |\n");
    for (id, file) in SAMPLES {
        let src = VipsImage::new_from_file(samples.join(file).to_str().unwrap())?;
        let hdr = src.UHDR2scRGB()?;
        let want = roundtrip::floats(&hdr)?;
        for strip in [false, true] {
            let rel = format!("gm/reencode-{id}-{}.jpg", if strip { "clean" } else { "asis" });
            let line = (|| -> Result<String> {
                let mut img = hdr.copy()?;
                if strip {
                    for f in GM_FIELDS.iter().chain(&["gainmap-data", "gainmap-hdr-capacity-min", "gainmap-hdr-capacity-max", "gainmap-use-base-cg", "gainmap-scale-factor", "icc-profile-data"]) {
                        let _ = img.remove(f);
                    }
                }
                img.uhdrsave_with_opts(&cx.path(&rel), VOption::new().set("Q", 90))?;
                let (re, re_hdr) = hdr_of(&cx.path(&rel))?;
                let m = meta(&re)?;
                Ok(format!("{} | {}", m.short(), de_str(&diff(&want, &roundtrip::floats(&re_hdr)?))))
            })()
            .unwrap_or_else(|e| format!("| ERROR {}", e.to_string().replace('\n', " ")));
            let what = if strip { "gain map fields and ICC removed first" } else { "as UHDR2scRGB leaves it (old gain map fields attached)" };
            let _ = writeln!(cx.md, "| {id} | {what} | {line} |");
            cx.item("Re-encode", &format!("{id}: {what}"), &rel, &format!("../../../samples/{file}"), &line);
        }
    }
    cx.md.push('\n');
    Ok(())
}

/// Build an SDR base (P3, sRGB transfer, 8 bit) plus our own gain map.
/// Returns the image ready for `uhdrsave`, a summary of the metadata, the
/// HDR it should decode to, and the SDR it should decode to (both BT.709
/// linear).
fn own_gainmap(src: &VipsImage, bands: usize, p3_icc: &[u8]) -> Result<(VipsImage, String, Vec<f32>, Vec<f32>)> {
    let (w, h) = (src.get_width() as usize, src.get_height() as usize);
    let hdr = roundtrip::floats(src)?;
    let to = colour::convert(&BT709, &P3);
    let back = colour::convert(&P3, &BT709);

    // Base: scRGB2CICP clips to P3 and applies the sRGB curve.
    let mut base = src
        .scRGB2CICP_with_opts(VOption::new().set("colour_primaries", 12).set("transfer_characteristics", 13).set("depth", 8))?
        .copy()?;
    for f in ["cicp-colour-primaries", "cicp-transfer-characteristics", "cicp-matrix-coefficients", "cicp-full-range-flag", "icc-profile-data"] {
        let _ = base.remove(f);
    }
    base.set_blob_copy("icc-profile-data", p3_icc)?;
    // What the 8-bit base decodes to, in P3 linear.
    let sdr_bytes = base.write_to_memory();
    let srgb_eotf = |v: f64| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    let sdr_p3: Vec<Rgb> = sdr_bytes.chunks_exact(3).map(|p| [0, 1, 2].map(|c| srgb_eotf(p[c] as f64 / 255.0))).collect();
    let hdr_p3: Vec<Rgb> = hdr
        .chunks_exact(3)
        .map(|p| colour::mul(&to, [p[0] as f64, p[1] as f64, p[2] as f64]).map(|v| v.max(0.0)))
        .collect();

    let k = 1.0 / 64.0;
    let lum = colour::luminance(&P3);
    let y = |c: Rgb| lum[0] * c[0] + lum[1] * c[1] + lum[2] * c[2];
    let gains: Vec<[f64; 3]> = sdr_p3
        .iter()
        .zip(&hdr_p3)
        .map(|(s, hh)| {
            if bands == 3 {
                [0, 1, 2].map(|c| ((hh[c] + k) / (s[c] + k)).log2())
            } else {
                let g = ((y(*hh) + k) / (y(*s) + k)).log2();
                [g; 3]
            }
        })
        .collect();
    let mut lo = [f64::MAX; 3];
    let mut hi = [f64::MIN; 3];
    for g in &gains {
        for c in 0..3 {
            lo[c] = lo[c].min(g[c]);
            hi[c] = hi[c].max(g[c]);
        }
    }
    if bands == 1 {
        let (l, hh) = (lo[0], hi[0]);
        lo = [l; 3];
        hi = [hh; 3];
    }
    for c in 0..3 {
        if hi[c] - lo[c] < 1e-3 {
            hi[c] = lo[c] + 1e-3;
        }
    }
    let mut gm = Vec::with_capacity(w * h * bands);
    for g in &gains {
        for c in 0..bands {
            gm.push((((g[c] - lo[c]) / (hi[c] - lo[c])) * 255.0).round().clamp(0.0, 255.0) as u8);
        }
    }
    let gm_img = VipsImage::new_from_memory_copy(&gm, w as i32, h as i32, bands as i32, BandFormat::Uchar)?
        .copy_with_opts(VOption::new().set("interpretation", if bands == 3 { Interpretation::Srgb as i32 } else { Interpretation::BW as i32 }))?;

    let max_boost = hi.map(|v| v.exp2());
    let min_boost = lo.map(|v| v.exp2());
    base.set_array_double("gainmap-max-content-boost", &max_boost)?;
    base.set_array_double("gainmap-min-content-boost", &min_boost)?;
    base.set_array_double("gainmap-gamma", &[1.0, 1.0, 1.0])?;
    base.set_array_double("gainmap-offset-sdr", &[k, k, k])?;
    base.set_array_double("gainmap-offset-hdr", &[k, k, k])?;
    let cap_max = max_boost.iter().cloned().fold(1.0, f64::max);
    base.set_double("gainmap-hdr-capacity-min", 1.0)?;
    base.set_double("gainmap-hdr-capacity-max", cap_max)?;
    base.set_int("gainmap-use-base-cg", 1)?;
    base.set_image("gainmap", &gm_img)?;

    let want_hdr: Vec<f32> = hdr_p3.iter().flat_map(|c| colour::mul(&back, *c).map(|v| v as f32)).collect();
    let want_sdr: Vec<f32> = hdr_p3
        .iter()
        .flat_map(|c| colour::mul(&back, c.map(|v| v.clamp(0.0, 1.0))).map(|v| v as f32))
        .collect();
    let written = format!(
        "max boost {:.2}/{:.2}/{:.2}, min boost {:.3}/{:.3}/{:.3}, capacity max {:.2}",
        max_boost[0], max_boost[1], max_boost[2], min_boost[0], min_boost[1], min_boost[2], cap_max
    );
    Ok((base, written, want_hdr, want_sdr))
}

// ------------------------------------------------------------ 4. → PQ/HLG

fn to_pq_hlg(cx: &mut Ctx, samples: &Path) -> Result<()> {
    cx.md.push_str("## Gain map JPEG → PQ / HLG\n\nUHDR2scRGB (full boost), then scRGB2CICP (BT.2020) and save, lossless. Compared with the UHDR2scRGB result.\n\n| Sample | Peak | Output | ΔE ITP | Size | Gain map fields in the output file? |\n| --- | --- | --- | --- | --- | --- |\n");
    for (id, file) in SAMPLES {
        let src = VipsImage::new_from_file(samples.join(file).to_str().unwrap())?;
        let hdr = src.UHDR2scRGB()?;
        let want = roundtrip::floats(&hdr)?;
        let p = peak(&want);
        let want_ref = to_ref(format!("{id} HDR"), &hdr)?;
        for (fmt, bits, tf) in [
            (Fmt::Avif, Bits::B12, Tf::Pq),
            (Fmt::Avif, Bits::B12, Tf::Hlg),
            (Fmt::Jxl, Bits::B16, Tf::Pq),
            (Fmt::Jxl, Bits::B16, Tf::Hlg),
            (Fmt::Png, Bits::B16, Tf::Pq),
        ] {
            let c = Combo { fmt, bits, enc: roundtrip::cicp(BT2020, tf), lossless: true, matrix: None };
            let rel = format!("gm/{id}-{}-{}.{}", tf.name().to_lowercase(), bits.name(), fmt.ext());
            let line = (|| -> Result<String> {
                let enc = roundtrip::encode(&hdr, &c)?;
                roundtrip::save(&enc, &c, &cx.path(&rel))?;
                let loaded = VipsImage::new_from_file(&cx.path(&rel))?;
                let d = roundtrip::decode(&loaded)?;
                let got = roundtrip::floats(&d.image)?;
                // HLG clips above 1000 nits; compare with what it can hold.
                let stats = roundtrip::compare(&want_ref, &got, &BT2020, tf, &colour::convert(&BT709, &BT2020))?;
                let leaked = ["gainmap-data", "gainmap-max-content-boost"].iter().any(|f| has(&loaded, f));
                Ok(format!(
                    "max {:.2} / p99 {:.2} / mean {:.2} (clipped as expected: {:.1}%) | {} bytes | {}",
                    stats.de_max,
                    stats.de_p99,
                    stats.de_mean,
                    stats.clip_pct,
                    std::fs::metadata(cx.path(&rel)).map(|m| m.len()).unwrap_or(0),
                    if leaked { "yes" } else { "no" }
                ))
            })()
            .unwrap_or_else(|e| format!("ERROR {} | | ", e.to_string().replace('\n', " ")));
            let label = format!("{} {} {} bit", fmt.name(), tf.name(), bits.name());
            let _ = writeln!(cx.md, "| {id} | {:.2}× ({:.0} nits) | {label} | {line} |", p, p * colour::SDR_WHITE_NITS);
            cx.item("Gain map JPEG → PQ/HLG", &format!("{id}: {label}"), &rel, &format!("../../../samples/{file}"), &line);
        }
    }
    Ok(())
}
