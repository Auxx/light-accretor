//! `samples`: the Task 3 round trip on real images, plus transparency and
//! orientation checks.
//!
//! Each sample is loaded and decoded to scRGB the way the core would
//! (`roundtrip::decode`), then saved in every format that can hold the same
//! transfer function and primaries, loaded again, decoded again and
//! compared with the first decode.
//!
//! Writes `out/srt/<id>/<file>`, `out/samples.tsv`, `out/samples.md` and
//! `out/orientation.{tsv,md}`.

use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result};
use rs_vips::VipsImage;
use rs_vips::enums::BandFormat;

use crate::colour::{self, ADOBE, BT709, BT2020, DAVINCI_WG, P3, PROPHOTO, Primaries};
use crate::refs::Reference;
use crate::roundtrip::{self, Bits, Combo, Enc, Fmt, Row, Tf};

#[derive(Clone, Copy)]
enum Kind {
    /// HDR described by CICP (PQ or HLG with an H.273 primaries code).
    HdrCicp(Primaries, Tf),
    /// SDR with H.273 primaries: CICP where the format has it, else the
    /// source's ICC profile (or libvips' "srgb").
    SdrCicp(Primaries),
    /// Only an ICC profile can describe it (Adobe RGB, ProPhoto, DaVinci WG
    /// PQ). `Tf::Pq` marks a PQ profile.
    Icc(Primaries, Tf),
}

struct Spec {
    id: &'static str,
    file: &'static str,
    kind: Kind,
    /// Use 16 bit (or 10 for AVIF) for SDR outputs.
    deep: bool,
}

const SPECS: &[Spec] = &[
    Spec { id: "S3", file: "lr/sample.avif", kind: Kind::HdrCicp(BT2020, Tf::Pq), deep: true },
    Spec { id: "S4", file: "lr/sample.jxl", kind: Kind::HdrCicp(BT2020, Tf::Pq), deep: true },
    Spec { id: "S7", file: "fh.png", kind: Kind::HdrCicp(BT2020, Tf::Pq), deep: true },
    Spec { id: "S6", file: "lr/sample-sdr.jpg", kind: Kind::Icc(ADOBE, Tf::Icc), deep: false },
    Spec { id: "S11", file: "lr/sample-sdr2.jpg", kind: Kind::SdrCicp(P3), deep: false },
    Spec { id: "S12", file: "generated/prophoto-sdr.jxl", kind: Kind::Icc(PROPHOTO, Tf::Icc), deep: true },
    Spec { id: "S12", file: "generated/davinci-wg-pq.jxl", kind: Kind::Icc(DAVINCI_WG, Tf::Pq), deep: true },
    Spec { id: "S14", file: "settings.png", kind: Kind::SdrCicp(BT709), deep: false },
];

fn combo(fmt: Fmt, bits: Bits, enc: &Enc, lossless: bool, matrix: Option<i32>) -> Combo {
    Combo { fmt, bits, enc: enc.clone(), lossless, matrix }
}

fn combos(spec: &Spec, icc: Option<&str>) -> Vec<Combo> {
    let mut v = Vec::new();
    let both = [true, false];
    match spec.kind {
        Kind::HdrCicp(p, tf) => {
            let e = roundtrip::cicp(p, tf);
            v.push(combo(Fmt::Png, Bits::B16, &e, true, None));
            for bits in [Bits::B10, Bits::B12] {
                for l in both {
                    v.push(combo(Fmt::Avif, bits, &e, l, None));
                }
            }
            v.push(combo(Fmt::Avif, Bits::B10, &e, false, Some(9)));
            for bits in [Bits::B16, Bits::Float] {
                for l in both {
                    v.push(combo(Fmt::Jxl, bits, &e, l, None));
                }
            }
        }
        Kind::SdrCicp(p) => {
            let e = roundtrip::cicp(p, Tf::Srgb);
            let icc_enc = match icc {
                Some(path) => Enc::Icc { prim: p, profile: path.to_string(), label: "source profile", tf: Tf::Srgb },
                None => Enc::Icc { prim: p, profile: "srgb".into(), label: "sRGB", tf: Tf::Srgb },
            };
            v.push(combo(Fmt::Png, if spec.deep { Bits::B16 } else { Bits::B8 }, &e, true, None));
            for l in both {
                v.push(combo(Fmt::Avif, if spec.deep { Bits::B10 } else { Bits::B8 }, &e, l, None));
            }
            v.push(combo(Fmt::Avif, if spec.deep { Bits::B10 } else { Bits::B8 }, &e, false, Some(1)));
            for l in both {
                v.push(combo(Fmt::Jxl, if spec.deep { Bits::B16 } else { Bits::B8 }, &e, l, None));
            }
            for l in both {
                v.push(combo(Fmt::Jpeg, Bits::B8, &icc_enc, l, None));
                v.push(combo(Fmt::Webp, Bits::B8, &icc_enc, l, None));
            }
        }
        Kind::Icc(p, tf) => {
            let label = if tf == Tf::Pq { "source PQ profile" } else { "source profile" };
            let e = Enc::Icc { prim: p, profile: icc.unwrap_or_default().to_string(), label, tf };
            if tf == Tf::Pq {
                // Only JPEG XL can carry PQ with custom primaries.
                for l in both {
                    v.push(combo(Fmt::Jxl, Bits::B16, &e, l, None));
                }
            } else {
                v.push(combo(Fmt::Png, if spec.deep { Bits::B16 } else { Bits::B8 }, &e, true, None));
                for l in both {
                    v.push(combo(Fmt::Avif, if spec.deep { Bits::B10 } else { Bits::B8 }, &e, l, None));
                    v.push(combo(Fmt::Jxl, if spec.deep { Bits::B16 } else { Bits::B8 }, &e, l, None));
                    v.push(combo(Fmt::Jpeg, Bits::B8, &e, l, None));
                    v.push(combo(Fmt::Webp, Bits::B8, &e, l, None));
                }
            }
        }
    }
    v
}

fn prim_tf(kind: Kind) -> (Primaries, Tf) {
    match kind {
        Kind::HdrCicp(p, tf) => (p, tf),
        Kind::SdrCicp(p) => (p, Tf::Srgb),
        Kind::Icc(p, tf) => (p, tf),
    }
}

/// The alpha band scaled to 0…1, if there is one.
fn alpha(img: &VipsImage) -> Result<Option<Vec<f32>>> {
    if img.get_bands() < 4 {
        return Ok(None);
    }
    let max = match img.get_format()? {
        BandFormat::Uchar => 255.0,
        BandFormat::Ushort => 65535.0,
        _ => 1.0,
    };
    let a = img.extract_band(3)?.cast(BandFormat::Float)?.linear(&[1.0 / max], &[0.0])?;
    let bytes = a.write_to_memory();
    Ok(Some(bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()))
}

pub fn run(out: &Path, samples: &Path, only: Option<&str>) -> Result<()> {
    let to2020 = colour::convert(&BT709, &BT2020);
    let profiles = out.join("profiles");
    std::fs::create_dir_all(&profiles)?;
    let mut rows = Vec::new();
    for spec in SPECS {
        if only.is_some_and(|o| !spec.file.contains(o) && spec.id != o) {
            continue;
        }
        let src_path = samples.join(spec.file);
        let src = VipsImage::new_from_file(src_path.to_str().unwrap())?;
        let icc = match src.get_blob("icc-profile-data") {
            Ok(b) => {
                let stem = Path::new(spec.file).file_stem().unwrap().to_string_lossy().to_string();
                let p = profiles.join(format!("{}-{stem}.icc", spec.id));
                std::fs::write(&p, b)?;
                Some(p.to_str().unwrap().to_string())
            }
            Err(_) => None,
        };
        let first = roundtrip::decode(&src).with_context(|| spec.file.to_string())?;
        let data = roundtrip::floats(&first.image)?;
        let reference = Reference {
            name: format!("{} {}", spec.id, spec.file),
            width: first.image.get_width() as usize,
            height: first.image.get_height() as usize,
            data,
        };
        let src_alpha = alpha(&src)?;
        let (prim, tf) = prim_tf(spec.kind);
        let stem = Path::new(spec.file).file_stem().unwrap().to_string_lossy().to_string();
        let dir = out.join("srt").join(format!("{}-{stem}", spec.id));
        std::fs::create_dir_all(&dir)?;
        eprintln!("{} {}: decoded via {} ({}×{})", spec.id, spec.file, first.method, reference.width, reference.height);

        for c in combos(spec, icc.as_deref()) {
            let mode = if c.lossless { "lossless" } else { "lossy" };
            let matrix = c.matrix.map(|m| format!("-ycc{m}")).unwrap_or_default();
            let name = format!("{}-{}-{}-{mode}{matrix}.{}", c.fmt.ext(), c.bits.name(), c.enc.slug(), c.fmt.ext());
            let path = dir.join(&name);
            let mut encoding = c.enc.label();
            if let Some(m) = c.matrix {
                let _ = write!(encoding, ", YCbCr matrix {m}");
            }
            let mut row = Row {
                reference: reference.name.clone(),
                file: format!("srt/{}-{stem}/{name}", spec.id),
                format: c.fmt.name().into(),
                bits: c.bits.name(),
                encoding,
                mode: mode.into(),
                size: 0,
                method: String::new(),
                stats: None,
                note: String::new(),
                tags: String::new(),
                ref_img: format!("../../../samples/{}", spec.file),
            };
            let result = (|| -> Result<()> {
                let enc = roundtrip::encode(&first.image, &c)?;
                roundtrip::save(&enc, &c, path.to_str().unwrap())?;
                let loaded = VipsImage::new_from_file(path.to_str().unwrap())?;
                let d = roundtrip::decode(&loaded)?;
                let got = roundtrip::floats(&d.image)?;
                let stats = roundtrip::compare(&reference, &got, &prim, tf, &to2020)?;
                let mut note = d.note;
                if let Some((x, y, e, g)) = stats.worst {
                    let _ = write!(
                        note,
                        "worst at x {x}, y {y}: want {:.3} {:.3} {:.3}, got {:.3} {:.3} {:.3}; ",
                        e[0], e[1], e[2], g[0], g[1], g[2]
                    );
                }
                match (&src_alpha, alpha(&loaded)?) {
                    (Some(a), Some(b)) => {
                        let max = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max);
                        let _ = write!(note, "alpha kept (max difference {max:.4}); ");
                    }
                    (Some(_), None) => note.push_str("ALPHA LOST; "),
                    _ => {}
                }
                let _ = write!(
                    note,
                    "loaded {}×{} {} bands {:?}",
                    loaded.get_width(),
                    loaded.get_height(),
                    loaded.get_bands(),
                    loaded.get_format()?
                );
                row.method = d.method;
                row.stats = Some(stats);
                row.note = note;
                Ok(())
            })();
            if let Err(e) = result {
                row.note = format!("ERROR: {}", e.to_string().replace(['\n', '\t'], " "));
                rs_vips::Vips::error_clear();
            }
            row.size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            eprintln!("  {name}: {}", roundtrip::short(&row));
            rows.push(row);
        }
    }
    roundtrip::tags::fill(out, &mut rows, "srt");
    roundtrip::write_tsv(&out.join("samples.tsv"), &rows)?;
    roundtrip::write_md(&out.join("samples.md"), &rows)?;
    println!("{} results → {}", rows.len(), out.join("samples.md").display());
    orientation(out, samples)?;
    Ok(())
}

// ------------------------------------------------------------ orientation

/// S10 rotated (EXIF orientation 6), shrunk to a quarter, saved to every
/// format as loaded and after `autorot`, then loaded again.
fn orientation(out: &Path, samples: &Path) -> Result<()> {
    let dir = out.join("orient");
    std::fs::create_dir_all(&dir)?;
    let src = VipsImage::new_from_file(samples.join("generated/android2-rotated.jpg").to_str().unwrap())?;
    // resize keeps the metadata, orientation included (thumbnail would
    // apply it).
    let small = src.resize(0.25)?;
    let upright = small.autorot()?;
    let want = upright.write_to_memory();

    let mut tsv = String::from("format\tvariant\tfile\tsize\tloaded\torientation_field\tfile_tags\tafter_autorot\n");
    let mut md = String::from(
        "| Format | Saved | Loaded size | `orientation` field after load | Orientation in the file (exiftool / jxlinfo) | After `autorot` |\n| --- | --- | --- | --- | --- | --- |\n",
    );
    for fmt in [Fmt::Jpeg, Fmt::Png, Fmt::Webp, Fmt::Avif, Fmt::Jxl] {
        for (variant, img) in [("as loaded (orientation 6)", &small), ("after autorot", &upright)] {
            let slug = if variant.starts_with("as") { "kept" } else { "autorot" };
            let name = format!("{}-{slug}.{}", fmt.ext(), fmt.ext());
            let path = dir.join(&name);
            let c = Combo { fmt, bits: Bits::B8, enc: Enc::Auto, lossless: false, matrix: None };
            let line = match roundtrip::save(img, &c, path.to_str().unwrap()) {
                Err(e) => format!("ERROR {e}\t\t\t\t"),
                Ok(()) => {
                    let loaded = VipsImage::new_from_file(path.to_str().unwrap())?;
                    let o = loaded.get_orientation();
                    let tags = file_orientation(&path, fmt);
                    let rot = loaded.autorot()?;
                    let same_size = rot.get_width() == upright.get_width() && rot.get_height() == upright.get_height();
                    let verdict = if same_size {
                        let got = rot.write_to_memory();
                        let diff: f64 = want.iter().zip(&got).map(|(a, b)| (*a as f64 - *b as f64).abs()).sum::<f64>()
                            / want.len() as f64;
                        if diff < 8.0 { format!("upright ✅ (mean diff {diff:.1})") } else { format!("WRONG content (mean diff {diff:.1})") }
                    } else {
                        format!("WRONG: {}×{}", rot.get_width(), rot.get_height())
                    };
                    format!(
                        "{}×{}\t{o}\t{tags}\t{verdict}",
                        loaded.get_width(),
                        loaded.get_height()
                    )
                }
            };
            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            let _ = writeln!(tsv, "{}\t{variant}\torient/{name}\t{size}\t{line}", fmt.name());
            let f: Vec<&str> = line.split('\t').collect();
            let _ = writeln!(
                md,
                "| {} | {variant} | {} | {} | {} | {} |",
                fmt.name(),
                f.first().unwrap_or(&""),
                f.get(1).unwrap_or(&""),
                f.get(2).unwrap_or(&""),
                f.get(3).unwrap_or(&"")
            );
        }
    }
    std::fs::write(out.join("orientation.tsv"), tsv)?;
    std::fs::write(out.join("orientation.md"), &md)?;
    println!("{md}");
    Ok(())
}

/// What an independent tool sees: EXIF/XMP orientation, HEIF irot/imir,
/// JPEG XL's own orientation.
fn file_orientation(path: &Path, fmt: Fmt) -> String {
    let mut parts = Vec::new();
    if let Ok(o) = Command::new("exiftool")
        .args(["-s", "-a", "-G1", "-n", "-Orientation", "-Rotation", "-Mirroring"])
        .arg(path)
        .output()
    {
        for l in String::from_utf8_lossy(&o.stdout).lines() {
            parts.push(l.split_whitespace().collect::<Vec<_>>().join(" "));
        }
    }
    if fmt == Fmt::Jxl
        && let Some(exe) = roundtrip::tags::find_jxlinfo()
        && let Ok(o) = Command::new(exe).arg(path).output()
    {
        let text = String::from_utf8_lossy(&o.stdout);
        match text.lines().find(|l| l.to_lowercase().contains("orientation")) {
            Some(l) => parts.push(format!("jxlinfo: {}", l.trim())),
            None => parts.push("jxlinfo: no orientation (1)".into()),
        }
    }
    if parts.is_empty() { "none".into() } else { parts.join("; ") }
}
