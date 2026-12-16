//! The conversion checks: references, expected images, ΔE ITP statistics,
//! classes and limits, tag readers, and the test profile that the CLI's
//! `check` runs and writes up as `report.md` and `index.html` (REQ-CLI-005).
//! The automated tests use the same code (AC-REL-001.4).

pub mod compare;
pub mod refs;
mod report;
pub mod tags;
pub mod tonemap;

use std::path::{Path, PathBuf};

use rs_vips::enums::BandFormat;

use crate::colour::icc::Standard;
use crate::encode::{Resolved, Target};
use crate::hdr::peak::{self, PeakOrigin};
use crate::process;
use crate::settings::{Anchor, BitDepth, Fit, Format, HdrHandling, Output, PrimariesSetting};
use crate::sizing;
use crate::source::{ColourPrimaries, Encoding, Kept, Source, Step, Transfer, Working};
use crate::vips;
use crate::{Error, Result};

pub use compare::{Class, Clip, Stats};
pub use refs::Reference;
pub use tags::Tags;

// ---------------------------------------------------------------- describing

/// A standard encoding's name.
pub fn standard_name(s: Standard) -> String {
    match s {
        Standard::Srgb => "sRGB",
        Standard::DisplayP3 => "Display P3",
        Standard::Bt2020 => "BT.2020",
    }
    .into()
}

/// A file size for people.
pub fn file_size(bytes: u64) -> String {
    if bytes >= 1 << 20 {
        format!("{:.1} MB", bytes as f64 / (1 << 20) as f64)
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} bytes")
    }
}

/// What the core recognises in a source, one line per item (REQ-CLI-004).
pub fn describe(source: &Source) -> Vec<String> {
    let img = &source.image;
    let e = &source.encoding;
    let format = match source.loader.as_str() {
        "pngload" => "PNG",
        "jpegload" => "JPEG",
        "uhdrload" => "gain map JPEG",
        "jxlload" => "JPEG XL",
        "webpload" => "WebP",
        "heifload" => "AVIF",
        other => other,
    };
    let bands = img.get_bands();
    let alpha = match (bands, img.get_interpretation()) {
        (5, _) => true,
        (4, Ok(rs_vips::enums::Interpretation::Cmyk)) => false,
        (2 | 4, _) => true,
        _ => false,
    };
    let (uw, uh) = source.upright_size();
    let mut lines = vec![
        format!("format: {format} ({})", source.loader),
        format!(
            "size: {}×{} (upright {uw}×{uh}), {bands} bands, {} bit, {}",
            img.get_width(),
            img.get_height(),
            e.bits,
            if alpha { "alpha" } else { "no alpha" }
        ),
        format!(
            "{}: transfer function {}, colour primaries {}, from {}{}",
            if e.is_hdr() { "HDR" } else { "SDR" },
            e.transfer,
            e.primaries,
            e.step,
            if e.gain_map {
                " and the gain map (step 4)"
            } else {
                ""
            }
        ),
    ];
    if let Some(p) = &e.profile {
        lines.push(format!(
            "ICC profile: \"{}\" (v{}, {}){}{}",
            p.description.as_deref().unwrap_or("?"),
            p.version,
            p.colour_space,
            p.cicp
                .map(|c| format!(", cicp tag {}/{}/{}/{}", c[0], c[1], c[2], c[3]))
                .unwrap_or_default(),
            match e.standard {
                Some(s) => format!(", a standard {} profile", standard_name(s)),
                None => String::new(),
            }
        ));
    }
    if let (Some(max), Some(avg)) = (
        vips::int(img, "clli-max-content-light-level"),
        vips::int(img, "clli-max-frame-average-light-level"),
    ) {
        lines.push(format!(
            "content light level: MaxCLL {max} nits, MaxFALL {avg} nits"
        ));
    }
    if e.is_hdr() && !e.gain_map {
        lines.push(peak_line(source));
    }
    if e.gain_map {
        let headroom = vips::double(img, "gainmap-hdr-capacity-max");
        let gm = img.get_gainmap().map(|g| {
            format!(
                "{}×{}, {} bands",
                g.get_width(),
                g.get_height(),
                g.get_bands()
            )
        });
        lines.push(format!(
            "gain map: {}, headroom {}",
            gm.unwrap_or_else(|| "?".into()),
            headroom
                .map(|h| format!("{h:.2}×"))
                .unwrap_or_else(|| "?".into())
        ));
    }
    lines.push(format!("orientation: {}", source.orientation()));
    let dpi = img.get_xres() * 25.4;
    lines.push(format!("DPI: {dpi:.0} (as libvips reads it)"));
    let fields = vips::fields(img);
    let has = |prefix: &str| fields.iter().any(|f| f.starts_with(prefix));
    let gps = fields.iter().any(|f| f.starts_with("exif-ifd3-"));
    let mut kinds = Vec::new();
    for (name, present) in [
        ("EXIF", has("exif-data")),
        ("GPS", gps),
        ("XMP", has("xmp-data")),
        ("IPTC", has("iptc-data")),
        ("ICC", has("icc-profile-data")),
    ] {
        if present {
            kinds.push(name);
        }
    }
    if source.loader == "pngload"
        && let Ok(t) = tags::read(&source.path, Format::Png)
    {
        if t.cicp.is_some() {
            kinds.push("cICP");
        }
        if t.icc.is_some() {
            kinds.push("iCCP");
        }
    }
    lines.push(format!(
        "metadata: {}",
        if kinds.is_empty() {
            "none".into()
        } else {
            kinds.join(", ")
        }
    ));
    lines
}

/// The peak brightness of an HDR source and where it came from (REQ-CLI-004,
/// D-2.5). Only a source that says nothing about it is decoded.
fn peak_line(source: &Source) -> String {
    // Decoded only when the file doesn't state its peak.
    let found = peak::from_file(source).and_then(|p| match p {
        Some(p) => Ok(p),
        None => source.decode().and_then(|w| peak::measure(&w)),
    });
    match found {
        Ok(p) => format!(
            "peak brightness: {:.0} nits ({:.2}× SDR white), from {}",
            p.nits(),
            p.value,
            match p.origin {
                PeakOrigin::ContentLightLevel => "the content light level",
                PeakOrigin::IntensityTarget => "the JPEG XL intensity target",
                PeakOrigin::Measured =>
                    "measured (99.9th percentile of the brightest channel in BT.2020)",
            }
        ),
        Err(e) => format!("peak brightness: unknown ({e})"),
    }
}

// ---------------------------------------------------------------- inputs

/// A source for a check: a sample file or a synthetic reference.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    /// ID (such as "S7") and path under the samples folder.
    Sample(&'static str, &'static str),
    Reference(&'static str),
}

impl Input {
    pub fn label(&self) -> String {
        match self {
            Input::Sample(id, file) => format!("{id} {file}"),
            Input::Reference(name) => format!("`{name}`"),
        }
    }

    fn slug(&self) -> String {
        let s = match self {
            Input::Sample(id, file) => format!(
                "{id}-{}",
                Path::new(file)
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
            ),
            Input::Reference(name) => (*name).to_string(),
        };
        s.to_lowercase()
            .replace(|c: char| !c.is_ascii_alphanumeric(), "-")
    }
}

/// A reference by name.
pub fn reference(name: &str) -> Option<Reference> {
    Some(match name {
        "ramp" => refs::ramp(),
        "patches" => refs::patches(),
        "detail" => refs::detail(),
        "highlights" => refs::highlights(),
        _ => return None,
    })
}

/// The encoding the check gives a reference: HDR (linear) when the output
/// writes HDR, otherwise SDR, so that an SDR result holds the reference
/// clipped at SDR white rather than tone-mapped (as in the feasibility
/// check). Its 8 bits only make "Auto" pick 8 bit.
pub fn reference_encoding(output: &Output) -> Encoding {
    let hdr = matches!(output.hdr_handling(), HdrHandling::Hlg | HdrHandling::Pq);
    reference_encoding_of(hdr)
}

/// The encoding of a reference that an SDR output tone-maps (REQ-HDR-003):
/// an HDR one, whatever the output writes.
pub fn hdr_reference_encoding() -> Encoding {
    reference_encoding_of(true)
}

fn reference_encoding_of(hdr: bool) -> Encoding {
    Encoding {
        transfer: if hdr {
            Transfer::Linear
        } else {
            Transfer::Srgb
        },
        primaries: ColourPrimaries::Srgb,
        step: Step::Default,
        gain_map: false,
        cicp: None,
        profile: None,
        standard: None,
        kept: Kept::Standard(if hdr {
            Standard::Bt2020
        } else {
            Standard::Srgb
        }),
        bits: 8,
    }
}

/// An opened input: its working image and encoding.
pub struct Opened {
    pub source: Option<Source>,
    pub working: Working,
}

pub fn open_input(input: &Input, samples: &Path) -> Result<Opened> {
    crate::init()?;
    match input {
        Input::Sample(_, file) => {
            let source = Source::open(&samples.join(file))?;
            let working = source.decode()?;
            Ok(Opened {
                source: Some(source),
                working,
            })
        }
        Input::Reference(name) => {
            let r = reference(name).ok_or_else(|| Error::Vips(format!("no reference {name}")))?;
            Ok(Opened {
                source: None,
                working: r.to_working()?,
            })
        }
    }
}

// ---------------------------------------------------------------- evaluation

/// What a result should hold, before clipping: the source's decode, sized
/// as the output says, with JPEG transparency flattened.
pub struct Expected {
    pub reference: Reference,
    /// One value per pixel, 0–1.
    pub alpha: Option<Vec<f32>>,
}

/// The expected image of a working image for an output: the same plan, the
/// core's own resize, and for JPEG the alpha flattened onto the background
/// in linear light (in the check's own code).
pub fn expected(working: &Working, output: &Output) -> Result<Expected> {
    expected_with(working, output, None)
}

/// [`expected`] for a result of `resolved`. For a tone-mapped SDR result
/// (REQ-HDR-003) the resized source is tone-mapped by the check's own curve
/// (`tonemap`) with the source's full-size `peak` (× SDR white), before JPEG's
/// alpha is flattened, as the core does.
pub fn expected_tone_mapped(
    working: &Working,
    output: &Output,
    resolved: &Resolved,
    peak: f64,
) -> Result<Expected> {
    let mapping = resolved.tone_map.map(|knee| (knee, peak, &resolved.target));
    expected_with(working, output, mapping)
}

fn expected_with(
    working: &Working,
    output: &Output,
    tone_map: Option<(f64, f64, &Target)>,
) -> Result<Expected> {
    let plan = sizing::plan(
        working.width() as u32,
        working.height() as u32,
        output.fit,
        output.anchor,
    );
    let sized = sizing::apply(working, &plan)?;
    let mut reference = Reference::from_working("expected", &sized)?;
    if let Some((knee, peak, target)) = tone_map {
        tonemap::tone_map(&mut reference, knee, peak, target)?;
    }
    let mut alpha = match &sized.alpha {
        Some(a) => Some(
            vips::floats(a)?
                .into_iter()
                .map(|v| v.clamp(0.0, 1.0))
                .collect::<Vec<_>>(),
        ),
        None => None,
    };
    if output.format == Format::Jpeg
        && let Some(a) = alpha.take()
    {
        let bg = output
            .background
            .map(|c| crate::colour::srgb_decode(c as f64 / 255.0) as f32);
        for (px, a) in reference.data.as_chunks_mut::<3>().0.iter_mut().zip(&a) {
            for c in 0..3 {
                px[c] = px[c] * a + bg[c] * (1.0 - a);
            }
        }
    }
    Ok(Expected { reference, alpha })
}

/// A result read back and decoded by the core.
pub struct Decoded {
    pub source: Source,
    pub rgb: Vec<f32>,
    pub alpha: Option<Vec<f32>>,
    pub width: usize,
    pub height: usize,
}

pub fn decode_result(path: &Path) -> Result<Decoded> {
    let source = Source::open(path)?;
    let w = source.decode()?;
    let rgb = vips::floats(&w.rgb)?;
    let alpha = match &w.alpha {
        Some(a) => Some(vips::floats(a)?),
        None => None,
    };
    Ok(Decoded {
        width: w.width() as usize,
        height: w.height() as usize,
        source,
        rgb,
        alpha,
    })
}

/// How one result fared.
#[derive(Clone, Debug, Default)]
pub struct Evaluation {
    pub stats: Option<Stats>,
    pub class: Option<Class>,
    pub tags: Option<Tags>,
    pub problems: Vec<String>,
}

impl Evaluation {
    pub fn passed(&self) -> bool {
        self.problems.is_empty()
    }
}

/// Decodes a result, compares it with the expected image within its class,
/// and checks its tags.
pub fn evaluate(path: &Path, resolved: &Resolved, expected: &Expected, class: Class) -> Evaluation {
    let mut ev = Evaluation {
        class: Some(class),
        ..Evaluation::default()
    };
    match tags::read(path, resolved.format) {
        Ok(t) => {
            ev.problems.extend(tags::check(&t, resolved));
            ev.tags = Some(t);
        }
        Err(e) => ev.problems.push(format!("tags: {e}")),
    }
    let decoded = match decode_result(path) {
        Ok(d) => d,
        Err(e) => {
            ev.problems.push(format!("decoding the result: {e}"));
            return ev;
        }
    };
    let r = &expected.reference;
    if (decoded.width, decoded.height) != (r.width, r.height) {
        ev.problems.push(format!(
            "size {}×{}, expected {}×{}",
            decoded.width, decoded.height, r.width, r.height
        ));
        return ev;
    }
    let mask = expected.alpha.as_deref();
    match compare::compare(
        &r.data,
        &decoded.rgb,
        r.width,
        &Clip::of(&resolved.target),
        mask,
    ) {
        Ok(s) => {
            if !class.passes(&s) {
                ev.problems.push(format!(
                    "{s} is outside the {} limit ({})",
                    class.name(),
                    class.limit_text()
                ));
            }
            ev.stats = Some(s);
        }
        Err(e) => ev.problems.push(e),
    }
    ev
}

// ---------------------------------------------------------------- the profile

/// One row of the test profile.
#[derive(Clone, Debug)]
pub struct Row {
    pub section: &'static str,
    pub input: Input,
    pub output: Output,
    /// Shown beside the result (the custom primaries section shows S4).
    pub beside: Option<Input>,
    /// A reference that the output tone-maps: it is HDR, whatever the
    /// output writes (REQ-HDR-003).
    pub hdr_reference: bool,
}

const S1: Input = Input::Sample("S1", "resolve/pq.png");
const S2: Input = Input::Sample("S2", "resolve/hlg.png");
const S3: Input = Input::Sample("S3", "lr/sample.avif");
const S4: Input = Input::Sample("S4", "lr/sample.jxl");
const S6: Input = Input::Sample("S6", "lr/sample-sdr.jpg");
const S7: Input = Input::Sample("S7", "fh.png");
const S10: Input = Input::Sample("S10", "android2.jpg");
const S10R: Input = Input::Sample("S10", "generated/android2-rotated.jpg");
const S11: Input = Input::Sample("S11", "lr/sample-sdr2.jpg");
const S12P: Input = Input::Sample("S12", "generated/prophoto-sdr.jxl");
const S12D: Input = Input::Sample("S12", "generated/davinci-wg-pq.jxl");
const S13: Input = Input::Sample("S13", "lr/sample-large.jxl");
const S14: Input = Input::Sample("S14", "settings.png");

/// The sections of the test profile that this part of the core runs; the
/// HDR conversions and metadata come with REQ-HDR and REQ-META.
pub const SECTIONS: &[(&str, &str)] = &[
    (
        "Formats",
        "Each result looks like its source (\"expected look\" in the samples README).",
    ),
    (
        "Colour primaries",
        "A result looks like its source, except that colours outside a smaller gamut are flatter.",
    ),
    (
        "Repaired HDR PNGs",
        "HDR display: S1's sun and S2's clouds are well above SDR white, while the sources themselves look flat in Chrome.",
    ),
    (
        "Custom primaries",
        "The results look the same as S4; on an HDR display the sun is well above SDR white, as in S4.",
    ),
    (
        "Transparency",
        "The icon has a transparent background on the page's checkerboard; the JPEGs are on white and red.",
    ),
    ("Orientation", "Every result is landscape and upright."),
    (
        "Fits",
        "Each crop shows the part of the picture its anchor names.",
    ),
    (
        "Resizing HDR",
        "No dark rings around the highlights; on an HDR display the highlights stay above SDR white.",
    ),
    (
        "PQ ↔ HLG",
        "HDR display: the HLG and PQ results look like their sources (\"expected look\" in the samples README).",
    ),
    (
        "Tone mapping",
        "The SDR results look like normal SDR images: midtones as bright as the source, highlights rolled off rather than clipped flat; knee 0.5 is flatter in the highlights than 0.95.",
    ),
    (
        "SDR sources, HDR outputs",
        "The results look like their sources; on an HDR display nothing is brighter than SDR white.",
    ),
];

fn out(name: &str, format: Format) -> Output {
    Output::new(name, format)
}

/// The rows of the test profile (REQ-CLI-005) that this part of the core
/// can run.
pub fn rows() -> Vec<Row> {
    let mut v = Vec::new();
    let mut add = |section: &'static str, input: &Input, output: Output| {
        v.push(Row {
            section,
            input: input.clone(),
            output,
            beside: None,
            hdr_reference: false,
        });
    };

    // Formats: each format with the defaults, primaries kept; lossless AVIF,
    // JPEG XL and WebP.
    for input in [&S6, &S10, &S11, &S12P, &S14] {
        for f in Format::ALL {
            add("Formats", input, out(f.key(), f));
        }
        for f in [Format::Avif, Format::JpegXl, Format::Webp] {
            let mut o = out(&format!("{}-lossless", f.key()), f);
            o.lossless = true;
            add("Formats", input, o);
        }
    }

    // Colour primaries.
    let p3_name = |p: PrimariesSetting| match p {
        PrimariesSetting::Srgb => "srgb",
        PrimariesSetting::DisplayP3 => "display-p3",
        _ => "bt2020",
    };
    for input in [&S6, &S11, &Input::Reference("patches")] {
        for f in [Format::Png, Format::Jpeg] {
            for p in [
                PrimariesSetting::Srgb,
                PrimariesSetting::DisplayP3,
                PrimariesSetting::Bt2020,
            ] {
                let mut o = out(&format!("{}-{}", f.key(), p3_name(p)), f);
                o.primaries = p;
                if matches!(input, Input::Reference(_)) {
                    o.hdr = Some(HdrHandling::Sdr);
                }
                add("Colour primaries", input, o);
            }
        }
    }

    // Repaired HDR PNGs, with the source's own transfer function.
    let mut o = out("png-pq", Format::Png);
    o.hdr = Some(HdrHandling::Pq);
    add("Repaired HDR PNGs", &S1, o);
    add("Repaired HDR PNGs", &S2, out("png-hlg", Format::Png));

    // Custom primaries: HDR AVIF and JPEG XL, converted to BT.2020.
    for input in [&S12D, &S4] {
        let mut avif = out("avif-pq-12bit-lossless", Format::Avif);
        avif.hdr = Some(HdrHandling::Pq);
        avif.lossless = true;
        avif.bit_depth = BitDepth::Bits(12);
        let mut jxl = out("jxl-pq-lossless", Format::JpegXl);
        jxl.hdr = Some(HdrHandling::Pq);
        jxl.lossless = true;
        for o in [avif, jxl] {
            v.push(Row {
                section: "Custom primaries",
                input: input.clone(),
                output: o,
                beside: if matches!(input, Input::Sample("S12", _)) {
                    Some(S4.clone())
                } else {
                    None
                },
                hdr_reference: false,
            });
        }
    }
    let mut add = |section: &'static str, input: &Input, output: Output| {
        v.push(Row {
            section,
            input: input.clone(),
            output,
            beside: None,
            hdr_reference: false,
        });
    };

    // Transparency.
    for f in Format::ALL {
        add("Transparency", &S14, out(f.key(), f));
    }
    let mut red = out("jpeg-red", Format::Jpeg);
    red.background = [255, 0, 0];
    add("Transparency", &S14, red);

    // Orientation: each format, box 1000×1000.
    for f in Format::ALL {
        let mut o = out(&format!("{}-box1000", f.key()), f);
        o.fit = Fit::Box {
            width: Some(1000),
            height: Some(1000),
        };
        add("Orientation", &S10R, o);
    }

    // Fits, as lossless PNG (PQ for S7).
    let fits: [(&str, Fit, Anchor); 6] = [
        (
            "box1000",
            Fit::Box {
                width: Some(1000),
                height: Some(1000),
            },
            Anchor::Centre,
        ),
        ("long-edge1000", Fit::LongEdge(1000), Anchor::Centre),
        ("percent25", Fit::Percent(25), Anchor::Centre),
        (
            "fill500-left",
            Fit::Fill {
                width: 500,
                height: 500,
            },
            Anchor::Left,
        ),
        (
            "fill500-centre",
            Fit::Fill {
                width: 500,
                height: 500,
            },
            Anchor::Centre,
        ),
        (
            "fill500-right",
            Fit::Fill {
                width: 500,
                height: 500,
            },
            Anchor::Right,
        ),
    ];
    for input in [&S7, &S10R] {
        for (name, fit, anchor) in fits {
            let mut o = out(name, Format::Png);
            o.fit = fit;
            o.anchor = anchor;
            o.hdr = Some(HdrHandling::Pq);
            add("Fits", input, o);
        }
    }

    // Resizing HDR: PQ PNG at 0.5 and 0.3, and S7 with a long edge of 1000.
    for name in ["highlights", "detail"] {
        for p in [50, 30] {
            let mut o = out(&format!("pq-{p}"), Format::Png);
            o.fit = Fit::Percent(p);
            o.hdr = Some(HdrHandling::Pq);
            add("Resizing HDR", &Input::Reference(name), o);
        }
    }
    let mut o = out("pq-long-edge1000", Format::Png);
    o.fit = Fit::LongEdge(1000);
    o.hdr = Some(HdrHandling::Pq);
    add("Resizing HDR", &S7, o);

    // PQ ↔ HLG: PNG, AVIF and JPEG XL with HLG and with PQ; S13 (36 MP) with
    // a long edge of 2000 (REQ-HDR-002).
    for input in [&S1, &S2, &S3, &S4, &S7, &S13] {
        for f in [Format::Png, Format::Avif, Format::JpegXl] {
            for (name, hdr) in [("hlg", HdrHandling::Hlg), ("pq", HdrHandling::Pq)] {
                let mut o = out(&format!("{}-{name}", f.key()), f);
                o.hdr = Some(hdr);
                if *input == S13 {
                    o.fit = Fit::LongEdge(2000);
                }
                add("PQ ↔ HLG", input, o);
            }
        }
    }

    // Tone mapping: SDR PNG, JPEG and WebP at knee 0.75, S3 also at 0.5 and
    // 0.95 (REQ-HDR-003). The references are HDR, so that they are
    // tone-mapped and not clipped.
    let inputs = [
        S1.clone(),
        S2.clone(),
        S3.clone(),
        S4.clone(),
        S7.clone(),
        S13.clone(),
        Input::Reference("ramp"),
        Input::Reference("patches"),
    ];
    for input in &inputs {
        let knees: &[f64] = if *input == S3 {
            &[0.75, 0.5, 0.95]
        } else {
            &[0.75]
        };
        for &knee in knees {
            for f in [Format::Png, Format::Jpeg, Format::Webp] {
                let mut o = out(&format!("{}-knee{}", f.key(), (knee * 100.0).round()), f);
                o.hdr = Some(HdrHandling::Sdr);
                o.knee = knee;
                // S13 (36 MP) at a long edge of 2000; its peak is still the
                // full-size image's (REQ-HDR-003).
                if *input == S13 {
                    o.fit = Fit::LongEdge(2000);
                }
                // `patches` as lossless WebP: the lossy one's 4:2:0 chroma
                // is off at the patch corners (owner decision, 2026-12-16).
                if f == Format::Webp && matches!(input, Input::Reference("patches")) {
                    o.lossless = true;
                    o.name = format!("{}-lossless", o.name);
                }
                v.push(Row {
                    section: "Tone mapping",
                    input: input.clone(),
                    output: o,
                    beside: None,
                    hdr_reference: matches!(input, Input::Reference(_)),
                });
            }
        }
    }

    // SDR sources, HDR outputs: each format's default HDR handling stays
    // SDR (REQ-HDR-001); the JPEG rows come with the gain map JPEG (part 2b).
    let mut add = |section: &'static str, input: &Input, output: Output| {
        v.push(Row {
            section,
            input: input.clone(),
            output,
            beside: None,
            hdr_reference: false,
        });
    };
    for input in [&S10, &S14] {
        for f in [Format::Png, Format::Avif, Format::JpegXl, Format::Webp] {
            add(
                "SDR sources, HDR outputs",
                input,
                out(&format!("{}-default-hdr", f.key()), f),
            );
        }
    }
    v
}

/// One row's outcome.
pub struct RowResult {
    pub row: Row,
    /// Relative to the output folder.
    pub file: Option<String>,
    pub reference_file: Option<String>,
    pub beside_file: Option<String>,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    pub resolved: Option<Resolved>,
    pub evaluation: Evaluation,
}

impl RowResult {
    pub fn passed(&self) -> bool {
        self.resolved.is_some() && self.evaluation.passed()
    }
}

/// The summary of a check run.
pub struct Report {
    pub total: usize,
    pub failed: usize,
    pub results: Vec<RowResult>,
}

/// Runs the rows, writing results and references into `out`.
pub fn run_rows(
    rows: &[Row],
    samples: &Path,
    out: &Path,
    mut progress: impl FnMut(&str),
) -> Result<Vec<RowResult>> {
    let io = |p: &Path| {
        let p = p.to_path_buf();
        move |e: std::io::Error| Error::Io {
            path: p.display().to_string(),
            source: e,
        }
    };
    std::fs::create_dir_all(out.join("results")).map_err(io(out))?;
    std::fs::create_dir_all(out.join("references")).map_err(io(out))?;
    let mut results = Vec::new();
    // Rows are grouped by input, so each source is decoded once.
    let mut cache: Option<(String, Result<Opened>)> = None;
    let mut peaks = process::SourceCache::new();
    for row in rows {
        let key = row.input.label();
        if cache.as_ref().is_none_or(|(k, _)| *k != key) {
            cache = Some((key.clone(), open_input(&row.input, samples)));
            peaks = process::SourceCache::new();
        }
        let opened = &cache.as_ref().unwrap().1;
        let result = run_row(row, opened, &peaks, samples, out);
        progress(&format!(
            "{} {}: {} {}",
            if result.passed() { "ok  " } else { "FAIL" },
            row.input.label(),
            row.output.name,
            match (&result.evaluation.stats, result.evaluation.problems.first()) {
                (_, Some(p)) => p.clone(),
                (Some(s), None) => s.to_string(),
                _ => String::new(),
            }
        ));
        results.push(result);
    }
    Ok(results)
}

fn run_row(
    row: &Row,
    opened: &Result<Opened>,
    peaks: &process::SourceCache,
    samples: &Path,
    out: &Path,
) -> RowResult {
    let mut r = RowResult {
        row: row.clone(),
        file: None,
        reference_file: None,
        beside_file: None,
        width: 0,
        height: 0,
        bytes: 0,
        resolved: None,
        evaluation: Evaluation::default(),
    };
    let opened = match opened {
        Ok(o) => o,
        Err(e) => {
            r.evaluation.problems.push(e.to_string());
            return r;
        }
    };
    let section = row
        .section
        .to_lowercase()
        .replace(|c: char| !c.is_ascii_alphanumeric(), "-");
    let file = format!(
        "results/{section}--{}-{}.{}",
        row.input.slug(),
        row.output.name,
        row.output.format.extension()
    );
    let path = out.join(&file);
    let encoded = match &opened.source {
        Some(s) => process::encode_result_cached(s, &opened.working, &row.output, peaks),
        None => process::encode_working(
            &if row.hdr_reference {
                hdr_reference_encoding()
            } else {
                reference_encoding(&row.output)
            },
            &opened.working,
            &row.output,
        ),
    };
    let (bytes, resolved, (w, h)) = match encoded {
        Ok(x) => x,
        Err(e) => {
            r.evaluation.problems.push(e.to_string());
            return r;
        }
    };
    if let Err(e) = process::write_atomically(&path, &bytes) {
        r.evaluation.problems.push(e.to_string());
        return r;
    }
    r.file = Some(file);
    (r.width, r.height, r.bytes) = (w, h, bytes.len() as u64);
    let expected = match peak_for(&resolved, opened, peaks)
        .and_then(|peak| expected_tone_mapped(&opened.working, &row.output, &resolved, peak))
    {
        Ok(e) => e,
        Err(e) => {
            r.evaluation
                .problems
                .push(format!("the expected image: {e}"));
            return r;
        }
    };
    let resized = (w, h)
        != (
            opened.working.width() as u32,
            opened.working.height() as u32,
        );
    let class = Class::of(
        &resolved,
        opened.source.as_ref().map(|s| &s.encoding),
        resized,
    );
    r.evaluation = evaluate(&path, &resolved, &expected, class);
    r.reference_file = reference_file(row, opened, &resolved, &expected, out).ok();
    if let Some(beside) = &row.beside {
        r.beside_file = beside_file(beside, &row.output, samples, out).ok();
    }
    r.resolved = Some(resolved);
    r
}

/// The source's peak (× SDR white) for a tone-mapped result, as the core
/// finds it (D-2.5); the check's tone mapping uses the value
/// AC-HDR-003.3 proves. 1 when the result isn't tone-mapped.
fn peak_for(resolved: &Resolved, opened: &Opened, peaks: &process::SourceCache) -> Result<f64> {
    if resolved.tone_map.is_none() {
        return Ok(1.0);
    }
    if let Some(p) = peaks.get() {
        return Ok(p.value);
    }
    let p = match &opened.source {
        Some(s) => peak::of_source(s, &opened.working)?,
        None => peak::measure(&opened.working)?,
    };
    Ok(peaks.get_or_init(|| p).value)
}

/// The reference shown under a result: the SDR sample itself when the
/// result isn't cropped or resized, otherwise a 16-bit PQ PNG of the
/// expected image written by the check's own code.
fn reference_file(
    row: &Row,
    opened: &Opened,
    resolved: &Resolved,
    expected: &Expected,
    out: &Path,
) -> Result<String> {
    if let (Some(s), Input::Sample(_, file)) = (&opened.source, &row.input)
        && !s.encoding.is_hdr()
        && row.output.fit == Fit::None
    {
        let name = format!("references/{}", file.replace('/', "-"));
        let dest = out.join(&name);
        if !dest.exists() {
            std::fs::copy(&s.path, &dest).map_err(|e| Error::Io {
                path: dest.display().to_string(),
                source: e,
            })?;
        }
        return Ok(name);
    }
    let mut r = expected.reference.clone();
    // Transparent pixels show as black in the PQ reference; the page's
    // checkerboard is behind the result only.
    if let Some(a) = &expected.alpha {
        for (px, a) in r.data.as_chunks_mut::<3>().0.iter_mut().zip(a) {
            for v in px {
                *v *= a;
            }
        }
    }
    // A tone-mapped reference depends on the knee.
    let knee = match resolved.tone_map {
        Some(k) => format!("-knee{}", (k * 100.0).round()),
        None => String::new(),
    };
    let name = format!(
        "references/{}-{}{knee}-pq.png",
        row.input.slug(),
        plan_slug(&row.output)
    );
    let dest = out.join(&name);
    if !dest.exists() {
        refs::write_pq_png(&r, &dest)?;
    }
    Ok(name)
}

fn plan_slug(o: &Output) -> String {
    match o.fit {
        Fit::None => "full".into(),
        Fit::Box { width, height } => format!(
            "box{}x{}",
            width.map(|v| v.to_string()).unwrap_or_default(),
            height.map(|v| v.to_string()).unwrap_or_default()
        ),
        Fit::LongEdge(n) => format!("long{n}"),
        Fit::Percent(p) => format!("pct{p}"),
        Fit::Fill { width, height } => {
            format!("fill{width}x{height}-{:?}", o.anchor).to_lowercase()
        }
    }
}

/// The input shown beside a result, as a PQ PNG of its decode, sized the
/// same way.
fn beside_file(input: &Input, output: &Output, samples: &Path, out: &Path) -> Result<String> {
    let name = format!("references/{}-{}-pq.png", input.slug(), plan_slug(output));
    let dest = out.join(&name);
    if !dest.exists() {
        let opened = open_input(input, samples)?;
        let e = expected(&opened.working, output)?;
        refs::write_pq_png(&e.reference, &dest)?;
    }
    Ok(name)
}

/// Runs the test profile and writes `report.md` and `index.html`.
pub fn run(samples: &Path, out: &Path, progress: impl FnMut(&str)) -> Result<Report> {
    crate::init()?;
    let rows = rows();
    let results = run_rows(&rows, samples, out, progress)?;
    let failed = results.iter().filter(|r| !r.passed()).count();
    report::write(out, &results)?;
    Ok(Report {
        total: results.len(),
        failed,
        results,
    })
}

/// Writes `report.md` and `index.html` for results.
pub fn write_report(out: &Path, results: &[RowResult]) -> Result<()> {
    report::write(out, results)
}

/// The pixels of a result with alpha: 8 bit values, for the transparency
/// criteria.
pub fn alpha_bytes(path: &Path) -> Result<Option<Vec<u8>>> {
    let image = rs_vips::VipsImage::new_from_file(path.to_str().unwrap_or_default())?;
    let bands = image.get_bands();
    if bands != 2 && bands != 4 {
        return Ok(None);
    }
    let a = image.extract_band(bands - 1)?;
    let a = if a.get_format()? == BandFormat::Ushort {
        a.linear(&[1.0 / 257.0], &[0.0])?.cast(BandFormat::Uchar)?
    } else {
        a.cast(BandFormat::Uchar)?
    };
    Ok(Some(a.write_to_memory()))
}

/// The repository's samples folder (for tests).
pub fn samples_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("samples")
}
