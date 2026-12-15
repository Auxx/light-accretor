//! `metadata`: what each saver writes for each `keep` setting, DPI,
//! orientation when EXIF is dropped, removing GPS while keeping EXIF, and
//! XMP in gain map JPEGs. Checked with exiftool (independent of libvips).
//!
//! Writes `out/md/…` and `out/metadata.md`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result};
use rs_vips::VipsImage;
use rs_vips::enums::{ForeignHeifCompression, ForeignKeep};
use rs_vips::voption::{Setter, VOption};

const FORMATS: &[&str] = &["jpg", "png", "webp", "avif", "jxl"];

const KEEPS: &[(&str, ForeignKeep)] = &[
    ("none", ForeignKeep::None),
    ("exif", ForeignKeep::Exif),
    ("xmp", ForeignKeep::Xmp),
    ("iptc", ForeignKeep::Iptc),
    ("icc", ForeignKeep::Icc),
    ("other", ForeignKeep::Other),
    ("all", ForeignKeep::All),
];

fn save(img: &VipsImage, path: &Path, keep: i32) -> Result<()> {
    let p = path.to_str().unwrap();
    let o = || VOption::new().set("keep", keep);
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "jpg" => img.jpegsave_with_opts(p, o())?,
        "png" => img.pngsave_with_opts(p, o())?,
        "webp" => img.webpsave_with_opts(p, o())?,
        "avif" => img.heifsave_with_opts(
            p,
            o().set("compression", ForeignHeifCompression::Av1 as i32)
                .set("encoder", rs_vips::enums::ForeignHeifEncoder::Aom as i32),
        )?,
        "jxl" => img.jxlsave_with_opts(p, o())?,
        e => anyhow::bail!("unknown extension {e}"),
    }
    Ok(())
}

/// What exiftool finds in one file.
#[derive(Default, Clone)]
struct Found {
    exif: usize,
    gps: usize,
    xmp: usize,
    iptc: usize,
    app13: usize,
    icc: String,
    other: usize,
    orientation: String,
    resolution: Vec<String>,
}

impl Found {
    fn summary(&self) -> String {
        let mut v = Vec::new();
        if self.exif > 0 {
            v.push(format!("EXIF {}", self.exif));
        }
        if self.gps > 0 {
            v.push(format!("GPS {}", self.gps));
        }
        if self.xmp > 0 {
            v.push(format!("XMP {}", self.xmp));
        }
        if self.iptc > 0 {
            v.push(format!("IPTC {}", self.iptc));
        }
        if self.app13 > 0 {
            v.push(format!("Photoshop APP13 {}", self.app13));
        }
        if !self.icc.is_empty() {
            v.push(format!("ICC \"{}\"", self.icc));
        }
        if self.other > 0 {
            v.push(format!("text {}", self.other));
        }
        if !self.orientation.is_empty() {
            v.push(format!("orientation {}", self.orientation));
        }
        if v.is_empty() { "nothing".into() } else { v.join(", ") }
    }
}

/// One exiftool run over a folder: file name → what's in it.
fn exiftool(dir: &Path) -> Result<BTreeMap<String, Found>> {
    let o = Command::new("exiftool")
        .args(["-G0:1", "-s", "-a", "-n", "-r"])
        .arg(dir)
        .output()
        .context("exiftool")?;
    let text = String::from_utf8_lossy(&o.stdout);
    let mut map = BTreeMap::new();
    let mut cur: Option<(String, Found)> = None;
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("======== ") {
            if let Some((n, f)) = cur.take() {
                map.insert(n, f);
            }
            let file = Path::new(name.trim()).file_name().unwrap().to_string_lossy().to_string();
            cur = Some((file, Found::default()));
            continue;
        }
        let Some((_, f)) = cur.as_mut() else { continue };
        let Some(rest) = line.strip_prefix('[') else { continue };
        let Some((group, tail)) = rest.split_once(']') else { continue };
        let (tag, value) = tail.split_once(':').map(|(a, b)| (a.trim(), b.trim())).unwrap_or((tail.trim(), ""));
        let fam0 = group.split(':').next().unwrap_or("");
        match fam0 {
            "EXIF" => {
                f.exif += 1;
                if group.ends_with("GPS") {
                    f.gps += 1;
                }
                if tag == "Orientation" && group.ends_with("IFD0") {
                    f.orientation = value.to_string();
                }
            }
            "XMP" => f.xmp += 1,
            "IPTC" => f.iptc += 1,
            "Photoshop" => f.app13 += 1,
            "ICC_Profile" if tag == "ProfileDescription" => f.icc = value.to_string(),
            // PNG text chunks: tEXt/iTXt/zTXt other than the ones exiftool
            // derives itself
            "PNG" if group.ends_with(":PNG") && !["ImageWidth", "ImageHeight", "BitDepth", "ColorType", "Compression", "Filter", "Interlace", "SignificantBits", "PixelsPerUnitX", "PixelsPerUnitY", "PixelUnits", "SRGBRendering", "Gamma", "WhitePointX", "WhitePointY", "RedX", "RedY", "GreenX", "GreenY", "BlueX", "BlueY"].contains(&tag) => f.other += 1,
            _ => {}
        }
        if ["XResolution", "YResolution", "ResolutionUnit", "PixelsPerUnitX", "PixelUnits"].contains(&tag) {
            f.resolution.push(format!("{group} {tag}={value}"));
        }
    }
    if let Some((n, f)) = cur.take() {
        map.insert(n, f);
    }
    Ok(map)
}

pub fn run(out: &Path, samples: &Path) -> Result<()> {
    let dir = out.join("md");
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    std::fs::create_dir_all(&dir)?;
    let mut md = String::new();

    // A source with real IPTC records: S6 plus keywords and a by-line,
    // written by exiftool into a folder that isn't wiped.
    let src_dir = out.join("md-src");
    std::fs::create_dir_all(&src_dir)?;
    let iptc_src = src_dir.join("s6-iptc.jpg");
    if !iptc_src.exists() {
        let st = Command::new("exiftool")
            .args(["-q", "-IPTC:Keywords=Light Accretor test", "-IPTC:By-line=Test author", "-o"])
            .arg(&iptc_src)
            .arg(samples.join("lr/sample-sdr.jpg"))
            .status()?;
        anyhow::ensure!(st.success(), "exiftool failed to write {}", iptc_src.display());
    }
    let s6i = VipsImage::new_from_file(iptc_src.to_str().unwrap())?;

    // Sources (resize keeps the metadata).
    let s10 = VipsImage::new_from_file(samples.join("generated/android2-rotated.jpg").to_str().unwrap())?.resize(0.25)?;
    let s6 = VipsImage::new_from_file(samples.join("lr/sample-sdr.jpg").to_str().unwrap())?;
    let s7 = VipsImage::new_from_file(samples.join("fh.png").to_str().unwrap())?.resize(0.25)?;
    let sources: [(&str, &str, &VipsImage); 4] = [
        ("s10", "S10 rotated (EXIF with GPS and orientation 6, XMP, ICC sRGB)", &s10),
        ("s6", "S6 (EXIF, XMP, Photoshop APP13 without IPTC records, ICC Adobe RGB, 240 DPI)", &s6),
        ("s6i", "S6 with IPTC keywords and by-line added by exiftool", &s6i),
        ("s7", "S7, HDR (ICC, XMP, EXIF, cICP); JPEG goes through uhdrsave", &s7),
    ];

    // ---- 1. keep
    let source_found = {
        let tmp = dir.join("sources");
        std::fs::create_dir_all(&tmp)?;
        for (id, _, img) in &sources {
            save(img, &tmp.join(format!("{id}-source.{}", if *id == "s7" { "png" } else { "jpg" })), ForeignKeep::All as i32)?;
        }
        exiftool(&tmp)?
    };
    for (id, label, img) in &sources {
        for fmt in FORMATS {
            for (kname, k) in KEEPS {
                let path = dir.join(format!("{id}-{kname}.{fmt}"));
                if let Err(e) = save(img, &path, *k as i32) {
                    eprintln!("{}: {e}", path.display());
                }
            }
        }
        let _ = label;
    }
    let found = exiftool(&dir)?;
    md.push_str("## `keep`: what each saver writes (exiftool)\n\nCounts are exiftool tags per group (`-G0:1 -a`). *text*: PNG text chunks. A file saved with `keep: all` in the source's own format is shown first.\n\n");
    for (id, label, _) in &sources {
        let src_key = format!("{id}-source.{}", if *id == "s7" { "png" } else { "jpg" });
        let _ = writeln!(
            md,
            "### {label}\n\nSource (re-saved with `keep: all`): {}\n\n| keep | {} |\n| --- |{}",
            source_found.get(&src_key).map(|f| f.summary()).unwrap_or_default(),
            FORMATS.iter().map(|f| f.to_uppercase()).collect::<Vec<_>>().join(" | "),
            " --- |".repeat(FORMATS.len())
        );
        for (kname, _) in KEEPS {
            let cells: Vec<String> = FORMATS
                .iter()
                .map(|fmt| found.get(&format!("{id}-{kname}.{fmt}")).map(|f| f.summary()).unwrap_or_else(|| "(failed)".into()))
                .collect();
            let _ = writeln!(md, "| {kname} | {} |", cells.join(" | "));
        }
        md.push('\n');
    }

    // ---- 2. DPI
    md.push_str("## DPI\n\nS6 (240 DPI in the file) with `xres`/`yres` set to 300 DPI on a copy, saved with `keep: all` and `keep: none`. What exiftool finds, and what libvips reads back.\n\n| Format | keep | In the file | libvips reads back |\n| --- | --- | --- | --- |\n");
    let ddir = dir.join("dpi");
    std::fs::create_dir_all(&ddir)?;
    // xres/yres are header fields; set them through copy.
    let dpi300 = s6.copy_with_opts(VOption::new().set("xres", 300.0 / 25.4).set("yres", 300.0 / 25.4))?;
    for fmt in FORMATS {
        for (kname, k) in [("all", ForeignKeep::All), ("none", ForeignKeep::None)] {
            save(&dpi300, &ddir.join(format!("dpi-{kname}.{fmt}")), k as i32)?;
        }
    }
    let dfound = exiftool(&ddir)?;
    for fmt in FORMATS {
        for kname in ["all", "none"] {
            let name = format!("dpi-{kname}.{fmt}");
            let back = VipsImage::new_from_file(ddir.join(&name).to_str().unwrap())?;
            let res = dfound.get(&name).map(|f| f.resolution.join("; ")).unwrap_or_default();
            let _ = writeln!(
                md,
                "| {} | {kname} | {} | {:.1} × {:.1} DPI |",
                fmt.to_uppercase(),
                if res.is_empty() { "nothing".into() } else { res },
                back.get_xres() * 25.4,
                back.get_yres() * 25.4
            );
        }
    }
    md.push('\n');

    // ---- 2b. EXIF with only the resolution
    md.push_str("## EXIF with only the resolution\n\nS6 at 300 DPI: every `exif-ifd*` field removed except IFD0 `XResolution`, `YResolution`, `ResolutionUnit`, and `jpeg-thumbnail-data` removed; saved with `keep: exif`.\n\n| Format | In the file | libvips reads back |\n| --- | --- | --- |\n");
    let mdir = dir.join("minexif");
    std::fs::create_dir_all(&mdir)?;
    let mut min = dpi300.copy()?;
    let keep_fields = ["exif-ifd0-XResolution", "exif-ifd0-YResolution", "exif-ifd0-ResolutionUnit"];
    for f in crate::inspect::field_names(samples.join("lr/sample-sdr.jpg").to_str().unwrap())? {
        if (f.starts_with("exif-ifd") && !keep_fields.contains(&f.as_str())) || f == "jpeg-thumbnail-data" {
            min.remove(&f)?;
        }
    }
    for fmt in FORMATS {
        save(&min, &mdir.join(format!("min.{fmt}")), ForeignKeep::Exif as i32)?;
    }
    let mfound = exiftool(&mdir)?;
    for fmt in FORMATS {
        let name = format!("min.{fmt}");
        let back = VipsImage::new_from_file(mdir.join(&name).to_str().unwrap())?;
        let f = mfound.get(&name).cloned().unwrap_or_default();
        let _ = writeln!(
            md,
            "| {} | {}; {} | {:.1} DPI |",
            fmt.to_uppercase(),
            f.summary(),
            f.resolution.join(", "),
            back.get_xres() * 25.4
        );
    }
    md.push('\n');

    // ---- 3. GPS
    md.push_str("## Removing GPS, keeping the rest of EXIF\n\nS10: all `exif-ifd3-*` fields (the GPS IFD) removed from a copy, saved with `keep: all`.\n\n| Format | Before (keep all) | After removing `exif-ifd3-*` |\n| --- | --- | --- |\n");
    let gdir = dir.join("gps");
    std::fs::create_dir_all(&gdir)?;
    let mut nogps = s10.copy()?;
    // rs-vips can't list fields; the resized copy has the source file's.
    let fields = crate::inspect::field_names(samples.join("generated/android2-rotated.jpg").to_str().unwrap())?;
    let gps_fields: Vec<&String> = fields.iter().filter(|f| f.starts_with("exif-ifd3-")).collect();
    for f in &gps_fields {
        nogps.remove(f)?;
    }
    for fmt in FORMATS {
        save(&nogps, &gdir.join(format!("nogps.{fmt}")), ForeignKeep::All as i32)?;
    }
    let gfound = exiftool(&gdir)?;
    for fmt in FORMATS {
        let before = found.get(&format!("s10-all.{fmt}")).map(|f| f.summary()).unwrap_or_default();
        let after = gfound.get(&format!("nogps.{fmt}")).map(|f| f.summary()).unwrap_or_default();
        let _ = writeln!(md, "| {} | {before} | {after} |", fmt.to_uppercase());
    }
    let _ = writeln!(md, "\n{} GPS fields removed: {}.\n", gps_fields.len(), gps_fields.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", "));

    // ---- 4. orientation when EXIF is dropped
    md.push_str("## Orientation when EXIF is not kept\n\nS10 rotated (orientation 6), reloaded with libvips. *Upright* means `autorot` after reloading gives the upright 1020×768 image.\n\n| Format | keep | `orientation` after reload | Upright? |\n| --- | --- | --- | --- |\n");
    for fmt in FORMATS {
        for kname in ["none", "xmp", "exif", "all"] {
            let p = dir.join(format!("s10-{kname}.{fmt}"));
            let line = match VipsImage::new_from_file(p.to_str().unwrap()) {
                Ok(img) => {
                    let r = img.autorot()?;
                    let up = r.get_width() > r.get_height();
                    format!("{} | {}", img.get_orientation(), if up { "yes" } else { "**no, sideways**" })
                }
                Err(e) => format!("ERROR {e} |"),
            };
            let _ = writeln!(md, "| {} | {kname} | {line} |", fmt.to_uppercase());
        }
    }
    md.push('\n');

    // ---- 5. gain map JPEG
    md.push_str("## Gain map JPEG (`uhdrsave`)\n\nS5 loaded with `uhdrload` (no XMP, LV-9); then with the XMP from `jpegload` attached by hand.\n\n| Input | keep | In the file | Gain map after reload |\n| --- | --- | --- | --- |\n");
    let udir = dir.join("uhdr");
    std::fs::create_dir_all(&udir)?;
    let s5 = VipsImage::new_from_file(samples.join("lr/sample.jpg").to_str().unwrap())?;
    let s5_xmp = VipsImage::jpegload(samples.join("lr/sample.jpg").to_str().unwrap())?.get_blob("xmp-data")?;
    let mut with_xmp = s5.copy()?;
    with_xmp.set_blob_copy("xmp-data", &s5_xmp)?;
    let cases: [(&str, &VipsImage, &str, i32); 4] = [
        ("uhdrload", &s5, "all", ForeignKeep::All as i32),
        ("uhdrload + XMP", &with_xmp, "all", ForeignKeep::All as i32),
        ("uhdrload + XMP", &with_xmp, "none", ForeignKeep::None as i32),
        ("uhdrload + XMP", &with_xmp, "all but gain map", ForeignKeep::All as i32 & !(ForeignKeep::Gainmap as i32)),
    ];
    for (i, (label, img, kname, keep)) in cases.iter().enumerate() {
        let p = udir.join(format!("s5-{i}.jpg"));
        let r = img.uhdrsave_with_opts(p.to_str().unwrap(), VOption::new().set("keep", *keep));
        if let Err(e) = r {
            let _ = writeln!(md, "| {label} | {kname} | ERROR {e} | |");
            continue;
        }
        let back = VipsImage::new_from_file(p.to_str().unwrap())?;
        let gm = back.get_gainmap().map(|g| format!("yes, {}×{}", g.get_width(), g.get_height())).unwrap_or_else(|| "no".into());
        let f = exiftool(&udir)?.get(&format!("s5-{i}.jpg")).cloned().unwrap_or_default();
        let _ = writeln!(md, "| {label} | {kname} | {} | {gm} |", f.summary());
    }

    std::fs::write(out.join("metadata.md"), &md)?;
    println!("{md}");
    Ok(())
}
