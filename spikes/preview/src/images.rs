//! The image side of the preview, independent of Qt: open a source, make its
//! result with the core into a temporary folder and read it back, describe
//! both, and resize each to the size of its preview area in device pixels.
//!
//! All libvips objects live on one worker thread; the rest of the program
//! talks to it through [`Worker::send`] and hears back through the callback
//! given to [`Worker::start`].

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use light_accretor::colour::icc::Standard;
use light_accretor::colour::{self, BT709};
use light_accretor::hdr::gainmap::{self, GainMapMeta};
use light_accretor::process::{process_output, result_name};
use light_accretor::profile::store::Store;
use light_accretor::sizing;
use light_accretor::source::{self, Kept, Source, Working};
use light_accretor::vips;
use rs_vips::enums::{BandFormat, Interpretation};

/// How long the size of an area must stay the same before the image is
/// resized to it (the layout has settled).
const DEBOUNCE: Duration = Duration::from_millis(150);

/// The two preview areas.
pub const SOURCE_AREA: usize = 0;
pub const RESULT_AREA: usize = 1;

fn area_name(area: usize) -> &'static str {
    if area == SOURCE_AREA { "source" } else { "result" }
}

/// An image resized to an area: RGBA interleaved, linear scRGB as in the
/// working image (1.0 = SDR white), alpha 1.0 when the image has none.
pub struct PreviewImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<f32>,
}

/// The latest image of each area, for the native surfaces (Task 2).
static LATEST: Mutex<[Option<Arc<PreviewImage>>; 2]> = Mutex::new([None, None]);

/// The latest image of `area` (`SOURCE_AREA` or `RESULT_AREA`).
pub fn latest(area: usize) -> Option<Arc<PreviewImage>> {
    LATEST.lock().ok().and_then(|l| l[area].clone())
}

fn set_latest(area: usize, image: Option<Arc<PreviewImage>>) {
    if let Ok(mut l) = LATEST.lock() {
        l[area] = image;
    }
}

// ---------------------------------------------------------------- describing

/// What the preview shows about a source image or a result (MVP area 7).
#[derive(Clone, Debug)]
pub struct Description {
    pub format: String,
    pub width: i32,
    pub height: i32,
    pub hdr: bool,
    pub transfer: String,
    pub primaries: String,
    pub bits: u32,
    /// For a gain map JPEG: the headroom and weight it is shown at (W6).
    pub shown: Option<String>,
}

impl Description {
    pub fn of(source: &Source) -> Description {
        let format = match source.loader.as_str() {
            "pngload" => "PNG",
            "jpegload" => "JPEG",
            "uhdrload" => "gain map JPEG",
            "jxlload" => "JPEG XL",
            "webpload" => "WebP",
            "heifload" => "AVIF",
            other => other,
        };
        let e = &source.encoding;
        let (width, height) = source.upright_size();
        Description {
            // A JPEG with a gain map is loaded by `jpegload` or `uhdrload`.
            format: if e.gain_map { "gain map JPEG" } else { format }.to_string(),
            width,
            height,
            hdr: e.is_hdr(),
            transfer: e.transfer.to_string(),
            primaries: e.primaries.to_string(),
            bits: e.bits,
            shown: None,
        }
    }

    /// The text under an area.
    pub fn text(&self) -> String {
        format!(
            "{}, {}×{}, {} bit{}\n{}: transfer function {}, colour primaries {}",
            self.format,
            self.width,
            self.height,
            self.bits,
            self.shown.as_ref().map(|s| format!(", {s}")).unwrap_or_default(),
            if self.hdr { "HDR" } else { "SDR" },
            self.transfer,
            self.primaries
        )
    }
}

// ---------------------------------------------------------------- fitting

/// Scales `working` to fit inside `area_w`×`area_h` device pixels, keeping the
/// aspect ratio and never enlarging: a smaller image stays 1:1 (my call).
/// The resize is the core's: mitchell, in linear light, alpha premultiplied.
pub fn fit(working: &Working, area_w: u32, area_h: u32) -> Result<PreviewImage> {
    let (iw, ih) = (working.width().max(1) as f64, working.height().max(1) as f64);
    let scale = (area_w.max(1) as f64 / iw).min(area_h.max(1) as f64 / ih).min(1.0);
    let (rgb, alpha) = if scale < 1.0 {
        let tw = (iw * scale).round().max(1.0);
        let th = (ih * scale).round().max(1.0);
        sizing::resize(&working.rgb, working.alpha.as_ref(), tw / iw, th / ih)?
    } else {
        (working.rgb.clone(), working.alpha.clone())
    };
    let (width, height) = (rgb.get_width() as u32, rgb.get_height() as u32);
    let rgb = vips::floats(&rgb)?;
    let alpha = match &alpha {
        Some(a) => Some(vips::floats(a)?),
        None => None,
    };
    let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
    for (i, c) in rgb.chunks_exact(3).enumerate() {
        pixels.extend_from_slice(c);
        pixels.push(alpha.as_ref().map_or(1.0, |a| a[i]));
    }
    Ok(PreviewImage {
        width,
        height,
        pixels,
    })
}

// ---------------------------------------------------------------- gain maps

/// Pixels multiplied by a 3×3 matrix (the core's `convert_pixels` is private).
fn convert_pixels(pixels: &[f32], m: &colour::Mat) -> Vec<f32> {
    let mut out = vec![0f32; pixels.len()];
    source::parallel_pixels(pixels, &mut out, |i, o| {
        let v = colour::mul(m, [i[0] as f64, i[1] as f64, i[2] as f64]);
        o.copy_from_slice(&[v[0] as f32, v[1] as f32, v[2] as f32]);
    });
    out
}

/// W6: the rendition of a gain map JPEG at a display headroom: the steps of
/// the core's `gainmap::rendition`, with the weight for `headroom` instead of
/// the full boost (D-2.7). Returns the working image (1.0 = SDR white,
/// upright) and the weight used.
pub fn rendition_at(source: &Source, headroom: f64) -> Result<(Working, f64)> {
    let image = &source.image;
    let meta = GainMapMeta::read(image)?;
    let weight = gainmap::weight(&meta, headroom);
    let gain_map = image.get_gainmap().ok_or_else(|| anyhow!("the gain map JPEG has no gain map"))?;
    let gain_map = if gain_map.get_format()? == BandFormat::Uchar {
        gain_map.copy()?
    } else {
        gain_map.cast(BandFormat::Uchar)?
    };
    let (mw, mh, bands) = (
        gain_map.get_width() as usize,
        gain_map.get_height() as usize,
        gain_map.get_bands() as usize,
    );
    let map = gain_map.write_to_memory();

    // The base image, not rotated, in scRGB (BT.709).
    let base = source::decode(&image.copy()?, &source.encoding)?;
    let (w, h) = (base.width() as usize, base.height() as usize);
    let pixels = vips::floats(&base.rgb)?;

    // The gain applies in the base image's own primaries.
    let primaries = match &source.encoding.kept {
        Kept::Standard(s) => s.primaries(),
        Kept::Profile(_) => Standard::Srgb.primaries(),
    };
    let (to, back) = (colour::convert(&BT709, &primaries), colour::convert(&primaries, &BT709));
    let applied = gainmap::apply(&convert_pixels(&pixels, &to), w, h, &map, mw, mh, bands, &meta, weight);
    let hdr = convert_pixels(&applied, &back);

    let mut rgb = vips::from_floats(&hdr, w, h, 3, Interpretation::Scrgb)?;
    rgb.set_int("orientation", source.orientation())?;
    Ok((
        Working {
            rgb: vips::with_interpretation(&rgb.autorot()?, Interpretation::Scrgb)?,
            alpha: None,
        },
        weight,
    ))
}

// ---------------------------------------------------------------- profiles

/// A saved profile: its name and the names of its outputs.
#[derive(Clone, Debug)]
pub struct ProfileInfo {
    pub name: String,
    pub outputs: Vec<String>,
}

/// The profiles of a store folder (the default one without `folder`).
pub fn list_profiles(folder: Option<&Path>) -> Result<(PathBuf, Vec<ProfileInfo>)> {
    let folder = match folder {
        Some(f) => f.to_path_buf(),
        None => Store::default_folder()?,
    };
    let (store, unreadable) = Store::open(&folder);
    for u in unreadable {
        log::warn!("profile {}: {}", u.path.display(), u.reason);
    }
    let profiles = store
        .list()
        .iter()
        .map(|p| ProfileInfo {
            name: p.name.clone(),
            outputs: p.outputs.iter().map(|o| o.name.clone()).collect(),
        })
        .collect();
    Ok((folder, profiles))
}

// ---------------------------------------------------------------- worker

/// What the worker tells the program.
pub enum Event {
    Busy(bool),
    /// A line for the status line; `error` for a failure.
    Status { text: String, error: bool },
    Source(Option<Description>),
    Result(Option<Description>),
    /// `latest(area)` has a new image.
    Image(usize),
}

enum Command {
    Open(PathBuf),
    /// The output to make the result with: the store folder, the profile and
    /// the output's index in it.
    Choose {
        folder: PathBuf,
        profile: String,
        output: usize,
    },
    /// The size of an area in device pixels.
    Area(usize, u32, u32),
    /// The display's headroom (W6): gain map JPEGs are rendered again at it.
    Headroom(f64),
}

pub struct Worker {
    tx: Sender<Command>,
}

impl Worker {
    pub fn start(emit: impl Fn(Event) + Send + 'static) -> Worker {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("images".into())
            .spawn(move || State::new(emit).run(rx))
            .expect("the worker thread starts");
        Worker { tx }
    }

    pub fn open(&self, path: PathBuf) {
        let _ = self.tx.send(Command::Open(path));
    }

    pub fn choose(&self, folder: PathBuf, profile: String, output: usize) {
        let _ = self.tx.send(Command::Choose {
            folder,
            profile,
            output,
        });
    }

    pub fn area(&self, area: usize, width: u32, height: u32) {
        let _ = self.tx.send(Command::Area(area, width, height));
    }

    pub fn headroom(&self, headroom: f64) {
        let _ = self.tx.send(Command::Headroom(headroom));
    }
}

struct State<F: Fn(Event)> {
    emit: F,
    /// The display's headroom; 1.0 until the program says (a gain map JPEG
    /// then shows its base image).
    headroom: f64,
    /// The source and its base image's working image: what `process_output`
    /// takes (it renders gain map JPEGs itself).
    source: Option<(Source, Working)>,
    /// For a gain map JPEG source: the rendition at `headroom`, shown instead
    /// of the base image.
    source_view: Option<Working>,
    source_description: Option<Description>,
    choice: Option<(PathBuf, String, usize)>,
    // The result's images read the file lazily: they must go before its folder.
    result: Option<Working>,
    result_view: Option<Working>,
    result_source: Option<Source>,
    result_description: Option<Description>,
    result_dir: Option<tempfile::TempDir>,
    sizes: [Option<(u32, u32)>; 2],
    /// The areas whose image is out of date.
    stale: [bool; 2],
    /// When the stale areas are resized.
    deadline: Option<Instant>,
}

impl<F: Fn(Event)> State<F> {
    fn new(emit: F) -> Self {
        State {
            emit,
            headroom: 1.0,
            source: None,
            source_view: None,
            source_description: None,
            choice: None,
            result: None,
            result_view: None,
            result_source: None,
            result_description: None,
            result_dir: None,
            sizes: [None; 2],
            stale: [false; 2],
            deadline: None,
        }
    }

    fn run(mut self, rx: mpsc::Receiver<Command>) {
        loop {
            let command = match self.deadline {
                None => match rx.recv() {
                    Ok(c) => Some(c),
                    Err(_) => return,
                },
                Some(at) => match rx.recv_timeout(at.saturating_duration_since(Instant::now())) {
                    Ok(c) => Some(c),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                },
            };
            match command {
                Some(Command::Area(area, w, h)) => {
                    if self.sizes[area] != Some((w, h)) {
                        self.sizes[area] = Some((w, h));
                        self.stale[area] = true;
                        // Every size change moves the end of the wait.
                        self.deadline = Some(Instant::now() + DEBOUNCE);
                    }
                }
                Some(Command::Headroom(h)) => {
                    if (h - self.headroom).abs() > 1e-3 {
                        log::info!("headroom {:.3}× → {h:.3}×", self.headroom);
                        self.headroom = h;
                        self.busy(|s| s.render_again());
                    }
                }
                Some(Command::Open(path)) => {
                    self.busy(|s| s.open(&path));
                }
                Some(Command::Choose {
                    folder,
                    profile,
                    output,
                }) => {
                    self.choice = Some((folder, profile, output));
                    self.busy(|s| s.make_result());
                }
                None => self.fit_stale(),
            }
        }
    }

    fn busy(&mut self, f: impl FnOnce(&mut Self) -> Result<()>) {
        (self.emit)(Event::Busy(true));
        if let Err(e) = f(self) {
            log::error!("{e:#}");
            (self.emit)(Event::Status {
                text: format!("{e:#}"),
                error: true,
            });
        }
        self.fit_stale();
        (self.emit)(Event::Busy(false));
    }

    fn status(&self, text: String) {
        log::info!("{text}");
        (self.emit)(Event::Status { text, error: false });
    }

    fn open(&mut self, path: &Path) -> Result<()> {
        let start = Instant::now();
        // The result and the source of an earlier file go first.
        self.clear_result();
        self.source = None;
        self.source_view = None;
        self.source_description = None;
        self.stale = [true; 2];
        for area in [SOURCE_AREA, RESULT_AREA] {
            set_latest(area, None);
        }
        (self.emit)(Event::Source(None));
        (self.emit)(Event::Result(None));

        let source = Source::open(path).with_context(|| format!("{}", path.display()))?;
        let t_open = start.elapsed();
        let working = source.decode()?;
        let mut description = Description::of(&source);
        log::info!(
            "source: {} | open {:.0?}, decode (lazy) {:.0?}",
            description.text().replace('\n', " | "),
            t_open,
            start.elapsed() - t_open
        );
        // W6: a gain map JPEG is shown at the display's headroom.
        let view = self.gain_map_view("source", &source, &mut description);
        self.source_view = view;
        self.source_description = Some(description.clone());
        (self.emit)(Event::Source(Some(description)));
        self.source = Some((source, working));
        self.status(format!("Opened {}", path.display()));
        self.make_result()
    }

    /// Makes the result of the chosen output and reads it back.
    fn make_result(&mut self) -> Result<()> {
        self.clear_result();
        self.stale[RESULT_AREA] = true;
        set_latest(RESULT_AREA, None);
        (self.emit)(Event::Result(None));
        let (Some((source, working)), Some((folder, profile, index))) = (&self.source, &self.choice) else {
            return Ok(());
        };
        let start = Instant::now();
        let (store, _) = Store::open(folder);
        let profile = store.get(profile).ok_or_else(|| anyhow!("no profile named {profile:?}"))?;
        let output = profile
            .outputs()?
            .into_iter()
            .nth(*index)
            .ok_or_else(|| anyhow!("the profile has no output number {}", index + 1))?;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join(result_name(source, &output)?);
        let processed = process_output(source, working, &output, &path)?;
        let t_process = start.elapsed();
        let result = Source::open(&path)?;
        let result_working = result.decode()?;
        let mut description = Description::of(&result);
        log::info!(
            "result {:?}/{:?}: {} | {} bytes | process {:.0?} (core's own timing {:.0?}), read back {:.0?}",
            profile.name,
            output.name,
            description.text().replace('\n', " | "),
            processed.bytes,
            t_process,
            processed.elapsed,
            start.elapsed() - t_process
        );
        let view = self.gain_map_view("result", &result, &mut description);
        (self.emit)(Event::Result(Some(description.clone())));
        self.result_description = Some(description);
        self.result_view = view;
        self.result = Some(result_working);
        self.result_source = Some(result);
        self.result_dir = Some(dir);
        self.status(format!("Result {:?}: {}", output.name, path.display()));
        Ok(())
    }

    /// Drops the result's images before its folder (they read the file lazily).
    fn clear_result(&mut self) {
        self.result = None;
        self.result_view = None;
        self.result_source = None;
        self.result_description = None;
        self.result_dir = None;
    }

    /// W6: for a gain map JPEG, its rendition at the display's headroom, timed
    /// and logged with the weight; says so in `description`. `None` for any
    /// other image, or when the rendition fails (the base image is shown).
    fn gain_map_view(&self, name: &str, source: &Source, description: &mut Description) -> Option<Working> {
        if !source.encoding.gain_map {
            return None;
        }
        let start = Instant::now();
        match rendition_at(source, self.headroom) {
            Ok((working, weight)) => {
                log::info!(
                    "{name}: gain map JPEG shown at headroom {:.2}×, weight {weight:.3}; rendition {:.0?}",
                    self.headroom,
                    start.elapsed()
                );
                description.shown = Some(format!("shown at headroom {:.2}×, weight {weight:.2}", self.headroom));
                Some(working)
            }
            Err(e) => {
                log::error!("{name}: gain map rendition: {e:#}; showing the base image");
                None
            }
        }
    }

    /// The headroom changed: renders the gain map JPEGs again and refits them.
    fn render_again(&mut self) -> Result<()> {
        if let Some((source, _)) = &self.source
            && source.encoding.gain_map
            && let Some(mut description) = self.source_description.clone()
        {
            self.source_view = self.gain_map_view("source", source, &mut description);
            self.source_description = Some(description.clone());
            self.stale[SOURCE_AREA] = true;
            (self.emit)(Event::Source(Some(description)));
        }
        if let Some(source) = &self.result_source
            && source.encoding.gain_map
            && let Some(mut description) = self.result_description.clone()
        {
            self.result_view = self.gain_map_view("result", source, &mut description);
            self.result_description = Some(description.clone());
            self.stale[RESULT_AREA] = true;
            (self.emit)(Event::Result(Some(description)));
        }
        Ok(())
    }

    /// Resizes the images of the stale areas that have a size.
    fn fit_stale(&mut self) {
        self.deadline = None;
        for area in [SOURCE_AREA, RESULT_AREA] {
            let Some((w, h)) = self.sizes[area] else {
                continue;
            };
            if !self.stale[area] {
                continue;
            }
            let working = if area == SOURCE_AREA {
                self.source_view.as_ref().or(self.source.as_ref().map(|(_, w)| w))
            } else {
                self.result_view.as_ref().or(self.result.as_ref())
            };
            let Some(working) = working else {
                // Nothing to show yet; the area waits for its image.
                continue;
            };
            self.stale[area] = false;
            let start = Instant::now();
            match fit(working, w, h) {
                Ok(image) => {
                    log::info!(
                        "{} area: {w}×{h} device px → image {}×{} ({:.0?})",
                        area_name(area),
                        image.width,
                        image.height,
                        start.elapsed()
                    );
                    set_latest(area, Some(Arc::new(image)));
                    (self.emit)(Event::Image(area));
                }
                Err(e) => {
                    log::error!("{} area: {e:#}", area_name(area));
                    (self.emit)(Event::Status {
                        text: format!("{} area: {e:#}", area_name(area)),
                        error: true,
                    });
                }
            }
        }
    }
}
