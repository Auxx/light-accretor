//! What each colour chunk claims, and where the claims differ.

use light_accretor::colour::{
    ADOBE_RGB, BT709, BT2020, DAVINCI_WG, DISPLAY_P3, PROPHOTO, Primaries,
};
use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub enum Tf {
    Srgb,
    Pq,
    Hlg,
    Linear,
    Bt709,
    Gamma(f64),
    Other(u8),
}

impl fmt::Display for Tf {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Tf::Srgb => write!(f, "sRGB"),
            Tf::Pq => write!(f, "PQ"),
            Tf::Hlg => write!(f, "HLG"),
            Tf::Linear => write!(f, "linear"),
            Tf::Bt709 => write!(f, "BT.709"),
            Tf::Gamma(g) => write!(f, "gamma {g:.3}"),
            Tf::Other(c) => write!(f, "transfer code {c}"),
        }
    }
}

impl Tf {
    /// Whether two claims can both be right (sRGB is gamma 2.2 for gAMA).
    fn agrees(&self, o: &Tf) -> bool {
        match (self, o) {
            (Tf::Gamma(a), Tf::Gamma(b)) => (a / b - 1.0).abs() < 0.03,
            (Tf::Gamma(g), Tf::Srgb) | (Tf::Srgb, Tf::Gamma(g)) => (2.1..=2.3).contains(g),
            (Tf::Gamma(g), Tf::Linear) | (Tf::Linear, Tf::Gamma(g)) => (g - 1.0).abs() < 0.03,
            (a, b) => a == b,
        }
    }
}

/// The primaries the spike can name, in the core's terms.
pub fn std_primaries() -> [Primaries; 6] {
    [BT709, DISPLAY_P3, BT2020, ADOBE_RGB, PROPHOTO, DAVINCI_WG]
}

pub fn cicp_primaries(c: i32) -> Option<&'static str> {
    Some(match c {
        1 => BT709.name,
        9 => BT2020.name,
        12 => DISPLAY_P3.name,
        _ => return None,
    })
}

pub fn cicp_tf(c: i32) -> Tf {
    match c {
        1 | 6 => Tf::Bt709,
        8 => Tf::Linear,
        13 => Tf::Srgb,
        16 => Tf::Pq,
        18 => Tf::Hlg,
        c => Tf::Other(c as u8),
    }
}

/// `9/16/0/1: BT.2020, PQ, RGB, full range` (ITU-T H.273).
pub fn cicp_names(c: [i32; 4]) -> String {
    let p = match c[0] {
        1 => "BT.709/sRGB",
        4 => "BT.470M",
        5 => "BT.601 625",
        6 => "BT.601 525",
        9 => "BT.2020",
        10 => "XYZ",
        11 => "DCI-P3",
        12 => "Display P3",
        22 => "EBU 3213",
        _ => "unknown primaries",
    };
    let t = match c[1] {
        4 => "gamma 2.2".into(),
        5 => "gamma 2.8".into(),
        14 | 15 => "BT.2020".to_string(),
        17 => "SMPTE 428".into(),
        t => cicp_tf(t).to_string(),
    };
    let m = match c[2] {
        0 => "RGB",
        1 => "BT.709 matrix",
        9 => "BT.2020 NCL matrix",
        14 => "ICtCp",
        _ => "unknown matrix",
    };
    let r = if c[3] == 1 {
        "full range"
    } else {
        "narrow range"
    };
    format!("{}/{}/{}/{}: {p}, {t}, {m}, {r}", c[0], c[1], c[2], c[3])
}

/// One chunk's claim about the primaries (by name; "custom" when none
/// matches, which is not compared) and the transfer function.
pub struct Claim {
    pub from: &'static str,
    pub primaries: Option<String>,
    pub tf: Option<Tf>,
}

/// The `Disagreements` section's lines.
pub fn disagreements(claims: &[Claim], has_cicp_chunk: bool) -> Vec<String> {
    let mut out = Vec::new();
    for (i, a) in claims.iter().enumerate() {
        for b in &claims[i + 1..] {
            if let (Some(p), Some(q)) = (&a.primaries, &b.primaries)
                && p != q
                && p != "custom"
                && q != "custom"
            {
                out.push(format!(
                    "primaries: {} says {p}, {} says {q}",
                    a.from, b.from
                ));
            }
            if let (Some(p), Some(q)) = (&a.tf, &b.tf)
                && !p.agrees(q)
            {
                out.push(format!(
                    "transfer function: {} says {p}, {} says {q}",
                    a.from, b.from
                ));
            }
        }
    }
    if !has_cicp_chunk {
        for c in claims {
            if let Some(t @ (Tf::Pq | Tf::Hlg)) = &c.tf {
                out.push(format!(
                    "no cICP chunk, but {} says {t} (non-compliant HDR PNG)",
                    c.from
                ));
            }
        }
    }
    if out.is_empty() {
        out.push("none".into());
    }
    out
}
