//! Describing an inflated ICC profile: what `colour::icc::parse` reports,
//! plus the tag table, which it doesn't.

use crate::claims::{Tf, cicp_names, std_primaries};
use light_accretor::colour::{self, icc::Curve, icc::Profile};

const PROBES: [f64; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];

/// The tag table: signature, type signature of its data, size.
fn tag_table(b: &[u8]) -> Vec<String> {
    let be32 = |at: usize| -> Option<usize> {
        Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize)
    };
    let text = |at: usize| -> String {
        b.get(at..at + 4)
            .map(|s| String::from_utf8_lossy(s).into_owned())
            .unwrap_or_else(|| "????".into())
    };
    let n = be32(128).unwrap_or(0).min(200);
    (0..n)
        .filter_map(|i| {
            let e = 132 + 12 * i;
            let (off, size) = (be32(e + 4)?, be32(e + 8)?);
            Some(format!("{}[{}, {} bytes]", text(e), text(off), size))
        })
        .collect()
}

/// Names a curve (sRGB, gamma, PQ, HLG) or samples it. Curves are compared
/// signal -> linear, normalised so that 1.0 is 10 000 nits for PQ and
/// scene-linear 1.0 for HLG, within 1 % (or 1e-5 absolute near black, about
/// one step of a 16-bit table). PQ and HLG tables may also be scaled down, as
/// Resolve's HLG one is: they are compared relative to their value at 1.0.
pub fn curve(c: &Curve) -> (String, Option<Tf>) {
    let near_scaled = |scale: f64, want: &dyn Fn(f64) -> f64| {
        (0..=1024).all(|i| {
            let x = i as f64 / 1024.0;
            let w = scale * want(x);
            (c.eval(x) - w).abs() <= 0.01 * w.max(1e-3)
        })
    };
    let near = |want: &dyn Fn(f64) -> f64| near_scaled(1.0, want);
    let kind = match c {
        Curve::Gamma(g) => format!("gamma {g:.4}"),
        Curve::Table(t) => format!("table of {} entries", t.len()),
        Curve::Parametric(k, p) => format!("parametric type {k}, params {p:?}"),
    };
    if near(&colour::srgb_decode) {
        return (format!("sRGB ({kind})"), Some(Tf::Srgb));
    }
    if near(&|x| colour::pq_decode(x) / 10000.0) {
        return (format!("PQ, 1.0 = 10000 nits ({kind})"), Some(Tf::Pq));
    }
    if near(&colour::hlg_inverse_oetf) {
        return (format!("HLG, scene-linear 0..1 ({kind})"), Some(Tf::Hlg));
    }
    let peak = c.eval(1.0);
    // Below this, a 16-bit table has too few steps to tell curves apart.
    if peak > 0.005 {
        if near_scaled(peak, &|x| colour::pq_decode(x) / 10000.0) {
            return (format!("PQ scaled by {peak:.5} ({kind})"), Some(Tf::Pq));
        }
        if near_scaled(peak, &colour::hlg_inverse_oetf) {
            return (
                format!("HLG, scene-linear scaled by {peak:.5} ({kind})"),
                Some(Tf::Hlg),
            );
        }
    }
    let g = c.eval(0.5).ln() / 0.5f64.ln();
    if g > 0.1 && near(&|x| x.powf(g)) {
        return (format!("gamma {g:.3} ({kind})"), Some(Tf::Gamma(g)));
    }
    let s = PROBES.map(|x| format!("{:.5}", c.eval(x)));
    (
        format!("{kind}, unnamed; at 0/.25/.5/.75/1: {}", s.join(" ")),
        None,
    )
}

/// The lines describing a profile, and what it claims (primaries, transfer).
pub fn describe(bytes: &[u8]) -> (Vec<String>, Option<Profile>, Option<String>, Option<Tf>) {
    let Some(p) = colour::icc::parse(bytes) else {
        return (
            vec!["profile: not parsed by colour::icc::parse".into()],
            None,
            None,
            None,
        );
    };
    let mut l = vec![format!(
        "profile {} bytes: ICC v{}, class {}, colour space {}, description {:?}",
        bytes.len(),
        p.version,
        p.class,
        p.colour_space,
        p.description.as_deref().unwrap_or("")
    )];
    let mut prim = None;
    if let Some(xy) = p.colorant_xy() {
        let m = std_primaries()
            .iter()
            .find(|s| p.has_primaries(s))
            .map(|s| s.name);
        let c = xy.map(|(x, y)| format!("({x:.4},{y:.4})"));
        l.push(format!(
            "primaries (D50-adapted) R{} G{} B{}: {}",
            c[0],
            c[1],
            c[2],
            m.map_or("no standard match".into(), |n| format!("match {n}"))
        ));
        prim = Some(m.map_or("custom".to_string(), String::from));
    } else {
        l.push("primaries: no rXYZ/gXYZ/bXYZ".into());
    }
    l.push(format!(
        "chad: {}",
        if p.chad.is_some() {
            "present"
        } else {
            "absent"
        }
    ));
    let mut tf = None;
    match &p.curves {
        Some(cs) => {
            let d = cs.clone().map(|c| curve(&c));
            if cs[0] == cs[1] && cs[1] == cs[2] {
                l.push(format!("curves (R=G=B): {}", d[0].0));
            } else {
                for (n, x) in ["R", "G", "B"].iter().zip(&d) {
                    l.push(format!("curve {n}: {}", x.0));
                }
            }
            if d[0].1 == d[1].1 && d[1].1 == d[2].1 {
                tf = d[0].1.clone();
            }
        }
        None => l.push("curves: no rTRC/gTRC/bTRC".into()),
    }
    match p.cicp {
        Some(c) => l.push(format!("cicp tag: {}", cicp_names(c.map(i32::from)))),
        None => l.push("no cicp tag".into()),
    }
    l.push(format!("tags: {}", tag_table(bytes).join(" ")));
    (l, Some(p), prim, tf)
}
