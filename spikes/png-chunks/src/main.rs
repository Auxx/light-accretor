//! `png-chunks <file>…`: lists the chunks of PNG files in file order with
//! their decoded values (the colour chunks cICP, iCCP, sRGB, gAMA, cHRM,
//! cLLI and mDCV in full), and a `Disagreements` section (D-2.3: how HDR
//! PNGs, compliant or not, say what they are).
//!
//! The core links libvips: on Linux `build.rs` adds the rpath; on Windows put
//! libvips' `bin` folder on `PATH`. Exit 1 if a file couldn't be read, 2
//! without arguments.

mod claims;
mod icc;

use claims::{Claim, Tf, cicp_names, cicp_primaries, cicp_tf, disagreements, std_primaries};
use light_accretor::check::tags;
use light_accretor::settings::Format;
use std::path::Path;

const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
/// Chunks that must appear once (PNG 3rd edition, 5.x).
const SINGLE: [&str; 13] = [
    "IHDR", "PLTE", "cICP", "iCCP", "sRGB", "gAMA", "cHRM", "cLLI", "mDCV", "pHYs", "sBIT", "tIME",
    "eXIf",
];
/// Colour chunks that must come before IDAT.
const BEFORE_IDAT: [&str; 7] = ["cICP", "iCCP", "sRGB", "gAMA", "cHRM", "cLLI", "mDCV"];

/// CRC-32 (ISO 3309) over the type and data.
fn crc32(parts: &[&[u8]]) -> u32 {
    let mut c = !0u32;
    for &b in parts.iter().copied().flatten() {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 == 1 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

fn be32(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

fn be16(d: &[u8], at: usize) -> Option<u32> {
    Some(u16::from_be_bytes(d.get(at..at + 2)?.try_into().ok()?) as u32)
}

/// Latin-1 text up to the first NUL, and the rest after it.
fn split_nul(d: &[u8]) -> (String, &[u8]) {
    let n = d.iter().position(|&b| b == 0).unwrap_or(d.len());
    let s = d[..n].iter().map(|&b| b as char).collect();
    (s, d.get(n + 1..).unwrap_or(&[]))
}

fn short(s: &str) -> String {
    let t: String = s
        .chars()
        .take(80)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if s.chars().count() > 80 {
        format!("{t}…")
    } else {
        t
    }
}

fn xy4(d: &[u8], at: usize, unit: f64) -> Option<(f64, f64)> {
    Some((be16(d, at)? as f64 * unit, be16(d, at + 2)? as f64 * unit))
}

fn near(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() < 0.002 && (a.1 - b.1).abs() < 0.002
}

/// Everything about one file that the chunks decoders collect.
#[derive(Default)]
struct State {
    claims: Vec<Claim>,
    has_cicp: bool,
    seen: Vec<String>,
    after_idat: bool,
    /// What the png crate made of the file (for the inflated profile).
    decoded: Option<Result<tags::Tags, String>>,
}

impl State {
    fn chunk(&mut self, name: &str, d: &[u8]) -> Vec<String> {
        let bad = || vec![format!("malformed ({} bytes)", d.len())];
        match name {
            "IHDR" => {
                let (Some(w), Some(h), Some(&[depth, ct, _, _, il])) = (
                    be32(d, 0),
                    be32(d, 4),
                    d.get(8..13).and_then(|s| s.as_array::<5>()),
                ) else {
                    return bad();
                };
                let ct = match ct {
                    0 => "greyscale",
                    2 => "RGB",
                    3 => "indexed",
                    4 => "greyscale+alpha",
                    6 => "RGBA",
                    _ => "unknown colour type",
                };
                vec![format!(
                    "{w}x{h}, {depth} bit, {ct}, {}",
                    if il == 1 {
                        "Adam7 interlaced"
                    } else {
                        "not interlaced"
                    }
                )]
            }
            "cICP" => {
                let Some(&[p, t, m, r]) = d.get(..4).and_then(|s| s.as_array::<4>()) else {
                    return bad();
                };
                let c = [p, t, m, r].map(i32::from);
                self.has_cicp = true;
                self.claims.push(Claim {
                    from: "cICP",
                    primaries: cicp_primaries(c[0]).map(String::from),
                    tf: Some(cicp_tf(c[1])),
                });
                vec![cicp_names(c)]
            }
            "iCCP" => self.iccp(d),
            "sRGB" => {
                let Some(&i) = d.first() else { return bad() };
                self.claims.push(Claim {
                    from: "sRGB",
                    primaries: Some("sRGB".into()),
                    tf: Some(Tf::Srgb),
                });
                let n = [
                    "perceptual",
                    "relative colorimetric",
                    "saturation",
                    "absolute colorimetric",
                ];
                vec![format!(
                    "rendering intent {i} ({})",
                    n.get(i as usize).unwrap_or(&"?")
                )]
            }
            "gAMA" => {
                let Some(v) = be32(d, 0) else { return bad() };
                let g = v as f64 / 100000.0;
                self.claims.push(Claim {
                    from: "gAMA",
                    primaries: None,
                    tf: Some(Tf::Gamma(1.0 / g)),
                });
                vec![format!("{g:.5}, reciprocal {:.4}", 1.0 / g)]
            }
            "cHRM" => {
                let pts: Option<Vec<(f64, f64)>> = (0..4)
                    .map(|i| {
                        Some((
                            be32(d, i * 8)? as f64 / 1e5,
                            be32(d, i * 8 + 4)? as f64 / 1e5,
                        ))
                    })
                    .collect();
                let Some(p) = pts else { return bad() };
                let m = std_primaries()
                    .into_iter()
                    .find(|s| near(p[1], s.r) && near(p[2], s.g) && near(p[3], s.b));
                self.claims.push(Claim {
                    from: "cHRM",
                    primaries: Some(m.as_ref().map_or("custom", |s| s.name).into()),
                    tf: None,
                });
                let f = |q: (f64, f64)| format!("({:.4},{:.4})", q.0, q.1);
                vec![format!(
                    "white {} R {} G {} B {}: {}",
                    f(p[0]),
                    f(p[1]),
                    f(p[2]),
                    f(p[3]),
                    m.map_or("no standard match".into(), |s| format!("match {}", s.name))
                )]
            }
            // `cLLi` and `mDCv` are the names in drafts of the 3rd edition.
            "cLLI" | "cLLi" => match (be32(d, 0), be32(d, 4)) {
                (Some(a), Some(b)) => vec![format!(
                    "MaxCLL {:.4} nits, MaxFALL {:.4} nits",
                    a as f64 / 1e4,
                    b as f64 / 1e4
                )],
                _ => bad(),
            },
            "mDCV" | "mDCv" => {
                // PNG 3rd ed.: three primaries (R, G, B), white point
                // (units 0.00002), then max and min luminance (0.0001 cd/m²).
                let pts: Option<Vec<(f64, f64)>> = (0..4).map(|i| xy4(d, i * 4, 2e-5)).collect();
                match (pts, be32(d, 16), be32(d, 20)) {
                    (Some(p), Some(hi), Some(lo)) => vec![format!(
                        "primaries R({:.4},{:.4}) G({:.4},{:.4}) B({:.4},{:.4}), white ({:.4},{:.4}), max {:.4} nits, min {:.4} nits",
                        p[0].0,
                        p[0].1,
                        p[1].0,
                        p[1].1,
                        p[2].0,
                        p[2].1,
                        p[3].0,
                        p[3].1,
                        hi as f64 / 1e4,
                        lo as f64 / 1e4
                    )],
                    _ => bad(),
                }
            }
            "pHYs" => match (be32(d, 0), be32(d, 4), d.get(8)) {
                (Some(x), Some(y), Some(&1)) => {
                    vec![format!(
                        "{x}x{y} per metre = {:.1}x{:.1} DPI",
                        x as f64 * 0.0254,
                        y as f64 * 0.0254
                    )]
                }
                (Some(x), Some(y), Some(_)) => {
                    vec![format!("{x}x{y}, unit unknown (aspect ratio only)")]
                }
                _ => bad(),
            },
            "sBIT" => vec![format!("significant bits {:?}", d)],
            "tIME" => match (be16(d, 0), d.get(2..7)) {
                (Some(y), Some(r)) => vec![format!(
                    "{y}-{:02}-{:02} {:02}:{:02}:{:02}",
                    r[0], r[1], r[2], r[3], r[4]
                )],
                _ => bad(),
            },
            "eXIf" => vec![format!("{} bytes of Exif", d.len())],
            "tEXt" => {
                let (k, t) = split_nul(d);
                vec![format!(
                    "{k:?}: {}",
                    short(&t.iter().map(|&b| b as char).collect::<String>())
                )]
            }
            "zTXt" => vec![format!("{:?}: compressed", split_nul(d).0)],
            "iTXt" => {
                let (k, r) = split_nul(d);
                match r.first() {
                    Some(0) => {
                        let (_, r) = split_nul(r.get(2..).unwrap_or(&[]));
                        let (_, r) = split_nul(r);
                        vec![format!("{k:?}: {}", short(&String::from_utf8_lossy(r)))]
                    }
                    _ => vec![format!("{k:?}: compressed")],
                }
            }
            _ => vec![],
        }
    }

    fn iccp(&mut self, d: &[u8]) -> Vec<String> {
        let (name, rest) = split_nul(d);
        let mut l = vec![format!(
            "profile name {name:?}, compression method {}",
            rest.first().map_or(-1, |&m| m as i32)
        )];
        let decoded = self.decoded.as_ref();
        let bytes = match decoded {
            Some(Ok(t)) => match &t.icc {
                Some(b) => b,
                None => {
                    l.push(
                        "the png crate gave NO profile for this iCCP chunk (it dropped it)".into(),
                    );
                    return l;
                }
            },
            Some(Err(e)) => {
                l.push(format!(
                    "the png crate failed on this file, so the profile is not inflated: {e}"
                ));
                return l;
            }
            None => return l,
        };
        let (lines, p, prim, tf) = icc::describe(bytes);
        l.extend(lines);
        self.claims.push(Claim {
            from: "iCCP colorants/curves",
            primaries: prim,
            tf,
        });
        if let Some(c) = p.and_then(|p| p.cicp) {
            self.claims.push(Claim {
                from: "iCCP cicp tag",
                primaries: cicp_primaries(c[0] as i32).map(String::from),
                tf: Some(cicp_tf(c[1] as i32)),
            });
        }
        l
    }
}

fn report(path: &Path) -> Result<(), String> {
    let b = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if b.get(..8) != Some(&SIGNATURE[..]) {
        return Err(format!("{}: not a PNG (bad signature)", path.display()));
    }
    println!("== {} ({} bytes)", path.display(), b.len());
    let mut st = State {
        decoded: Some(tags::read(path, Format::Png)),
        ..State::default()
    };
    let mut flags = Vec::new();
    let (mut at, mut idat) = (8, (0usize, 0usize));
    let flush = |idat: &mut (usize, usize)| {
        if idat.0 > 0 {
            println!("  IDAT x{}: {} bytes in total", idat.0, idat.1);
            *idat = (0, 0);
        }
    };
    while at < b.len() {
        let (Some(len), Some(ty)) = (be32(&b, at), b.get(at + 4..at + 8)) else {
            flush(&mut idat);
            flags.push(format!(
                "truncated: {} stray bytes at offset {at}",
                b.len() - at
            ));
            break;
        };
        let name: String = ty.iter().map(|&c| c as char).collect();
        let len = len as usize;
        let end = at + 8 + len;
        let Some(data) = b
            .get(at + 8..end.min(b.len()))
            .filter(|_| end + 4 <= b.len())
        else {
            flush(&mut idat);
            println!("  {name} {len} bytes");
            flags.push(format!(
                "truncated in {name}: needs {} more bytes",
                (end + 4).saturating_sub(b.len())
            ));
            break;
        };
        let crc = be32(&b, end);
        let crc_ok = crc == Some(crc32(&[ty, data]));
        if name == "IDAT" {
            st.after_idat = true;
            idat = (idat.0 + 1, idat.1 + len);
            if !crc_ok {
                flags.push("IDAT: bad CRC".into());
            }
            at = end + 4;
            continue;
        }
        flush(&mut idat);
        let lines = st.chunk(&name, data);
        let note = if crc_ok { "" } else { "  [BAD CRC]" };
        let first = lines.first().map(String::as_str).unwrap_or("");
        println!("  {name} {len} bytes{note}  {first}");
        for l in lines.iter().skip(1) {
            println!("      {l}");
        }
        if !crc_ok {
            flags.push(format!("{name}: bad CRC"));
        }
        if let Some(good) = ["cLLI", "mDCV", "cICP", "iCCP", "sRGB", "gAMA", "cHRM"]
            .iter()
            .find(|g| g.eq_ignore_ascii_case(&name) && **g != name)
        {
            flags.push(format!("{name}: wrong case, the chunk is {good}"));
        }
        if st.after_idat && BEFORE_IDAT.contains(&name.as_str()) {
            flags.push(format!("{name} after IDAT"));
        }
        if SINGLE.contains(&name.as_str()) && st.seen.contains(&name) {
            flags.push(format!("duplicate {name}"));
        }
        st.seen.push(name.clone());
        at = end + 4;
        if name == "IEND" {
            if at < b.len() {
                flags.push(format!("{} bytes after IEND", b.len() - at));
            }
            break;
        }
    }
    flush(&mut idat);
    if !st.seen.iter().any(|n| n == "IEND") && flags.iter().all(|f| !f.starts_with("truncated")) {
        flags.push("no IEND".into());
    }
    println!(
        "  Flags: {}",
        if flags.is_empty() {
            "none".into()
        } else {
            flags.join("; ")
        }
    );
    println!("  Disagreements:");
    for l in disagreements(&st.claims, st.has_cicp) {
        println!("    {l}");
    }
    Ok(())
}

fn main() {
    let files: Vec<_> = std::env::args_os().skip(1).collect();
    if files.is_empty() {
        eprintln!("usage: png-chunks <file.png>…");
        std::process::exit(2);
    }
    let mut failed = false;
    for f in files {
        if let Err(e) = report(Path::new(&f)) {
            eprintln!("error: {e}");
            failed = true;
        }
    }
    std::process::exit(i32::from(failed));
}
