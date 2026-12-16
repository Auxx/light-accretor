//! Sizing (REQ-SIZE): the result's size worked out from the fit
//! (REQ-SIZE-002) and the crop anchor (REQ-SIZE-003) as pure functions, and
//! the resize itself in linear light with mitchell (REQ-SIZE-004), with
//! premultiplied alpha (REQ-SIZE-005).

use rs_vips::VipsImage;
use rs_vips::enums::Kernel;
use rs_vips::voption::{Setter, VOption};

use crate::Result;
use crate::settings::{Anchor, Fit};
use crate::source::Working;

/// How a source of a given upright size becomes a result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    /// The size after scaling.
    pub scaled: (u32, u32),
    /// The crop of the scaled image: x, y, width, height. `None` when
    /// nothing is cropped.
    pub crop: Option<(u32, u32, u32, u32)>,
}

impl Plan {
    /// The result's size.
    pub fn size(&self) -> (u32, u32) {
        match self.crop {
            Some((_, _, w, h)) => (w, h),
            None => self.scaled,
        }
    }
}

/// Rounds halves up, as REQ-SIZE-002 says, and never below 1.
fn round(v: f64) -> u32 {
    // A small tolerance absorbs floating-point error, so that 0.5 exactly
    // (as 562.4999999) still rounds up.
    ((v + 0.5 + 1e-9).floor() as u32).max(1)
}

/// The result's size and crop for an upright source of `w`×`h`
/// (REQ-SIZE-002, REQ-SIZE-003). Never enlarges.
pub fn plan(w: u32, h: u32, fit: Fit, anchor: Anchor) -> Plan {
    let (wf, hf) = (w as f64, h as f64);
    // The scale, and the side (if any) whose target it comes from, which
    // then gets exactly that length.
    let mut exact_w = None;
    let mut exact_h = None;
    let s = match fit {
        Fit::None => 1.0,
        Fit::Percent(p) => p as f64 / 100.0,
        Fit::LongEdge(n) => {
            let s = n as f64 / wf.max(hf);
            if s < 1.0 {
                if w >= h {
                    exact_w = Some(n);
                } else {
                    exact_h = Some(n);
                }
            }
            s.min(1.0)
        }
        Fit::Box { width, height } => {
            let sw = width.map(|bw| bw as f64 / wf).unwrap_or(f64::INFINITY);
            let sh = height.map(|bh| bh as f64 / hf).unwrap_or(f64::INFINITY);
            let s = sw.min(sh);
            if s < 1.0 {
                if sw <= sh {
                    exact_w = width;
                }
                if sh <= sw {
                    exact_h = height;
                }
            }
            s.min(1.0)
        }
        Fit::Fill { width, height } => {
            let (sw, sh) = (width as f64 / wf, height as f64 / hf);
            let s = sw.max(sh);
            if s < 1.0 {
                if sw >= sh {
                    exact_w = Some(width);
                }
                if sh >= sw {
                    exact_h = Some(height);
                }
            }
            s.min(1.0)
        }
    };
    let scaled = if s >= 1.0 {
        (w, h)
    } else {
        (
            exact_w.unwrap_or_else(|| round(wf * s)),
            exact_h.unwrap_or_else(|| round(hf * s)),
        )
    };
    let crop = match fit {
        Fit::Fill { width, height } => {
            let (sw, sh) = scaled;
            let (cw, ch) = (width.min(sw), height.min(sh));
            if (cw, ch) == (sw, sh) {
                None
            } else {
                let (ax, ay) = anchor.position();
                let offset = |extra: u32, a: u8| match a {
                    0 => 0,
                    1 => extra / 2,
                    _ => extra,
                };
                Some((offset(sw - cw, ax), offset(sh - ch, ay), cw, ch))
            }
        }
        _ => None,
    };
    Plan { scaled, crop }
}

/// Resizes and crops the working image as planned: `resize` with mitchell
/// and separate horizontal and vertical scales, `extract_area`, and
/// premultiplied alpha (D-2.4, REQ-SIZE-004, REQ-SIZE-005). At scale 1 the
/// pixels aren't resampled at all.
pub fn apply(working: &Working, plan: &Plan) -> Result<Working> {
    let (w, h) = (working.width() as u32, working.height() as u32);
    let mut rgb = working.rgb.copy()?;
    let mut alpha = match &working.alpha {
        Some(a) => Some(a.copy()?),
        None => None,
    };
    if plan.scaled != (w, h) {
        let hscale = plan.scaled.0 as f64 / w as f64;
        let vscale = plan.scaled.1 as f64 / h as f64;
        (rgb, alpha) = resize(&rgb, alpha.as_ref(), hscale, vscale)?;
        // libvips rounds the size itself; make sure it's the planned one.
        if (rgb.get_width() as u32, rgb.get_height() as u32) != plan.scaled {
            let (pw, ph) = (plan.scaled.0 as i32, plan.scaled.1 as i32);
            let fix = |img: &VipsImage| -> Result<VipsImage> {
                let (iw, ih) = (img.get_width(), img.get_height());
                let ext = img.embed_with_opts(
                    0,
                    0,
                    iw.max(pw),
                    ih.max(ph),
                    VOption::new().set("extend", rs_vips::enums::Extend::Copy as i32),
                )?;
                Ok(ext.extract_area(0, 0, pw, ph)?)
            };
            rgb = fix(&rgb)?;
            alpha = match alpha {
                Some(a) => Some(fix(&a)?),
                None => None,
            };
        }
    }
    if let Some((x, y, cw, ch)) = plan.crop {
        let crop = |img: &VipsImage| -> Result<VipsImage> {
            Ok(img.extract_area(x as i32, y as i32, cw as i32, ch as i32)?)
        };
        rgb = crop(&rgb)?;
        alpha = match alpha {
            Some(a) => Some(crop(&a)?),
            None => None,
        };
    }
    Ok(Working { rgb, alpha })
}

/// `resize` with mitchell; with alpha, premultiplied in linear light.
pub fn resize(
    rgb: &VipsImage,
    alpha: Option<&VipsImage>,
    hscale: f64,
    vscale: f64,
) -> Result<(VipsImage, Option<VipsImage>)> {
    let opts = || {
        VOption::new()
            .set("kernel", Kernel::Mitchell as i32)
            .set("vscale", vscale)
    };
    match alpha {
        None => Ok((rgb.resize_with_opts(hscale, opts())?, None)),
        Some(a) => {
            let joined = VipsImage::bandjoin(&[rgb.copy()?, a.copy()?])?;
            let pre = joined.premultiply_with_opts(VOption::new().set("max_alpha", 1.0))?;
            let small = pre.resize_with_opts(hscale, opts())?;
            let un = small.unpremultiply_with_opts(VOption::new().set("max_alpha", 1.0))?;
            let rgb = un.extract_band_with_opts(0, VOption::new().set("n", 3))?;
            let alpha = un.extract_band(3)?;
            Ok((rgb, Some(alpha)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_halves_up() {
        assert_eq!(round(562.5), 563);
        assert_eq!(round(562.4999999999), 563);
        assert_eq!(round(0.2), 1);
    }

    #[test]
    fn fill_anchors() {
        let fill = Fit::Fill {
            width: 500,
            height: 500,
        };
        let p = plan(2000, 1000, fill, Anchor::Left);
        assert_eq!(p.scaled, (1000, 500));
        assert_eq!(p.crop, Some((0, 0, 500, 500)));
        assert_eq!(
            plan(2000, 1000, fill, Anchor::Centre).crop,
            Some((250, 0, 500, 500))
        );
        assert_eq!(
            plan(2000, 1000, fill, Anchor::Right).crop,
            Some((500, 0, 500, 500))
        );
        assert_eq!(plan(1000, 300, fill, Anchor::Centre).size(), (500, 300));
        assert_eq!(plan(300, 200, fill, Anchor::Centre).size(), (300, 200));
    }
}
