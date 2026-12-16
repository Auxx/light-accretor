//! An output and its settings: format, colour primaries, encoding settings
//! (REQ-FMT-005 to 008), fit (REQ-SIZE-001, 003), HDR handling
//! (REQ-HDR-001, 003) and metadata (REQ-META-001, 006), with their
//! defaults, ranges and errors.
//!
//! The CLI's keys (REQ-CLI-002) are parsed here too, by
//! [`Output::from_pairs`], so that a settings file, `--set` and the core's
//! own validation give the same errors.

use std::fmt;

use crate::{Error, Result};

/// One of the five supported formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    Png,
    Jpeg,
    JpegXl,
    Avif,
    Webp,
}

impl Format {
    pub const ALL: [Format; 5] = [
        Format::Png,
        Format::Jpeg,
        Format::JpegXl,
        Format::Avif,
        Format::Webp,
    ];

    /// The result's extension (REQ-FMT-005).
    pub fn extension(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Jpeg => "jpg",
            Format::JpegXl => "jxl",
            Format::Avif => "avif",
            Format::Webp => "webp",
        }
    }

    /// The CLI's name for it (REQ-CLI-002).
    pub fn key(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Jpeg => "jpeg",
            Format::JpegXl => "jxl",
            Format::Avif => "avif",
            Format::Webp => "webp",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Format::Png => "PNG",
            Format::Jpeg => "JPEG",
            Format::JpegXl => "JPEG XL",
            Format::Avif => "AVIF",
            Format::Webp => "WebP",
        }
    }

    /// Whether the format has a lossy mode with a quality (REQ-FMT-008).
    pub fn has_quality(self) -> bool {
        self != Format::Png
    }

    /// Whether the format has a lossless setting (REQ-FMT-008).
    pub fn has_lossless(self) -> bool {
        matches!(self, Format::Avif | Format::JpegXl | Format::Webp)
    }

    pub fn default_quality(self) -> u8 {
        match self {
            Format::Avif => 60,
            _ => 90,
        }
    }

    /// The encoder's effort scale and default (REQ-FMT-008); `None` for
    /// JPEG, which has none.
    pub fn effort_range(self) -> Option<(u8, u8, u8)> {
        match self {
            Format::Avif => Some((0, 9, 4)),
            Format::JpegXl => Some((1, 9, 7)),
            Format::Webp => Some((0, 6, 4)),
            Format::Png => Some((0, 9, 6)),
            Format::Jpeg => None,
        }
    }

    /// The bit depths an output of this format can ask for, SDR or HDR.
    pub fn bit_depths(self) -> &'static [u8] {
        match self {
            Format::Png | Format::JpegXl => &[8, 16],
            Format::Avif => &[8, 10, 12],
            Format::Jpeg | Format::Webp => &[8],
        }
    }

    /// The HDR handling choices of REQ-HDR-001 and the default.
    pub fn hdr_choices(self) -> (&'static [HdrHandling], HdrHandling) {
        use HdrHandling::*;
        match self {
            Format::Png | Format::Avif | Format::JpegXl => (&[Hlg, Pq, Sdr], Hlg),
            Format::Jpeg => (&[GainMap, Sdr], GainMap),
            Format::Webp => (&[Sdr], Sdr),
        }
    }

    /// The largest side the format allows, if it has a limit below the
    /// core's own (REQ-FMT-005).
    pub fn size_limit(self) -> Option<i32> {
        match self {
            Format::Webp => Some(16383),
            Format::Jpeg => Some(65500),
            Format::Avif => Some(65536),
            Format::Png | Format::JpegXl => None,
        }
    }

    fn parse(s: &str) -> Option<Format> {
        Format::ALL.into_iter().find(|f| f.key() == s)
    }
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The colour primaries setting (REQ-FMT-006).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrimariesSetting {
    Keep,
    Srgb,
    DisplayP3,
    Bt2020,
}

/// The bit depth setting (REQ-FMT-008).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BitDepth {
    Auto,
    Bits(u8),
}

/// The fit (REQ-SIZE-001).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    None,
    Box {
        width: Option<u32>,
        height: Option<u32>,
    },
    LongEdge(u32),
    Percent(u32),
    Fill {
        width: u32,
        height: u32,
    },
}

/// Where a fill crops (REQ-SIZE-003).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    Centre,
    TopLeft,
    Top,
    TopRight,
    Left,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl Anchor {
    pub const ALL: [(&'static str, Anchor); 9] = [
        ("centre", Anchor::Centre),
        ("top-left", Anchor::TopLeft),
        ("top", Anchor::Top),
        ("top-right", Anchor::TopRight),
        ("left", Anchor::Left),
        ("right", Anchor::Right),
        ("bottom-left", Anchor::BottomLeft),
        ("bottom", Anchor::Bottom),
        ("bottom-right", Anchor::BottomRight),
    ];

    /// Horizontal and vertical position: 0 start, 1 middle, 2 end.
    pub fn position(self) -> (u8, u8) {
        match self {
            Anchor::TopLeft => (0, 0),
            Anchor::Top => (1, 0),
            Anchor::TopRight => (2, 0),
            Anchor::Left => (0, 1),
            Anchor::Centre => (1, 1),
            Anchor::Right => (2, 1),
            Anchor::BottomLeft => (0, 2),
            Anchor::Bottom => (1, 2),
            Anchor::BottomRight => (2, 2),
        }
    }
}

/// HDR handling (REQ-HDR-001).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HdrHandling {
    Hlg,
    Pq,
    GainMap,
    Sdr,
}

impl HdrHandling {
    pub fn key(self) -> &'static str {
        match self {
            HdrHandling::Hlg => "hlg",
            HdrHandling::Pq => "pq",
            HdrHandling::GainMap => "gain-map",
            HdrHandling::Sdr => "sdr",
        }
    }
}

/// The metadata presets (REQ-META-001).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metadata {
    KeepAll,
    KeepAllButGps,
    RemoveAll,
}

/// One output of a profile: everything that decides one kind of result.
#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    /// Part of the result's file name.
    pub name: String,
    pub format: Format,
    pub primaries: PrimariesSetting,
    /// Whether an SDR result with sRGB primaries in PNG, JPEG or WebP
    /// carries its ICC profile (REQ-FMT-005).
    pub srgb_profile: bool,
    /// The background for flattening transparency in JPEG results
    /// (REQ-FMT-007), an sRGB colour.
    pub background: [u8; 3],
    /// 1–100; `None` for the format's default.
    pub quality: Option<u8>,
    pub lossless: bool,
    pub bit_depth: BitDepth,
    /// The encoder's own scale; `None` for the format's default.
    pub effort: Option<u8>,
    pub fit: Fit,
    pub anchor: Anchor,
    /// `None` for the format's default (REQ-HDR-001).
    pub hdr: Option<HdrHandling>,
    /// The tone curve's knee, × SDR white (REQ-HDR-003; part 2).
    pub knee: f64,
    /// REQ-META-001 (part 3; until then results carry only their colour
    /// metadata).
    pub metadata: Metadata,
    /// REQ-META-006 (part 3); `None` keeps the source's.
    pub dpi: Option<u32>,
}

impl Output {
    /// An output with every setting at its default.
    pub fn new(name: &str, format: Format) -> Output {
        Output {
            name: name.to_string(),
            format,
            primaries: PrimariesSetting::Keep,
            srgb_profile: true,
            background: [255, 255, 255],
            quality: None,
            lossless: false,
            bit_depth: BitDepth::Auto,
            effort: None,
            fit: Fit::None,
            anchor: Anchor::Centre,
            hdr: None,
            knee: 0.75,
            metadata: Metadata::KeepAllButGps,
            dpi: None,
        }
    }

    pub fn quality(&self) -> u8 {
        self.quality
            .unwrap_or_else(|| self.format.default_quality())
    }

    /// The effort for the format (0 for JPEG, which has none).
    pub fn effort(&self) -> u8 {
        match self.format.effort_range() {
            Some((_, _, default)) => self.effort.unwrap_or(default),
            None => 0,
        }
    }

    /// Whether the result is lossless: PNG always, JPEG never.
    pub fn is_lossless(&self) -> bool {
        match self.format {
            Format::Png => true,
            Format::Jpeg => false,
            _ => self.lossless,
        }
    }

    pub fn hdr_handling(&self) -> HdrHandling {
        self.hdr.unwrap_or(self.format.hdr_choices().1)
    }

    /// Checks every range and combination that doesn't depend on the
    /// source (REQ-FMT-008, REQ-SIZE-001, REQ-HDR-001, REQ-HDR-003,
    /// REQ-META-006).
    pub fn validate(&self) -> Result<()> {
        let err = |key: &str, msg: String| Err(Error::setting(&self.name, key, msg));
        if let Some(q) = self.quality
            && !(1..=100).contains(&q)
        {
            return err("quality", format!("{q} is outside 1–100"));
        }
        if let (Some(e), Some((lo, hi, _))) = (self.effort, self.format.effort_range())
            && !(lo..=hi).contains(&e)
        {
            return err(
                "effort",
                format!("{e} is outside {lo}–{hi} for {}", self.format),
            );
        }
        if let BitDepth::Bits(b) = self.bit_depth
            && !self.format.bit_depths().contains(&b)
        {
            return err(
                "bit-depth",
                format!(
                    "{b} isn't available for {}; it allows {}",
                    self.format,
                    list(self.format.bit_depths())
                ),
            );
        }
        let length = |key: &str, v: u32| {
            if (1..=65535).contains(&v) {
                Ok(())
            } else {
                Err(Error::setting(
                    &self.name,
                    key,
                    format!("{v} is outside 1–65535"),
                ))
            }
        };
        match self.fit {
            Fit::None => {}
            Fit::Box { width, height } => {
                if width.is_none() && height.is_none() {
                    return err("width", "a box needs a width, a height or both".into());
                }
                if let Some(w) = width {
                    length("width", w)?;
                }
                if let Some(h) = height {
                    length("height", h)?;
                }
            }
            Fit::LongEdge(n) => length("long-edge", n)?,
            Fit::Percent(p) => {
                if !(1..=100).contains(&p) {
                    return err("percent", format!("{p} is outside 1–100"));
                }
            }
            Fit::Fill { width, height } => {
                length("width", width)?;
                length("height", height)?;
            }
        }
        if let Some(h) = self.hdr {
            let (choices, _) = self.format.hdr_choices();
            if !choices.contains(&h) {
                return err(
                    "hdr",
                    format!(
                        "{} isn't available for {}; it allows {}",
                        h.key(),
                        self.format,
                        choices
                            .iter()
                            .map(|c| c.key())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                );
            }
        }
        let steps = (self.knee / 0.05).round();
        if !(0.25 - 1e-9..=0.95 + 1e-9).contains(&self.knee)
            || (self.knee - steps * 0.05).abs() > 1e-9
        {
            return err(
                "knee",
                format!(
                    "{} is outside 0.25–0.95 or not a multiple of 0.05",
                    self.knee
                ),
            );
        }
        if let Some(d) = self.dpi
            && !(1..=9999).contains(&d)
        {
            return err("dpi", format!("{d} is outside 1–9999"));
        }
        Ok(())
    }

    /// Builds an output from the CLI's keys and values (REQ-CLI-002), in
    /// order; later values win. `name` is used when the pairs give none.
    pub fn from_pairs(name: &str, pairs: &[(String, String)]) -> Result<Output> {
        let name = pairs
            .iter()
            .rev()
            .find(|(k, _)| k == "name")
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| name.to_string());
        let err = |key: &str, msg: String| Error::setting(&name, key, msg);
        let format = match pairs.iter().rev().find(|(k, _)| k == "format") {
            Some((_, v)) => Format::parse(v).ok_or_else(|| {
                err(
                    "format",
                    format!("{v:?} isn't one of png, jpeg, jxl, avif, webp"),
                )
            })?,
            None => {
                return Err(err(
                    "format",
                    "missing; one of png, jpeg, jxl, avif, webp".into(),
                ));
            }
        };
        let mut o = Output::new(&name, format);
        let mut fit: Option<String> = None;
        let (mut width, mut height, mut long_edge, mut percent) = (None, None, None, None);

        let int = |key: &str, v: &str| -> Result<u32> {
            v.parse::<u32>()
                .map_err(|_| err(key, format!("{v:?} isn't a whole number")))
        };
        let boolean = |key: &str, v: &str| -> Result<bool> {
            match v {
                "true" => Ok(true),
                "false" => Ok(false),
                _ => Err(err(key, format!("{v:?} isn't true or false"))),
            }
        };
        let small = |key: &str, v: &str| -> Result<u8> {
            let n = int(key, v)?;
            u8::try_from(n).map_err(|_| err(key, format!("{n} is out of range")))
        };

        for (key, v) in pairs {
            let v = v.as_str();
            match key.as_str() {
                "name" | "format" => {}
                "primaries" => {
                    o.primaries = match v {
                        "keep" => PrimariesSetting::Keep,
                        "srgb" => PrimariesSetting::Srgb,
                        "display-p3" => PrimariesSetting::DisplayP3,
                        "bt2020" => PrimariesSetting::Bt2020,
                        _ => {
                            return Err(err(
                                key,
                                format!("{v:?} isn't one of keep, srgb, display-p3, bt2020"),
                            ));
                        }
                    }
                }
                "srgb-profile" => o.srgb_profile = boolean(key, v)?,
                "background" => {
                    o.background = parse_colour(v)
                        .ok_or_else(|| err(key, format!("{v:?} isn't a colour like #ffffff")))?
                }
                "quality" => {
                    o.quality =
                        Some(small(key, v).map_err(|_| err(key, format!("{v} is outside 1–100")))?)
                }
                "lossless" => o.lossless = boolean(key, v)?,
                "bit-depth" => {
                    o.bit_depth = match v {
                        "auto" => BitDepth::Auto,
                        _ => BitDepth::Bits(small(key, v)?),
                    }
                }
                "effort" => o.effort = Some(small(key, v)?),
                "fit" => fit = Some(v.to_string()),
                "width" => width = Some(int(key, v)?),
                "height" => height = Some(int(key, v)?),
                "long-edge" => long_edge = Some(int(key, v)?),
                "percent" => percent = Some(int(key, v)?),
                "anchor" => {
                    o.anchor = Anchor::ALL
                        .iter()
                        .find(|(k, _)| *k == v)
                        .map(|(_, a)| *a)
                        .ok_or_else(|| {
                            err(
                                key,
                                format!(
                                    "{v:?} isn't one of {}",
                                    Anchor::ALL.map(|(k, _)| k).join(", ")
                                ),
                            )
                        })?
                }
                "metadata" => {
                    o.metadata = match v {
                        "keep-all" => Metadata::KeepAll,
                        "keep-all-but-gps" => Metadata::KeepAllButGps,
                        "remove-all" => Metadata::RemoveAll,
                        _ => {
                            return Err(err(
                                key,
                                format!(
                                    "{v:?} isn't one of keep-all, keep-all-but-gps, remove-all"
                                ),
                            ));
                        }
                    }
                }
                "dpi" => o.dpi = Some(int(key, v)?),
                "hdr" => {
                    o.hdr = Some(match v {
                        "hlg" => HdrHandling::Hlg,
                        "pq" => HdrHandling::Pq,
                        "gain-map" => HdrHandling::GainMap,
                        "sdr" => HdrHandling::Sdr,
                        _ => {
                            return Err(err(
                                key,
                                format!("{v:?} isn't one of hlg, pq, gain-map, sdr"),
                            ));
                        }
                    })
                }
                "knee" => {
                    o.knee = v
                        .parse::<f64>()
                        .map_err(|_| err(key, format!("{v:?} isn't a number")))?
                }
                _ => return Err(err(key, "unknown setting".into())),
            }
        }

        let need = |key: &str, v: Option<u32>, fit: &str| {
            v.ok_or_else(|| err(key, format!("missing; fit {fit} needs it")))
        };
        o.fit = match fit.as_deref() {
            None | Some("none") => Fit::None,
            Some("box") => Fit::Box { width, height },
            Some("long-edge") => Fit::LongEdge(need("long-edge", long_edge, "long-edge")?),
            Some("percent") => Fit::Percent(need("percent", percent, "percent")?),
            Some("fill") => Fit::Fill {
                width: need("width", width, "fill")?,
                height: need("height", height, "fill")?,
            },
            Some(v) => {
                return Err(err(
                    "fit",
                    format!("{v:?} isn't one of none, box, long-edge, percent, fill"),
                ));
            }
        };
        o.validate()?;
        Ok(o)
    }
}

/// The outputs of a settings file (TOML, one `[[output]]` table per
/// output) and `--set` options, which apply to every output and win over
/// the file (REQ-CLI-002). Without a file, the options describe one output
/// named `out`.
pub fn parse_outputs(file: Option<&str>, set: &[(String, String)]) -> Result<Vec<Output>> {
    let err = |message: String| Error::setting("settings file", "-", message);
    let mut tables: Vec<(String, Vec<(String, String)>)> = Vec::new();
    match file {
        Some(text) => {
            let doc: toml::Table = toml::from_str(text).map_err(|e| err(e.to_string()))?;
            if let Some(key) = doc.keys().find(|k| *k != "output") {
                return Err(err(format!(
                    "unknown table or key {key:?}; expected [[output]]"
                )));
            }
            let Some(toml::Value::Array(list)) = doc.get("output") else {
                return Err(err("no [[output]] tables".into()));
            };
            for (i, item) in list.iter().enumerate() {
                let table = item
                    .as_table()
                    .ok_or_else(|| err(format!("output {} isn't a table", i + 1)))?;
                let mut pairs = Vec::new();
                for (k, v) in table {
                    let v = match v {
                        toml::Value::String(s) => s.clone(),
                        toml::Value::Integer(n) => n.to_string(),
                        toml::Value::Float(f) => f.to_string(),
                        toml::Value::Boolean(b) => b.to_string(),
                        other => return Err(err(format!("{k} = {other}: not a plain value"))),
                    };
                    pairs.push((k.clone(), v));
                }
                let name = pairs
                    .iter()
                    .find(|(k, _)| k == "name")
                    .map(|(_, v)| v.clone())
                    .unwrap_or_else(|| format!("output{}", i + 1));
                tables.push((name, pairs));
            }
        }
        None => tables.push(("out".into(), Vec::new())),
    }
    let mut outputs = Vec::new();
    for (name, mut pairs) in tables {
        pairs.extend(set.iter().cloned());
        outputs.push(Output::from_pairs(&name, &pairs)?);
    }
    Ok(outputs)
}

fn list(depths: &[u8]) -> String {
    depths
        .iter()
        .map(|d| d.to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

/// `#rrggbb` → RGB.
pub fn parse_colour(s: &str) -> Option<[u8; 3]> {
    let hex = s.strip_prefix('#')?;
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn defaults() {
        let o = Output::from_pairs("out", &pairs(&[("format", "avif")])).unwrap();
        assert_eq!(o, Output::new("out", Format::Avif));
        assert_eq!(o.quality(), 60);
        assert_eq!(o.effort(), 4);
        assert_eq!(o.hdr_handling(), HdrHandling::Hlg);
    }

    #[test]
    fn errors_name_the_output_and_the_key() {
        let e = Output::from_pairs("thumb", &pairs(&[("format", "png"), ("qualty", "5")]))
            .unwrap_err()
            .to_string();
        assert!(e.contains("\"thumb\"") && e.contains("qualty"), "{e}");
        let e = Output::from_pairs("t", &pairs(&[("format", "jxl"), ("effort", "10")]))
            .unwrap_err()
            .to_string();
        assert!(e.contains("effort") && e.contains("1–9"), "{e}");
        let e = Output::from_pairs(
            "t",
            &pairs(&[("format", "png"), ("fit", "fill"), ("width", "5")]),
        )
        .unwrap_err()
        .to_string();
        assert!(e.contains("height"), "{e}");
    }

    #[test]
    fn colours() {
        assert_eq!(parse_colour("#ff0080"), Some([255, 0, 128]));
        assert_eq!(parse_colour("ff0080"), None);
        assert_eq!(parse_colour("#ff00"), None);
    }
}
