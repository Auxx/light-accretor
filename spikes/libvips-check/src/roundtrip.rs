//! `roundtrip`: encode each reference with libvips, save it in every format
//! × bit depth × transfer function × primaries Light Accretor needs, load
//! it again, decode back to scRGB the way the core would, and compare with
//! what the file *should* hold (the reference clipped to the target's gamut
//! and range), using this spike's own colour maths.
//!
//! Writes `out/rt/<ref>/<file>`, `out/roundtrip.tsv` (read by `html`) and
//! `out/roundtrip.md`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, anyhow, bail};
use rs_vips::VipsImage;
use rs_vips::enums::{BandFormat, Interpretation};
use rs_vips::voption::{Setter, VOption};

use crate::colour::{self, ADOBE, BT709, BT2020, DAVINCI_WG, Mat, P3, PROPHOTO, Primaries, Rgb};
use crate::refs::{self, Reference};

// ------------------------------------------------------------ combos

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Fmt {
    Png,
    Avif,
    Jxl,
    Jpeg,
    Webp,
}

impl Fmt {
    pub(crate) fn ext(self) -> &'static str {
        match self {
            Fmt::Png => "png",
            Fmt::Avif => "avif",
            Fmt::Jxl => "jxl",
            Fmt::Jpeg => "jpg",
            Fmt::Webp => "webp",
        }
    }
    pub(crate) fn name(self) -> &'static str {
        match self {
            Fmt::Png => "PNG",
            Fmt::Avif => "AVIF",
            Fmt::Jxl => "JPEG XL",
            Fmt::Jpeg => "JPEG",
            Fmt::Webp => "WebP",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Tf {
    Srgb,
    Pq,
    Hlg,
    /// Whatever the ICC profile says (Adobe RGB, ProPhoto).
    Icc,
    /// Linear (scRGB saved as is).
    Linear,
}

impl Tf {
    pub(crate) fn cicp(self) -> i32 {
        match self {
            Tf::Srgb => 13,
            Tf::Pq => 16,
            Tf::Hlg => 18,
            Tf::Linear => 8,
            Tf::Icc => 2,
        }
    }
    pub(crate) fn name(self) -> &'static str {
        match self {
            Tf::Srgb => "sRGB",
            Tf::Pq => "PQ",
            Tf::Hlg => "HLG",
            Tf::Icc => "ICC",
            Tf::Linear => "linear",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Enc {
    /// scRGB2CICP with these primaries and transfer function.
    Cicp { prim: Primaries, code: i32, tf: Tf },
    /// scRGB → XYZ → icc_export with this profile (file or libvips built-in
    /// name). `pq` = the profile is a PQ profile whose white is 10000 nits.
    Icc { prim: Primaries, profile: String, label: &'static str, tf: Tf },
    /// Save the scRGB float image as is and let libvips pick.
    Auto,
}

impl Enc {
    pub(crate) fn prim(&self) -> Primaries {
        match self {
            Enc::Cicp { prim, .. } | Enc::Icc { prim, .. } => *prim,
            Enc::Auto => BT709,
        }
    }
    pub(crate) fn tf(&self) -> Tf {
        match self {
            Enc::Cicp { tf, .. } | Enc::Icc { tf, .. } => *tf,
            Enc::Auto => Tf::Linear,
        }
    }
    pub(crate) fn label(&self) -> String {
        match self {
            Enc::Cicp { prim, tf, .. } => format!("{} {} (CICP)", tf.name(), prim.name),
            Enc::Icc { label, .. } => format!("{label} (ICC)"),
            Enc::Auto => "scRGB saved as is".into(),
        }
    }
    pub(crate) fn slug(&self) -> String {
        let s = match self {
            Enc::Cicp { prim, tf, .. } => format!("{}-{}", tf.name(), prim.name),
            Enc::Icc { label, .. } => format!("icc-{label}"),
            Enc::Auto => "auto".into(),
        };
        s.to_lowercase().replace([' ', '.', '(', ')'], "")
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Bits {
    B8,
    B10,
    B12,
    B16,
    Float,
}

impl Bits {
    pub(crate) fn n(self) -> i32 {
        match self {
            Bits::B8 => 8,
            Bits::B10 => 10,
            Bits::B12 => 12,
            Bits::B16 => 16,
            Bits::Float => 32,
        }
    }
    pub(crate) fn name(self) -> String {
        if self == Bits::Float { "float".into() } else { self.n().to_string() }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Combo {
    pub(crate) fmt: Fmt,
    pub(crate) bits: Bits,
    pub(crate) enc: Enc,
    pub(crate) lossless: bool,
    /// AVIF only: write YCbCr (this matrix) instead of libvips' RGB default.
    pub(crate) matrix: Option<i32>,
}

pub(crate) fn cicp(prim: Primaries, tf: Tf) -> Enc {
    let code = if prim.name == BT709.name {
        1
    } else if prim.name == P3.name {
        12
    } else {
        9
    };
    Enc::Cicp { prim, code, tf }
}

fn combos(profiles: &Profiles) -> Vec<Combo> {
    let adobe = || Enc::Icc { prim: ADOBE, profile: profiles.adobe.clone(), label: "Adobe RGB", tf: Tf::Icc };
    let mut v = Vec::new();
    let mut add = |fmt, bits, enc: Enc, modes: &[bool]| {
        for &lossless in modes {
            v.push(Combo { fmt, bits, enc: enc.clone(), lossless, matrix: None });
        }
    };
    let both = &[true, false];
    let hdr = [Tf::Pq, Tf::Hlg];

    // PNG (always lossless)
    for tf in hdr {
        for p in [BT2020, P3] {
            add(Fmt::Png, Bits::B16, cicp(p, tf), &[true]);
        }
    }
    for bits in [Bits::B8, Bits::B16] {
        for p in [BT709, P3, BT2020] {
            add(Fmt::Png, bits, cicp(p, Tf::Srgb), &[true]);
        }
        add(Fmt::Png, bits, adobe(), &[true]);
    }
    add(Fmt::Png, Bits::B16, Enc::Auto, &[true]);

    // AVIF
    for bits in [Bits::B10, Bits::B12] {
        for tf in hdr {
            for p in [BT2020, P3] {
                add(Fmt::Avif, bits, cicp(p, tf), both);
            }
        }
    }
    for bits in [Bits::B8, Bits::B10] {
        for p in [BT709, P3, BT2020] {
            add(Fmt::Avif, bits, cicp(p, Tf::Srgb), both);
        }
        add(Fmt::Avif, bits, adobe(), both);
    }
    add(Fmt::Avif, Bits::B12, Enc::Auto, both);

    // JPEG XL
    let dwg = Enc::Icc { prim: DAVINCI_WG, profile: profiles.davinci_pq.clone(), label: "PQ DaVinci WG", tf: Tf::Pq };
    let prophoto = Enc::Icc { prim: PROPHOTO, profile: profiles.prophoto.clone(), label: "ProPhoto", tf: Tf::Icc };
    for bits in [Bits::B10, Bits::B16, Bits::Float] {
        for tf in hdr {
            for p in [BT2020, P3] {
                add(Fmt::Jxl, bits, cicp(p, tf), both);
            }
        }
        if bits != Bits::Float {
            add(Fmt::Jxl, bits, dwg.clone(), both);
        }
    }
    for p in [BT709, P3] {
        add(Fmt::Jxl, Bits::B8, cicp(p, Tf::Srgb), both);
    }
    add(Fmt::Jxl, Bits::B8, adobe(), both);
    add(Fmt::Jxl, Bits::B8, prophoto, both);
    add(Fmt::Jxl, Bits::Float, Enc::Auto, both);

    // JPEG (lossy only; Q 100 stands in for "lossless")
    let srgb_icc = Enc::Icc { prim: BT709, profile: "srgb".into(), label: "sRGB", tf: Tf::Srgb };
    let p3_icc = Enc::Icc { prim: P3, profile: "p3".into(), label: "Display P3", tf: Tf::Srgb };
    for e in [srgb_icc.clone(), p3_icc.clone(), adobe()] {
        add(Fmt::Jpeg, Bits::B8, e, both);
    }

    // WebP
    for e in [srgb_icc, p3_icc] {
        add(Fmt::Webp, Bits::B8, e, both);
    }

    // AVIF lossy as YCbCr rather than RGB, as an encoder normally would.
    v.push(Combo { fmt: Fmt::Avif, bits: Bits::B10, enc: cicp(BT2020, Tf::Pq), lossless: false, matrix: Some(9) });
    v.push(Combo { fmt: Fmt::Avif, bits: Bits::B10, enc: cicp(BT2020, Tf::Hlg), lossless: false, matrix: Some(9) });
    v.push(Combo { fmt: Fmt::Avif, bits: Bits::B8, enc: cicp(BT709, Tf::Srgb), lossless: false, matrix: Some(1) });
    v
}

struct Profiles {
    adobe: String,
    prophoto: String,
    davinci_pq: String,
}

/// Takes the profiles from the samples: Adobe RGB from S6, and the ProPhoto
/// and DaVinci Wide Gamut PQ profiles libjxl made for S12.
fn extract_profiles(samples: &Path, out: &Path) -> Result<Profiles> {
    let dir = out.join("profiles");
    std::fs::create_dir_all(&dir)?;
    let get = |src: &str, name: &str| -> Result<String> {
        let img = VipsImage::new_from_file(samples.join(src).to_str().unwrap())?;
        let blob = img.get_blob("icc-profile-data").with_context(|| format!("no ICC profile in {src}"))?;
        let path = dir.join(name);
        std::fs::write(&path, blob)?;
        Ok(path.to_str().unwrap().to_string())
    };
    Ok(Profiles {
        adobe: get("lr/sample-sdr.jpg", "adobe-rgb.icc")?,
        prophoto: get("generated/prophoto-sdr.jxl", "prophoto.icc")?,
        davinci_pq: get("generated/davinci-wg-pq.jxl", "davinci-wg-pq.icc")?,
    })
}

// ------------------------------------------------------------ encode

const PCS_XYZ: i32 = 1;
const INTENT_RELATIVE: i32 = 1;

pub(crate) fn encode(r: &VipsImage, c: &Combo) -> Result<VipsImage> {
    let depth = if c.bits == Bits::B8 { 8 } else { 16 };
    let mut img = match &c.enc {
        Enc::Auto => return Ok(r.copy()?),
        Enc::Cicp { code, tf, .. } => r.scRGB2CICP_with_opts(
            VOption::new()
                .set("colour_primaries", *code)
                .set("transfer_characteristics", tf.cicp())
                .set("depth", depth),
        )?,
        Enc::Icc { profile, tf, .. } => {
            // A PQ ICC profile's white is the PQ peak.
            let scaled = if *tf == Tf::Pq { r.linear(&[1.0 / colour::PQ_PEAK], &[0.0])? } else { r.copy()? };
            scaled.scRGB2XYZ()?.icc_export_with_opts(
                VOption::new()
                    .set("output_profile", profile.as_str())
                    .set("depth", depth)
                    .set("pcs", PCS_XYZ)
                    .set("intent", INTENT_RELATIVE),
            )?
        }
    };
    if c.bits == Bits::Float {
        // libvips can only make 8- or 16-bit CICP images; put the 16-bit
        // signal into a float image and keep the CICP fields.
        img = img
            .cast(BandFormat::Float)?
            .linear(&[1.0 / 65535.0], &[0.0])?
            .copy_with_opts(VOption::new().set("interpretation", Interpretation::Scrgb as i32))?;
    }
    if let Some(m) = c.matrix {
        img = img.copy()?;
        img.set_int("cicp-matrix-coefficients", m)?;
    }
    Ok(img)
}

pub(crate) fn save(img: &VipsImage, c: &Combo, path: &str) -> Result<()> {
    let bits = c.bits.n();
    match c.fmt {
        Fmt::Png => img.pngsave_with_opts(path, VOption::new().set("bitdepth", if bits == 8 { 8 } else { 16 }))?,
        Fmt::Avif => {
            let mut o = VOption::new()
                .set("compression", rs_vips::enums::ForeignHeifCompression::Av1 as i32)
                // The same encoder on every platform (Fedora's libheif also
                // has SVT-AV1 and rav1e).
                .set("encoder", rs_vips::enums::ForeignHeifEncoder::Aom as i32)
                .set("lossless", c.lossless)
                .set("Q", 60);
            if c.enc.tf() != Tf::Linear {
                o = o.set("bitdepth", bits);
            }
            img.heifsave_with_opts(path, o)?
        }
        Fmt::Jxl => {
            let mut o = VOption::new().set("lossless", c.lossless).set("Q", 90);
            if bits <= 16 {
                o = o.set("bitdepth", bits);
            }
            img.jxlsave_with_opts(path, o)?
        }
        Fmt::Jpeg => img.jpegsave_with_opts(path, VOption::new().set("Q", if c.lossless { 100 } else { 90 }))?,
        Fmt::Webp => img.webpsave_with_opts(path, VOption::new().set("lossless", c.lossless).set("Q", 90))?,
    }
    Ok(())
}

// ------------------------------------------------------------ decode

pub(crate) fn int(img: &VipsImage, name: &str) -> Option<i32> {
    match img.get_typeof(name) {
        Ok(t) if t != 0 => img.get_int(name).ok(),
        _ => None,
    }
}

pub struct Decoded {
    pub image: VipsImage,
    pub method: String,
    pub note: String,
}

/// Decode a loaded file to scRGB the way the core would: CICP when it's
/// complete, else the ICC profile, else assume sRGB.
pub fn decode(loaded: &VipsImage) -> Result<Decoded> {
    let mut note = String::new();
    let img = loaded;
    let prim = int(img, "cicp-colour-primaries");
    let tf = int(img, "cicp-transfer-characteristics");
    let has_icc = img.get_typeof("icc-profile-data").map(|t| t != 0).unwrap_or(false);
    let float = img.get_format()? == BandFormat::Float;

    if let (Some(p), Some(t)) = (prim, tf) {
        if p != 2 && t != 2 {
            if float && t != 8 {
                // CICP2scRGB skips the transfer function for float input.
                let as_is = img.CICP2scRGB()?;
                let fixed = img
                    .linear(&[65535.0], &[0.0])?
                    .cast(BandFormat::Ushort)?
                    .copy_with_opts(VOption::new().set("interpretation", Interpretation::Rgb16 as i32))?
                    .CICP2scRGB()?;
                DECODE_AS_IS.with(|c| *c.borrow_mut() = Some(as_is));
                return Ok(Decoded { image: fixed, method: format!("CICP {p}/{t} via 16 bit"), note });
            }
            let ready = match img.get_format()? {
                BandFormat::Ushort => img.copy_with_opts(VOption::new().set("interpretation", Interpretation::Rgb16 as i32))?,
                _ => img.copy()?,
            };
            return Ok(Decoded { image: ready.CICP2scRGB()?, method: format!("CICP {p}/{t}"), note });
        }
        let _ = write!(note, "CICP {p}/{t} incomplete; ");
    }
    if has_icc {
        let xyz = img.icc_import_with_opts(
            VOption::new().set("embedded", true).set("pcs", PCS_XYZ).set("intent", INTENT_RELATIVE),
        )?;
        let mut lin = xyz.XYZ2scRGB()?;
        let mut method = "ICC".to_string();
        // A PQ ICC profile's white is the PQ peak. libvips says it's PQ only
        // when libjxl gave a structured colour encoding; otherwise look at
        // the profile itself (its `cicp` tag, or libjxl's "…_PeQ" name).
        let profile = img.get_blob("icc-profile-data").ok().and_then(|b| crate::icc::parse(&b));
        let icc_pq = profile.as_ref().is_some_and(|p| {
            p.cicp.is_some_and(|c| c[1] == 16) || p.description.as_deref().is_some_and(|d| d.ends_with("_PeQ"))
        });
        if tf == Some(16) || icc_pq {
            lin = lin.linear(&[colour::PQ_PEAK], &[0.0])?;
            method.push_str(if tf == Some(16) { " (PQ from CICP, ×10000/203)" } else { " (PQ from the profile, ×10000/203)" });
        }
        return Ok(Decoded { image: lin, method, note });
    }
    if img.get_interpretation()? == Interpretation::Scrgb {
        return Ok(Decoded { image: img.copy()?, method: "scRGB".into(), note });
    }
    Ok(Decoded { image: img.sRGB2scRGB()?, method: "assumed sRGB".into(), note })
}

thread_local! {
    /// The as-is result of CICP2scRGB on a float image, for the notes.
    static DECODE_AS_IS: std::cell::RefCell<Option<VipsImage>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn floats(img: &VipsImage) -> Result<Vec<f32>> {
    let img = if img.get_format()? != BandFormat::Float { img.cast(BandFormat::Float)? } else { img.copy()? };
    let img = if img.get_bands() > 3 { img.extract_band_with_opts(0, VOption::new().set("n", 3))? } else { img };
    let bytes = img.write_to_memory();
    Ok(bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect())
}

// ------------------------------------------------------------ compare

/// What the file should hold: the reference clipped to the target's gamut
/// and range, back in BT.709 linear.
fn expected(px: Rgb, prim: &Primaries, tf: Tf) -> Rgb {
    let to = colour::convert(&BT709, prim);
    let back = colour::convert(prim, &BT709);
    let t = colour::mul(&to, px);
    let clipped = match tf {
        Tf::Pq => t.map(|v| v.clamp(0.0, colour::PQ_PEAK)),
        Tf::Hlg => {
            let lum = colour::luminance(prim);
            let scene = colour::hlg_inverse_ootf(t.map(|v| v.max(0.0)), lum);
            colour::hlg_ootf(scene.map(|v| v.clamp(0.0, 1.0)), lum)
        }
        Tf::Linear => t,
        Tf::Srgb | Tf::Icc => t.map(|v| v.clamp(0.0, 1.0)),
    };
    colour::mul(&back, clipped)
}

#[derive(Default, Clone)]
pub struct Stats {
    pub max_lin: f64,
    /// Largest ΔE ITP over pixels of at least 1 nit (near black, ΔE ITP
    /// turns one quantisation step into a large number).
    pub de_max: f64,
    pub de_p99: f64,
    pub de_mean: f64,
    pub clip_pct: f64,
    /// Where de_max is: (x, y, expected, got)
    pub worst: Option<(usize, usize, Rgb, Rgb)>,
}

pub(crate) fn compare(r: &Reference, got: &[f32], prim: &Primaries, tf: Tf, to2020: &Mat) -> Result<Stats> {
    let n = r.width * r.height;
    if got.len() != n * 3 {
        bail!("decoded {} values, expected {}", got.len(), n * 3);
    }
    let mut s = Stats::default();
    let mut clipped = 0;
    let mut sum = 0.0;
    let mut all = Vec::with_capacity(n);
    let one_nit = 1.0 / colour::SDR_WHITE_NITS;
    for i in 0..n {
        let px = r.pixel(i);
        let e = expected(px, prim, tf);
        if (0..3).any(|c| (e[c] - px[c]).abs() > 1e-4 * px[c].abs().max(1.0)) {
            clipped += 1;
        }
        let g = [got[3 * i] as f64, got[3 * i + 1] as f64, got[3 * i + 2] as f64];
        for c in 0..3 {
            s.max_lin = s.max_lin.max((g[c] - e[c]).abs());
        }
        let de = colour::delta_e_itp(colour::itp(e, to2020), colour::itp(g, to2020));
        let y = 0.2126 * e[0] + 0.7152 * e[1] + 0.0722 * e[2];
        if y >= one_nit && de > s.de_max {
            s.de_max = de;
            s.worst = Some((i % r.width, i / r.width, e, g));
        }
        all.push(de);
        sum += de;
    }
    s.de_mean = sum / n as f64;
    all.sort_by(|a, b| a.total_cmp(b));
    s.de_p99 = all[(n * 99 / 100).min(n - 1)];
    s.clip_pct = 100.0 * clipped as f64 / n as f64;
    Ok(s)
}

// ------------------------------------------------------------ run

pub struct Row {
    pub reference: String,
    pub file: String,
    pub format: String,
    pub bits: String,
    pub encoding: String,
    pub mode: String,
    pub size: u64,
    pub method: String,
    pub stats: Option<Stats>,
    pub note: String,
    pub tags: String,
    /// The image to show under the result in the HTML page.
    pub ref_img: String,
}

pub const TSV_HEADER: &str =
    "reference\tfile\tformat\tbits\tencoding\tmode\tsize\tmethod\tmax_lin\tde_max\tde_p99\tde_mean\tclip_pct\tnote\ttags\tref_img";

pub fn run(out: &Path, samples: &Path, filter: Option<&str>) -> Result<()> {
    let profiles = extract_profiles(samples, out)?;
    let to2020 = colour::convert(&BT709, &BT2020);
    let mut rows = Vec::new();
    let all = combos(&profiles);
    for r in refs::for_roundtrip() {
        let dir = out.join("rt").join(&r.name);
        std::fs::create_dir_all(&dir)?;
        let src = r.to_vips()?;
        for c in &all {
            let mode = if c.lossless { "lossless" } else { "lossy" };
            let matrix = c.matrix.map(|m| format!("-ycc{m}")).unwrap_or_default();
            let name = format!("{}-{}-{}-{mode}{matrix}.{}", c.fmt.ext(), c.bits.name(), c.enc.slug(), c.fmt.ext());
            if filter.is_some_and(|f| !name.contains(f)) {
                continue;
            }
            let path = dir.join(&name);
            let rel = format!("rt/{}/{name}", r.name);
            let mut encoding = c.enc.label();
            if let Some(m) = c.matrix {
                let _ = write!(encoding, ", YCbCr matrix {m}");
            }
            let mut row = Row {
                reference: r.name.clone(),
                ref_img: format!("refs/{}-pq.png", r.name),
                file: rel,
                format: c.fmt.name().into(),
                bits: c.bits.name(),
                encoding,
                mode: mode.into(),
                size: 0,
                method: String::new(),
                stats: None,
                note: String::new(),
                tags: String::new(),
            };
            match one(&r, &src, c, &path, &to2020) {
                Ok((method, stats, note)) => {
                    row.method = method;
                    row.stats = Some(stats);
                    row.note = note;
                }
                Err(e) => {
                    row.note = format!("ERROR: {}", e.to_string().replace(['\n', '\t'], " "));
                    rs_vips::Vips::error_clear();
                }
            }
            row.size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            eprintln!("{} {}: {}", r.name, name, short(&row));
            rows.push(row);
        }
    }
    tags::fill(out, &mut rows, "rt");
    write_tsv(&out.join("roundtrip.tsv"), &rows)?;
    write_md(&out.join("roundtrip.md"), &rows)?;
    println!("{} results → {}", rows.len(), out.join("roundtrip.md").display());
    Ok(())
}

fn one(r: &Reference, src: &VipsImage, c: &Combo, path: &PathBuf, to2020: &Mat) -> Result<(String, Stats, String)> {
    let p = path.to_str().ok_or_else(|| anyhow!("path"))?;
    let enc = encode(src, c)?;
    save(&enc, c, p)?;
    let loaded = VipsImage::new_from_file(p)?;
    let d = decode(&loaded)?;
    let got = floats(&d.image)?;
    // Auto: libvips decides; compare against what it says it wrote.
    let (prim, tf) = match c.enc {
        Enc::Auto => match (int(&loaded, "cicp-colour-primaries"), int(&loaded, "cicp-transfer-characteristics")) {
            (Some(9), Some(16)) => (BT2020, Tf::Pq),
            _ => (BT709, Tf::Linear),
        },
        _ => (c.enc.prim(), c.enc.tf()),
    };
    let stats = compare(r, &got, &prim, tf, to2020)?;
    let mut note = d.note;
    if let Some((x, y, e, g)) = stats.worst {
        let place = if r.name == "patches" {
            let list = refs::patch_list();
            let label = list.get(x / refs::PATCH).map(|p| p.0).unwrap_or("?");
            format!("{label} {}×", if y < refs::PATCH { 1 } else { 4 })
        } else {
            format!("x {x}, y {y}")
        };
        let _ = write!(
            note,
            "worst at {place}: want {:.3} {:.3} {:.3}, got {:.3} {:.3} {:.3}; ",
            e[0], e[1], e[2], g[0], g[1], g[2]
        );
    }
    if let Some(as_is) = DECODE_AS_IS.with(|c| c.borrow_mut().take()) {
        let s = compare(r, &floats(&as_is)?, &prim, tf, to2020)?;
        let _ = write!(note, "plain CICP2scRGB on the float image: ΔE ITP max {:.1}; ", s.de_max);
    }
    let loaded_desc = format!(
        "loaded {} {}, CICP {}",
        loaded.get_format().map(|f| format!("{f:?}")).unwrap_or_default().to_lowercase(),
        loaded.get_interpretation().map(|f| format!("{f:?}")).unwrap_or_default().to_lowercase(),
        match (
            int(&loaded, "cicp-colour-primaries"),
            int(&loaded, "cicp-transfer-characteristics"),
            int(&loaded, "cicp-matrix-coefficients"),
            int(&loaded, "cicp-full-range-flag")
        ) {
            (Some(a), Some(b), Some(m), Some(f)) => format!("{a}/{b}/{m}/{f}"),
            _ => "–".into(),
        }
    );
    let _ = write!(note, "{loaded_desc}");
    Ok((d.method, stats, note))
}

pub(crate) fn short(r: &Row) -> String {
    match &r.stats {
        Some(s) => format!("ΔE ITP max {:.2} p99 {:.2} mean {:.2}, clip {:.1}% [{}] {}", s.de_max, s.de_p99, s.de_mean, s.clip_pct, r.method, r.note),
        None => r.note.clone(),
    }
}

pub(crate) fn write_tsv(path: &Path, rows: &[Row]) -> Result<()> {
    let mut s = String::from(TSV_HEADER);
    s.push('\n');
    for r in rows {
        let (a, b, p, c, d) = match &r.stats {
            Some(st) => (
                format!("{:.5}", st.max_lin),
                format!("{:.3}", st.de_max),
                format!("{:.3}", st.de_p99),
                format!("{:.3}", st.de_mean),
                format!("{:.2}", st.clip_pct),
            ),
            None => Default::default(),
        };
        let _ = writeln!(
            s,
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{a}\t{b}\t{p}\t{c}\t{d}\t{}\t{}\t{}",
            r.reference, r.file, r.format, r.bits, r.encoding, r.mode, r.size, r.method, r.note, r.tags, r.ref_img
        );
    }
    std::fs::write(path, s)?;
    Ok(())
}

pub(crate) fn write_md(path: &Path, rows: &[Row]) -> Result<()> {
    let mut s = String::new();
    let mut names: Vec<&str> = Vec::new();
    for r in rows {
        if !names.contains(&r.reference.as_str()) {
            names.push(&r.reference);
        }
    }
    for reference in names {
        let _ = writeln!(s, "\n### `{reference}`\n");
        let _ = writeln!(
            s,
            "| Format | Bits | Encoding | Mode | Size | Decoded via | Max linear error | ΔE ITP max (≥1 nit) | p99 | mean | Clipped (expected) | Tags (independent tool) | Notes |"
        );
        let _ = writeln!(s, "| --- | --- | --- | --- | ---: | --- | ---: | ---: | ---: | ---: | ---: | --- | --- |");
        for r in rows.iter().filter(|r| r.reference == reference) {
            let (a, b, p, c, d) = match &r.stats {
                Some(st) => (
                    format!("{:.4}", st.max_lin),
                    format!("{:.2}", st.de_max),
                    format!("{:.2}", st.de_p99),
                    format!("{:.2}", st.de_mean),
                    format!("{:.1}%", st.clip_pct),
                ),
                None => ("–".into(), "–".into(), "–".into(), "–".into(), "–".into()),
            };
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} | {} | {} | {a} | {b} | {p} | {c} | {d} | {} | {} |",
                r.format, r.bits, r.encoding, r.mode, r.size, r.method, r.tags, r.note
            );
        }
    }
    std::fs::write(path, s)?;
    Ok(())
}

// ------------------------------------------------------------ tags

/// Reads the colour tags back with tools other than libvips: exiftool for
/// PNG (`cICP`), AVIF (`nclx`) and ICC profiles; jxlinfo (libjxl's tools)
/// for JPEG XL.
pub(crate) mod tags {
    use super::*;

    pub fn fill(out: &Path, rows: &mut [Row], subdir: &str) {
        let exif = exiftool(out, subdir).unwrap_or_else(|e| {
            eprintln!("exiftool: {e}");
            Default::default()
        });
        let jxlinfo = find_jxlinfo();
        if jxlinfo.is_none() {
            eprintln!("jxlinfo not found: set JXLINFO or put it on PATH");
        }
        for r in rows.iter_mut() {
            let mut t = exif.get(&r.file).cloned().unwrap_or_default();
            if r.format == "JPEG XL" {
                t = match &jxlinfo {
                    Some(exe) => match Command::new(exe).arg(out.join(&r.file)).output() {
                        Ok(o) => summarise_jxlinfo(&String::from_utf8_lossy(&o.stdout)),
                        Err(e) => format!("jxlinfo failed: {e}"),
                    },
                    None => "not checked (no jxlinfo)".into(),
                };
            }
            r.tags = t;
        }
    }

    /// `JXLINFO`, else `jxlinfo` on PATH, else the owner's install in
    /// C:\soft\libjxl\bin.
    pub(crate) fn find_jxlinfo() -> Option<PathBuf> {
        if let Some(p) = std::env::var_os("JXLINFO") {
            return Some(PathBuf::from(p));
        }
        let exe = if cfg!(windows) { "jxlinfo.exe" } else { "jxlinfo" };
        let on_path = std::env::var_os("PATH")
            .and_then(|paths| std::env::split_paths(&paths).map(|d| d.join(exe)).find(|p| p.is_file()));
        on_path.or_else(|| {
            let p = PathBuf::from(r"C:\soft\libjxl\bin\jxlinfo.exe");
            p.is_file().then_some(p)
        })
    }

    /// "16-bit RGB; Rec.2100 / PQ / D65" or "16-bit RGB; ICC profile (688 bytes)".
    fn summarise_jxlinfo(text: &str) -> String {
        let field = |name: &str| {
            text.lines()
                .find_map(|l| l.trim().strip_prefix(name).map(|v| v.trim().to_string()))
        };
        let depth = text
            .lines()
            .find_map(|l| l.split_once(", ").and_then(|(_, rest)| rest.split_once(", ")).map(|(_, d)| d.trim().to_string()))
            .filter(|_| text.contains("JPEG XL image"))
            .unwrap_or_default();
        // libjxl 0.12+ prints one field per line; 0.11 (Fedora 45) prints
        // "Color space: RGB, D65, Rec.2100 primaries, HLG transfer
        // function, rendering intent: …" on one line.
        // Custom primaries there run into the transfer function:
        // "Custom primaries: red(…),  green(…),  blue(…)PQ transfer function".
        let one_line = field("Color space:").and_then(|cs| {
            let white = cs.split(", ").nth(1)?.to_string();
            let before_tf = &cs[..cs.find(" transfer function")?];
            let (p, t) = match cs.find("Custom primaries: ") {
                Some(i) => {
                    let close = before_tf.rfind(')')?;
                    let p = format!("Custom - {}", before_tf[i + 18..=close].replace("  ", " "));
                    (p, before_tf[close + 1..].trim().to_string())
                }
                None => {
                    let p = cs.split(", ").find_map(|x| x.strip_suffix(" primaries"))?.to_string();
                    (p, before_tf.rsplit(", ").next()?.trim().to_string())
                }
            };
            Some(format!("{p} / {t} / {white}"))
        });
        let colour = match (field("Primaries:"), field("Transfer function:"), field("White point:")) {
            (Some(p), Some(t), Some(w)) => format!("{p} / {t} / {w}"),
            _ => match (one_line, text.lines().find(|l| l.contains("ICC profile"))) {
                (Some(c), _) => c,
                (None, Some(l)) => {
                    let l = l.trim();
                    format!("ICC profile ({})", l.strip_prefix("Color space: ").unwrap_or(l).split(',').next().unwrap_or("").trim())
                }
                (None, None) => "no colour encoding".into(),
            },
        };
        let mut s = format!("jxlinfo: {depth}; {colour}");
        if let Some(it) = field("Intensity target:").or_else(|| field("intensity_target:")) {
            s.push_str(&format!("; intensity target {it}"));
        }
        s
    }

    /// One exiftool run over all results: file → "cICP …; nclx …; ICC …".
    fn exiftool(out: &Path, subdir: &str) -> Result<std::collections::HashMap<String, String>> {
        let o = Command::new("exiftool")
            .current_dir(out)
            .args([
                "-r", "-n", "-T", "-f",
                "-Directory", "-FileName",
                "-PNG-cICP:ColorPrimaries", "-PNG-cICP:TransferCharacteristics",
                "-PNG-cICP:MatrixCoefficients", "-PNG-cICP:VideoFullRangeFlag",
                "-QuickTime:ColorProfiles",
                "-QuickTime:ColorPrimaries", "-QuickTime:TransferCharacteristics",
                "-QuickTime:MatrixCoefficients", "-QuickTime:VideoFullRangeFlag",
                "-ICC_Profile:ProfileDescription",
                "-ICC-cicp:ColorPrimaries", "-ICC-cicp:TransferCharacteristics",
                subdir,
            ])
            .output()
            .context("running exiftool")?;
        let mut map = std::collections::HashMap::new();
        for line in String::from_utf8_lossy(&o.stdout).lines() {
            let f: Vec<&str> = line.split('\t').collect();
            if f.len() < 14 {
                continue;
            }
            let v = |i: usize| if f[i] == "-" { None } else { Some(f[i]) };
            let mut parts = Vec::new();
            if let (Some(a), Some(b), Some(c), Some(d)) = (v(2), v(3), v(4), v(5)) {
                parts.push(format!("cICP {a}/{b}/{c}/{d}"));
            }
            if let Some(kind) = v(6) {
                match (v(7), v(8), v(9), v(10)) {
                    (Some(a), Some(b), Some(c), Some(d)) => parts.push(format!("{kind} {a}/{b}/{c}/{d}")),
                    _ => parts.push(format!("colr {kind}")),
                }
            }
            if let Some(d) = v(11) {
                let mut s = format!("ICC \"{d}\"");
                if let (Some(a), Some(b)) = (v(12), v(13)) {
                    let _ = write!(s, " with cicp {a}/{b}");
                }
                parts.push(s);
            }
            let key = format!("{}/{}", f[0], f[1]);
            map.insert(key, if parts.is_empty() { "none".into() } else { parts.join("; ") });
        }
        Ok(map)
    }
}
