//! The core's own colour maths, written independently of libvips (from the
//! spike's `colour.rs`): primaries → matrices, chromatic adaptation, the
//! sRGB, PQ and HLG transfer functions (BT.2100), and ΔE ITP (BT.2124).
//!
//! Linear values are scRGB: BT.709 primaries, 1.0 = SDR white = 203 nits
//! (BT.2408, D-2.1), the same scale libvips uses for PQ and HLG (D-2.2).

pub mod icc;

pub type Mat = [[f64; 3]; 3];
pub type Rgb = [f64; 3];

pub const SDR_WHITE_NITS: f64 = 203.0;
/// The PQ peak (10000 nits) in units of SDR white.
pub const PQ_PEAK: f64 = 10000.0 / SDR_WHITE_NITS;
/// The display HLG is decoded for (D-2.2).
pub const HLG_PEAK_NITS: f64 = 1000.0;

/// A set of colour primaries and a white point, in CIE xy.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Primaries {
    pub name: &'static str,
    pub r: (f64, f64),
    pub g: (f64, f64),
    pub b: (f64, f64),
    pub white: (f64, f64),
}

pub const D65: (f64, f64) = (0.3127, 0.3290);
pub const D50: (f64, f64) = (0.3457, 0.3585);
/// The ICC profile connection space's illuminant (ICC.1:2022, 7.2.16).
pub const ICC_D50_XYZ: Rgb = [0.9642, 1.0, 0.8249];

pub const BT709: Primaries = Primaries {
    name: "sRGB",
    r: (0.64, 0.33),
    g: (0.30, 0.60),
    b: (0.15, 0.06),
    white: D65,
};
pub const DISPLAY_P3: Primaries = Primaries {
    name: "Display P3",
    r: (0.680, 0.320),
    g: (0.265, 0.690),
    b: (0.150, 0.060),
    white: D65,
};
pub const BT2020: Primaries = Primaries {
    name: "BT.2020",
    r: (0.708, 0.292),
    g: (0.170, 0.797),
    b: (0.131, 0.046),
    white: D65,
};
pub const ADOBE_RGB: Primaries = Primaries {
    name: "Adobe RGB",
    r: (0.64, 0.33),
    g: (0.21, 0.71),
    b: (0.15, 0.06),
    white: D65,
};
pub const PROPHOTO: Primaries = Primaries {
    name: "ProPhoto RGB",
    r: (0.7347, 0.2653),
    g: (0.1596, 0.8404),
    b: (0.0366, 0.0001),
    white: D50,
};
pub const DAVINCI_WG: Primaries = Primaries {
    name: "DaVinci Wide Gamut",
    r: (0.8, 0.313),
    g: (0.1682, 0.9877),
    b: (0.079, -0.1155),
    white: D65,
};

pub fn mul(m: &Mat, v: Rgb) -> Rgb {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

pub fn matmul(a: &Mat, b: &Mat) -> Mat {
    let mut m = [[0.0; 3]; 3];
    for (i, row) in m.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    m
}

pub fn inverse(m: &Mat) -> Mat {
    let [[a, b, c], [d, e, f], [g, h, i]] = *m;
    let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    [
        [
            (e * i - f * h) / det,
            (c * h - b * i) / det,
            (b * f - c * e) / det,
        ],
        [
            (f * g - d * i) / det,
            (a * i - c * g) / det,
            (c * d - a * f) / det,
        ],
        [
            (d * h - e * g) / det,
            (b * g - a * h) / det,
            (a * e - b * d) / det,
        ],
    ]
}

/// The XYZ of an xy chromaticity with Y = 1.
pub fn xyz(xy: (f64, f64)) -> Rgb {
    [xy.0 / xy.1, 1.0, (1.0 - xy.0 - xy.1) / xy.1]
}

/// The xy chromaticity of an XYZ colour.
pub fn xy(xyz: Rgb) -> (f64, f64) {
    let s = xyz[0] + xyz[1] + xyz[2];
    (xyz[0] / s, xyz[1] / s)
}

/// RGB → XYZ, in the primaries' own white.
pub fn to_xyz(p: &Primaries) -> Mat {
    let (r, g, b) = (xyz(p.r), xyz(p.g), xyz(p.b));
    let m = [[r[0], g[0], b[0]], [r[1], g[1], b[1]], [r[2], g[2], b[2]]];
    let s = mul(&inverse(&m), xyz(p.white));
    [
        [m[0][0] * s[0], m[0][1] * s[1], m[0][2] * s[2]],
        [m[1][0] * s[0], m[1][1] * s[1], m[1][2] * s[2]],
        [m[2][0] * s[0], m[2][1] * s[1], m[2][2] * s[2]],
    ]
}

/// Bradford chromatic adaptation between two whites given as XYZ.
pub fn bradford_xyz(from: Rgb, to: Rgb) -> Mat {
    const B: Mat = [
        [0.8951, 0.2664, -0.1614],
        [-0.7502, 1.7135, 0.0367],
        [0.0389, -0.0685, 1.0296],
    ];
    let s = mul(&B, from);
    let d = mul(&B, to);
    let scale = [
        [d[0] / s[0], 0.0, 0.0],
        [0.0, d[1] / s[1], 0.0],
        [0.0, 0.0, d[2] / s[2]],
    ];
    matmul(&inverse(&B), &matmul(&scale, &B))
}

/// Bradford chromatic adaptation from one white to another.
pub fn bradford(from: (f64, f64), to: (f64, f64)) -> Mat {
    bradford_xyz(xyz(from), xyz(to))
}

/// Linear RGB in `from` → linear RGB in `to`, adapting the white point.
pub fn convert(from: &Primaries, to: &Primaries) -> Mat {
    let mut m = to_xyz(from);
    if from.white != to.white {
        m = matmul(&bradford(from.white, to.white), &m);
    }
    matmul(&inverse(&to_xyz(to)), &m)
}

/// RGB → the ICC profile connection space (XYZ, D50 = [`ICC_D50_XYZ`]), as
/// an ICC profile's colorant tags hold it.
pub fn to_pcs(p: &Primaries) -> Mat {
    matmul(&bradford_xyz(xyz(p.white), ICC_D50_XYZ), &to_xyz(p))
}

/// Luminance coefficients (the Y row of RGB → XYZ).
pub fn luminance(p: &Primaries) -> Rgb {
    to_xyz(p)[1]
}

// ---------------------------------------------------------------- sRGB

/// The sRGB transfer function, signal → linear (IEC 61966-2-1).
pub fn srgb_decode(e: f64) -> f64 {
    let a = e.abs();
    let v = if a <= 0.04045 {
        a / 12.92
    } else {
        ((a + 0.055) / 1.055).powf(2.4)
    };
    v.copysign(e)
}

/// The sRGB transfer function, linear → signal.
pub fn srgb_encode(v: f64) -> f64 {
    let a = v.abs();
    let e = if a <= 0.0031308 {
        a * 12.92
    } else {
        1.055 * a.powf(1.0 / 2.4) - 0.055
    };
    e.copysign(v)
}

// ------------------------------------------------------------------ PQ

const M1: f64 = 2610.0 / 16384.0;
const M2: f64 = 2523.0 / 4096.0 * 128.0;
const C1: f64 = 3424.0 / 4096.0;
const C2: f64 = 2413.0 / 4096.0 * 32.0;
const C3: f64 = 2392.0 / 4096.0 * 32.0;

/// Absolute luminance (nits) → PQ signal (SMPTE ST 2084).
pub fn pq_encode(nits: f64) -> f64 {
    let y = (nits / 10000.0).clamp(0.0, 1.0).powf(M1);
    ((C1 + C2 * y) / (1.0 + C3 * y)).powf(M2)
}

/// PQ signal → absolute luminance (nits).
pub fn pq_decode(e: f64) -> f64 {
    let p = e.clamp(0.0, 1.0).powf(1.0 / M2);
    let num = (p - C1).max(0.0);
    let den = C2 - C3 * p;
    10000.0 * (num / den).powf(1.0 / M1)
}

// ------------------------------------------------------------------ HLG

const HLG_A: f64 = 0.17883277;
const HLG_B: f64 = 1.0 - 4.0 * HLG_A;
const HLG_C: f64 = 0.55991073; // 0.5 − a·ln(4a)

/// HLG inverse OETF: signal → scene-linear [0, 1] (BT.2100).
pub fn hlg_inverse_oetf(e: f64) -> f64 {
    let e = e.clamp(0.0, 1.0);
    if e <= 0.5 {
        e * e / 3.0
    } else {
        (((e - HLG_C) / HLG_A).exp() + HLG_B) / 12.0
    }
}

/// HLG OETF: scene-linear [0, 1] → signal.
pub fn hlg_oetf(v: f64) -> f64 {
    let v = v.clamp(0.0, 1.0);
    if v <= 1.0 / 12.0 {
        (3.0 * v).sqrt()
    } else {
        HLG_A * (12.0 * v - HLG_B).ln() + HLG_C
    }
}

/// HLG OOTF (BT.2100, Lw = 1000 nits, γ = 1.2): scene-linear [0, 1] →
/// display-linear in units of SDR white.
pub fn hlg_ootf(e: Rgb, lum: Rgb) -> Rgb {
    let y = lum[0] * e[0] + lum[1] * e[1] + lum[2] * e[2];
    if y <= 0.0 {
        return [0.0; 3];
    }
    let f = HLG_PEAK_NITS / SDR_WHITE_NITS * y.powf(0.2);
    [e[0] * f, e[1] * f, e[2] * f]
}

/// The inverse of [`hlg_ootf`].
pub fn hlg_inverse_ootf(d: Rgb, lum: Rgb) -> Rgb {
    let alpha = HLG_PEAK_NITS / SDR_WHITE_NITS;
    let yd = lum[0] * d[0] + lum[1] * d[1] + lum[2] * d[2];
    if yd <= 0.0 {
        return [0.0; 3];
    }
    let ys = (yd / alpha).powf(1.0 / 1.2);
    let f = ys / yd;
    [d[0] * f, d[1] * f, d[2] * f]
}

// ------------------------------------------------------------- ΔE ITP

/// BT.709 linear (1.0 = 203 nits) → ITP (ICtCp with T = 0.5·Ct, BT.2124).
/// `to2020` is `convert(&BT709, &BT2020)`.
pub fn itp(rgb709: Rgb, to2020: &Mat) -> Rgb {
    let c = mul(to2020, rgb709);
    let n = |v: f64| pq_encode(v.max(0.0) * SDR_WHITE_NITS);
    let l = n((1688.0 * c[0] + 2146.0 * c[1] + 262.0 * c[2]) / 4096.0);
    let m = n((683.0 * c[0] + 2951.0 * c[1] + 462.0 * c[2]) / 4096.0);
    let s = n((99.0 * c[0] + 309.0 * c[1] + 3688.0 * c[2]) / 4096.0);
    let i = 0.5 * l + 0.5 * m;
    let ct = (6610.0 * l - 13613.0 * m + 7003.0 * s) / 4096.0;
    let cp = (17933.0 * l - 17390.0 * m - 543.0 * s) / 4096.0;
    [i, 0.5 * ct, cp]
}

pub fn delta_e_itp(a: Rgb, b: Rgb) -> f64 {
    720.0 * ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bt709_to_bt2020_matches_bt2087() {
        // ITU-R BT.2087 gives BT.709 → BT.2020 as 0.6274 0.3293 0.0433 …
        let m = convert(&BT709, &BT2020);
        assert!((m[0][0] - 0.6274).abs() < 1e-3);
        assert!((m[0][1] - 0.3293).abs() < 1e-3);
        assert!((m[2][2] - 0.8956).abs() < 1e-3);
    }

    #[test]
    fn pq_203_nits_is_58_percent() {
        // BT.2408: 203 nits is 58% PQ.
        assert!((pq_encode(203.0) - 0.5807).abs() < 1e-3);
        assert!((pq_decode(pq_encode(1234.0)) - 1234.0).abs() < 1e-6);
    }

    #[test]
    fn hlg_round_trips() {
        let lum = luminance(&BT2020);
        let d = hlg_ootf([0.3, 0.5, 0.2], lum);
        let e = hlg_inverse_ootf(d, lum);
        assert!((e[0] - 0.3).abs() < 1e-9 && (e[1] - 0.5).abs() < 1e-9);
        for v in [0.0, 0.01, 0.08, 0.3, 1.0] {
            assert!((hlg_inverse_oetf(hlg_oetf(v)) - v).abs() < 1e-9);
        }
        // HLG's reference white (75% signal) is 203 nits on a 1000-nit display.
        let white = hlg_inverse_oetf(0.75);
        let y = hlg_ootf([white; 3], lum)[1];
        assert!((y - 1.0).abs() < 0.01, "{y}");
    }

    #[test]
    fn srgb_round_trips() {
        for v in [0.0, 0.002, 0.2, 0.5, 1.0, 2.0] {
            assert!((srgb_decode(srgb_encode(v)) - v).abs() < 1e-12);
        }
    }

    #[test]
    fn display_p3_pcs_matches_its_icc_profile() {
        // Apple's "Display P3" profile: rXYZ 0.5151 0.2412 -0.0011.
        let m = to_pcs(&DISPLAY_P3);
        assert!((m[0][0] - 0.5151).abs() < 2e-4, "{m:?}");
        assert!((m[1][0] - 0.2412).abs() < 2e-4);
        assert!((m[2][0] + 0.0011).abs() < 2e-4);
    }
}
