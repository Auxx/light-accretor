//! Just enough ICC to recognise and decode a source's profile, and the
//! core's own profiles for results:
//!
//! - [`parse`]: version, colour space, description, the `cicp` tag (ICC
//!   v4.4, which DaVinci Resolve uses to mark HDR PNGs, LV-10), the RGB
//!   colorants, the chromatic adaptation and the tone curves.
//! - [`Profile::standard`]: whether a profile is sRGB, Display P3 or
//!   BT.2020 with the sRGB transfer function (REQ-FMT-002).
//! - [`write`]: small matrix-and-curve v4 profiles for sRGB, Display P3 and
//!   BT.2020 with the sRGB transfer function (REQ-FMT-005), so that no
//!   third party's profile is copied into results and Display P3 isn't
//!   libvips' compact `p3` (LV-7).

use super::{
    ADOBE_RGB, BT709, BT2020, DISPLAY_P3, ICC_D50_XYZ, Mat, Primaries, Rgb, srgb_decode, to_pcs, xy,
};

/// What the core reads from a profile.
#[derive(Clone, Debug, Default)]
pub struct Profile {
    /// "4.4", "2.1"
    pub version: String,
    /// The device class: `mntr`, `scnr`, `prtr`, …
    pub class: String,
    /// `RGB`, `GRAY`, `CMYK`
    pub colour_space: String,
    pub description: Option<String>,
    /// Colour primaries, transfer function, matrix, full range.
    pub cicp: Option<[u8; 4]>,
    /// RGB → PCS XYZ (D50), the columns being rXYZ, gXYZ and bXYZ.
    pub colorants: Option<Mat>,
    /// The `chad` tag: the adaptation from the device white to D50.
    pub chad: Option<Mat>,
    /// rTRC, gTRC, bTRC.
    pub curves: Option<[Curve; 3]>,
}

/// An ICC tone curve, signal → linear, both in [0, 1].
#[derive(Clone, Debug, PartialEq)]
pub enum Curve {
    Gamma(f64),
    Table(Vec<f64>),
    /// `para` function types 0–4, with up to 7 parameters g a b c d e f.
    Parametric(u16, [f64; 7]),
}

impl Curve {
    pub fn eval(&self, x: f64) -> f64 {
        let x = x.clamp(0.0, 1.0);
        match self {
            Curve::Gamma(g) => x.powf(*g),
            Curve::Table(t) => match t.len() {
                0 => x,
                1 => x.powf(t[0]),
                n => {
                    let p = x * (n - 1) as f64;
                    let i = (p.floor() as usize).min(n - 2);
                    let f = p - i as f64;
                    t[i] * (1.0 - f) + t[i + 1] * f
                }
            },
            Curve::Parametric(kind, [g, a, b, c, d, e, f]) => {
                let pow = |v: f64| if v > 0.0 { v.powf(*g) } else { 0.0 };
                match kind {
                    0 => pow(x),
                    1 => {
                        if x >= -b / a {
                            pow(a * x + b)
                        } else {
                            0.0
                        }
                    }
                    2 => {
                        if x >= -b / a {
                            pow(a * x + b) + c
                        } else {
                            *c
                        }
                    }
                    3 => {
                        if x >= *d {
                            pow(a * x + b)
                        } else {
                            c * x
                        }
                    }
                    _ => {
                        if x >= *d {
                            pow(a * x + b) + e
                        } else {
                            c * x + f
                        }
                    }
                }
            }
        }
    }
}

/// Whether a curve is within 1% of another's value at 1024 points (and
/// within 0.0001 where the value is below 0.01).
fn curves_match(c: &Curve, want: &dyn Fn(f64) -> f64) -> bool {
    (0..=1024).all(|i| {
        let x = i as f64 / 1024.0;
        let w = want(x);
        (c.eval(x) - w).abs() <= 0.01 * w.max(0.01)
    })
}

/// The standard encodings a profile can match (REQ-FMT-002).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standard {
    Srgb,
    DisplayP3,
    Bt2020,
}

impl Standard {
    pub fn primaries(self) -> Primaries {
        match self {
            Standard::Srgb => BT709,
            Standard::DisplayP3 => DISPLAY_P3,
            Standard::Bt2020 => BT2020,
        }
    }
}

impl Profile {
    /// The profile's primaries as xy, from its D50 colorants.
    pub fn colorant_xy(&self) -> Option<[(f64, f64); 3]> {
        let m = self.colorants?;
        Some([0, 1, 2].map(|c| xy([m[0][c], m[1][c], m[2][c]])))
    }

    /// Whether the colorants are those of `p`, adapted to D50, within
    /// 0.001 in xy.
    pub fn has_primaries(&self, p: &Primaries) -> bool {
        let (Some(got), want) = (self.colorant_xy(), to_pcs(p)) else {
            return false;
        };
        let want = [0, 1, 2].map(|c| xy([want[0][c], want[1][c], want[2][c]]));
        got.iter()
            .zip(&want)
            .all(|(a, b)| (a.0 - b.0).abs() <= 0.001 && (a.1 - b.1).abs() <= 0.001)
    }

    /// Whether all three curves are the sRGB transfer function within 1%
    /// of its value (and 0.0001 near black, where it's almost 0).
    pub fn has_srgb_curves(&self) -> bool {
        let Some(curves) = &self.curves else {
            return false;
        };
        curves.iter().all(|c| curves_match(c, &|x| srgb_decode(x)))
    }

    /// sRGB, Display P3 or BT.2020 with the sRGB transfer function, when the
    /// profile matches one (REQ-FMT-002).
    pub fn standard(&self) -> Option<Standard> {
        if self.colour_space != "RGB" || !self.has_srgb_curves() {
            return None;
        }
        [Standard::Srgb, Standard::DisplayP3, Standard::Bt2020]
            .into_iter()
            .find(|s| self.has_primaries(&s.primaries()))
    }

    /// Whether two profiles describe the same RGB encoding: the same
    /// colorants within 0.001 in xy and the same curves within 1%, as when
    /// libjxl turns a profile into a structured colour encoding and libvips
    /// makes a profile from it again.
    pub fn equivalent(&self, other: &Profile) -> bool {
        let (Some(a), Some(b)) = (self.colorant_xy(), other.colorant_xy()) else {
            return false;
        };
        let (Some(ca), Some(cb)) = (&self.curves, &other.curves) else {
            return false;
        };
        a.iter()
            .zip(&b)
            .all(|(p, q)| (p.0 - q.0).abs() <= 0.001 && (p.1 - q.1).abs() <= 0.001)
            && ca
                .iter()
                .zip(cb)
                .all(|(p, q)| curves_match(p, &|x| q.eval(x)))
    }

    /// Whether the colorants are Adobe RGB's (for naming only).
    pub fn is_adobe_rgb(&self) -> bool {
        self.has_primaries(&ADOBE_RGB)
    }

    /// Whether this is a PQ profile: by its `cicp` tag, or by libjxl's
    /// "…_PeQ" description (LV-5).
    pub fn is_pq(&self) -> bool {
        self.cicp.is_some_and(|c| c[1] == 16)
            || self
                .description
                .as_deref()
                .is_some_and(|d| d.ends_with("_PeQ"))
    }

    /// Whether this is an HLG profile: by its `cicp` tag, or by libjxl's
    /// "…_HLG" description.
    pub fn is_hlg(&self) -> bool {
        self.cicp.is_some_and(|c| c[1] == 18)
            || self
                .description
                .as_deref()
                .is_some_and(|d| d.ends_with("_HLG"))
    }
}

fn be16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn s15f16(b: &[u8], at: usize) -> Option<f64> {
    Some(be32(b, at)? as i32 as f64 / 65536.0)
}

fn sig(b: &[u8], at: usize) -> String {
    b.get(at..at + 4)
        .map(|s| String::from_utf8_lossy(s).trim_end().to_string())
        .unwrap_or_default()
}

/// Parses a profile; `None` when it isn't one.
pub fn parse(b: &[u8]) -> Option<Profile> {
    if b.len() < 132 || &b[36..40] != b"acsp" {
        return None;
    }
    let mut p = Profile {
        version: format!("{}.{}", b[8], b[9] >> 4),
        class: sig(b, 12),
        colour_space: sig(b, 16),
        ..Profile::default()
    };
    let count = be32(b, 128)? as usize;
    let mut xyz: [Option<Rgb>; 3] = [None; 3];
    let mut trc: [Option<Curve>; 3] = [None, None, None];
    for i in 0..count.min(200) {
        let entry = 132 + i * 12;
        let name = sig(b, entry);
        let offset = be32(b, entry + 4)? as usize;
        let size = be32(b, entry + 8)? as usize;
        let Some(data) = b.get(offset..offset.saturating_add(size)) else {
            continue;
        };
        match name.as_str() {
            "desc" => p.description = text_tag(data),
            "cicp" if data.len() >= 12 => {
                p.cicp = Some([data[8], data[9], data[10], data[11]]);
            }
            "rXYZ" | "gXYZ" | "bXYZ" if data.len() >= 20 && &data[0..4] == b"XYZ " => {
                let c = ["rXYZ", "gXYZ", "bXYZ"].iter().position(|n| *n == name)?;
                xyz[c] = Some([s15f16(data, 8)?, s15f16(data, 12)?, s15f16(data, 16)?]);
            }
            "chad" if data.len() >= 44 && &data[0..4] == b"sf32" => {
                let mut m = [[0.0; 3]; 3];
                for (k, v) in m.iter_mut().flatten().enumerate() {
                    *v = s15f16(data, 8 + 4 * k)?;
                }
                p.chad = Some(m);
            }
            "rTRC" | "gTRC" | "bTRC" | "kTRC" => {
                if let Some(curve) = curve_tag(data) {
                    if name == "kTRC" {
                        trc = [Some(curve.clone()), Some(curve.clone()), Some(curve)];
                    } else {
                        let c = ["rTRC", "gTRC", "bTRC"].iter().position(|n| *n == name)?;
                        trc[c] = Some(curve);
                    }
                }
            }
            _ => {}
        }
    }
    if let [Some(r), Some(g), Some(bl)] = xyz {
        p.colorants = Some([
            [r[0], g[0], bl[0]],
            [r[1], g[1], bl[1]],
            [r[2], g[2], bl[2]],
        ]);
    }
    if let [Some(r), Some(g), Some(bl)] = trc {
        p.curves = Some([r, g, bl]);
    }
    Some(p)
}

/// `desc` (ICC v2 textDescriptionType) or `mluc` (v4 multiLocalizedUnicodeType).
fn text_tag(data: &[u8]) -> Option<String> {
    match data.get(0..4)? {
        b"desc" => {
            let len = be32(data, 8)? as usize;
            let s = data.get(12..12 + len)?;
            Some(
                String::from_utf8_lossy(s)
                    .trim_end_matches('\0')
                    .to_string(),
            )
        }
        b"mluc" => {
            let len = be32(data, 20)? as usize;
            let off = be32(data, 24)? as usize;
            let s = data.get(off..off + len)?;
            let units: Vec<u16> = s
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_be_bytes(*c))
                .collect();
            Some(
                String::from_utf16_lossy(&units)
                    .trim_end_matches('\0')
                    .to_string(),
            )
        }
        _ => None,
    }
}

/// `curv` or `para`.
fn curve_tag(data: &[u8]) -> Option<Curve> {
    match data.get(0..4)? {
        b"curv" => {
            let n = be32(data, 8)? as usize;
            match n {
                0 => Some(Curve::Gamma(1.0)),
                1 => Some(Curve::Gamma(be16(data, 12)? as f64 / 256.0)),
                _ => {
                    let mut t = Vec::with_capacity(n);
                    for i in 0..n {
                        t.push(be16(data, 12 + 2 * i)? as f64 / 65535.0);
                    }
                    Some(Curve::Table(t))
                }
            }
        }
        b"para" => {
            let kind = be16(data, 8)?;
            let n = match kind {
                0 => 1,
                1 => 3,
                2 => 4,
                3 => 5,
                4 => 7,
                _ => return None,
            };
            let mut v = [0.0; 7];
            for (i, slot) in v.iter_mut().enumerate().take(n) {
                *slot = s15f16(data, 12 + 4 * i)?;
            }
            Some(Curve::Parametric(kind, v))
        }
        _ => None,
    }
}

// ---------------------------------------------------------------- writer

fn put32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_be_bytes());
}

fn fixed(v: f64) -> u32 {
    (v * 65536.0).round() as i32 as u32
}

fn xyz_tag(v: Rgb) -> Vec<u8> {
    let mut t = b"XYZ \0\0\0\0".to_vec();
    for c in v {
        put32(&mut t, fixed(c));
    }
    t
}

fn mluc_tag(text: &str) -> Vec<u8> {
    let units: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
    let mut t = b"mluc\0\0\0\0".to_vec();
    put32(&mut t, 1); // one record
    put32(&mut t, 12); // record size
    t.extend_from_slice(b"enUS");
    put32(&mut t, units.len() as u32);
    put32(&mut t, 28); // offset of the string
    t.extend_from_slice(&units);
    t
}

/// The sRGB transfer function as a `para` type 3 curve.
fn srgb_para_tag() -> Vec<u8> {
    let mut t = b"para\0\0\0\0".to_vec();
    t.extend_from_slice(&3u16.to_be_bytes());
    t.extend_from_slice(&[0, 0]);
    for v in [2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045] {
        put32(&mut t, fixed(v));
    }
    t
}

/// The core's own profile for a standard encoding: ICC v4.4, display class,
/// RGB to XYZ, matrix and curves, D50-adapted colorants with Bradford.
pub fn write(standard: Standard) -> Vec<u8> {
    let p = standard.primaries();
    let name = match standard {
        Standard::Srgb => "sRGB",
        Standard::DisplayP3 => "Display P3",
        Standard::Bt2020 => "BT.2020 (sRGB transfer function)",
    };
    let pcs = to_pcs(&p);
    let chad = super::bradford_xyz(super::xyz(p.white), ICC_D50_XYZ);
    let mut chad_tag = b"sf32\0\0\0\0".to_vec();
    for v in chad.iter().flatten() {
        put32(&mut chad_tag, fixed(*v));
    }
    let trc = srgb_para_tag();
    let column = |c: usize| [pcs[0][c], pcs[1][c], pcs[2][c]];
    // (signature, data); the three TRCs share one copy.
    let tags: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"desc", mluc_tag(name)),
        (b"cprt", mluc_tag("No copyright, use freely")),
        (b"wtpt", xyz_tag(ICC_D50_XYZ)),
        (b"chad", chad_tag),
        (b"rXYZ", xyz_tag(column(0))),
        (b"gXYZ", xyz_tag(column(1))),
        (b"bXYZ", xyz_tag(column(2))),
        (b"rTRC", trc),
    ];
    let shared: [&[u8; 4]; 2] = [b"gTRC", b"bTRC"];
    let count = tags.len() + shared.len();

    let mut data = Vec::new();
    let mut table = Vec::new();
    let mut offset = 128 + 4 + 12 * count;
    let mut trc_at = (0, 0);
    for (sig, bytes) in &tags {
        table.extend_from_slice(*sig);
        put32(&mut table, offset as u32);
        put32(&mut table, bytes.len() as u32);
        if *sig == b"rTRC" {
            trc_at = (offset, bytes.len());
        }
        data.extend_from_slice(bytes);
        offset += bytes.len();
        // Tags start on 4-byte boundaries.
        while !offset.is_multiple_of(4) {
            data.push(0);
            offset += 1;
        }
    }
    for sig in shared {
        table.extend_from_slice(sig);
        put32(&mut table, trc_at.0 as u32);
        put32(&mut table, trc_at.1 as u32);
    }

    let size = offset;
    let mut out = Vec::with_capacity(size);
    put32(&mut out, size as u32);
    out.extend_from_slice(b"\0\0\0\0"); // preferred CMM
    put32(&mut out, 0x0440_0000); // version 4.4
    out.extend_from_slice(b"mntrRGB XYZ ");
    // Date and time: 2026-12-15 00:00:00, fixed so that profiles are
    // byte-identical between runs.
    for v in [2026u16, 12, 15, 0, 0, 0] {
        out.extend_from_slice(&v.to_be_bytes());
    }
    out.extend_from_slice(b"acsp");
    out.extend_from_slice(&[0; 4]); // platform
    out.extend_from_slice(&[0; 4]); // flags
    out.extend_from_slice(&[0; 8]); // manufacturer, model
    out.extend_from_slice(&[0; 8]); // attributes
    put32(&mut out, 1); // rendering intent: relative colorimetric
    for c in ICC_D50_XYZ {
        put32(&mut out, fixed(c));
    }
    out.extend_from_slice(&[0; 4]); // creator
    out.extend_from_slice(&[0; 16]); // profile ID (may be zero)
    out.resize(128, 0);
    put32(&mut out, count as u32);
    out.extend_from_slice(&table);
    out.extend_from_slice(&data);
    debug_assert_eq!(out.len(), size);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_profiles_parse_back_as_their_standard() {
        for s in [Standard::Srgb, Standard::DisplayP3, Standard::Bt2020] {
            let bytes = write(s);
            let p = parse(&bytes).expect("parses");
            assert_eq!(p.version, "4.4");
            assert_eq!(p.colour_space, "RGB");
            assert_eq!(p.standard(), Some(s), "{s:?}");
            assert!(p.cicp.is_none());
            assert_eq!(bytes.len() % 4, 0);
        }
    }

    #[test]
    fn parametric_srgb_curve_is_srgb() {
        let c = curve_tag(&srgb_para_tag()).unwrap();
        for i in 0..=100 {
            let x = i as f64 / 100.0;
            assert!((c.eval(x) - srgb_decode(x)).abs() < 1e-4);
        }
    }

    #[test]
    fn gamma_curve_is_not_srgb() {
        let p = Profile {
            colour_space: "RGB".into(),
            colorants: Some(to_pcs(&BT709)),
            curves: Some([Curve::Gamma(2.2), Curve::Gamma(2.2), Curve::Gamma(2.2)]),
            ..Profile::default()
        };
        assert_eq!(p.standard(), None);
    }
}
