//! The native surface of a preview area on Wayland (L1, L2, L6, L9).
//!
//! The Wayland objects are ours; only the parent, the top-level window's
//! `wl_surface`, is Qt's (as in Kinoteka). We share Qt's `wl_display` but use
//! our own event queue and our own globals, so Qt's queue is never dispatched
//! here and Qt never sees our events.
//!
//! Each area gets its own `wl_surface`, a `wl_subsurface` of the parent with
//! an empty input region (the mouse and keyboard go to Qt, so Qt's mouse areas
//! and menus work over the image), a `wp_viewport` and a
//! `wp_color_management_surface_v1`:
//!
//! - L1: the buffers are `wl_shm` in `Abgr16161616f` (half floats, R first in
//!   memory), no GPU context. One buffer per image, destroyed on release.
//! - L2: the buffer holds the same scRGB as on Windows: linear, sRGB
//!   primaries, 1.0 = 80 nits; the images are scaled by `crate::brightness`
//!   as on Windows. Each image has its own parametric description that says
//!   so and declares **the image's peak**. `create_windows_scrgb` says the
//!   same but can't declare a peak, and KWin (6.8) then takes the reference
//!   white as the maximum and clamps everything above it: flat white
//!   highlights (Task 4). `PREVIEW_TAG=windows-scrgb` uses it anyway (a
//!   testing aid, to compare).
//! - L6: the subsurface is synchronised: its buffer, viewport and position
//!   apply with the parent's next commit, which we ask Qt for (a frame of the
//!   Qt Quick window), so the image moves in the same frame as the layout.
//!   `PREVIEW_SUBSURFACE=desync` switches to desynchronised mode (a testing
//!   aid, to compare).
//! - L9: the buffer is in device pixels with buffer scale 1, and the viewport's
//!   destination is in the parent's logical pixels, so the image is 1:1 at
//!   fractional scales too (to the pixel that rounding allows: see
//!   [`placement`]).
//!
//! As on Windows, the surface covers the image only, centred in the area at
//! the image's size. While the layout moves, the old buffer is shown fitted
//! into the new area (shrunk only, never enlarged) through the viewport, until
//! the refitted image arrives.

use std::fs::File;
use std::io::Write;
use std::os::fd::AsFd;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, anyhow};
use half::f16;
use half::slice::HalfFloatSliceExt;
use wayland_client::backend::{Backend, ObjectId};
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_buffer::{self, WlBuffer};
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_region::WlRegion;
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_shm::{self, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::protocol::wl_subcompositor::WlSubcompositor;
use wayland_client::protocol::wl_subsurface::WlSubsurface;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::color_management::v1::client::wp_color_management_surface_v1::WpColorManagementSurfaceV1;
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    self, Feature, Primaries, RenderIntent, TransferFunction, WpColorManagerV1,
};
use wayland_protocols::wp::color_management::v1::client::wp_image_description_creator_params_v1::WpImageDescriptionCreatorParamsV1;
use wayland_protocols::wp::color_management::v1::client::wp_image_description_v1::{self, WpImageDescriptionV1};
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;

use super::display::{self, OutputValues, Watcher};
use crate::brightness::{self, DisplayValues, SCRGB_WHITE_NITS};
use crate::images::PreviewImage;

/// Bytes per pixel of `Abgr16161616f`.
const BYTES_PER_PIXEL: u32 = 8;

/// The peak declared for an image, in nits of the surface's scale: the
/// brightest channel of `scaled` (scRGB, RGBA), rounded up, at least the
/// reference white and at most PQ's 10000.
fn declared_peak_nits(scaled: &[f32]) -> u32 {
    let brightest = scaled
        .chunks_exact(4)
        .flat_map(|p| &p[..3])
        .fold(0.0f32, |m, &v| m.max(v));
    // A hundredth of a nit is f32 noise, not a reason to round up.
    let nits = (brightest as f64 * SCRGB_WHITE_NITS - 0.01).ceil();
    nits.clamp(display::SCRGB_REFERENCE_NITS, 10_000.0) as u32
}

/// `set_primaries`' unit: CIE xy × 1,000,000. BT.2020, white D65.
const BT2020: [i32; 8] = [708_000, 292_000, 170_000, 797_000, 131_000, 46_000, 312_700, 329_000];

/// What a parametric description of our scRGB needs from the compositor.
const NEEDED: [Feature; 4] = [
    Feature::Parametric,
    Feature::SetLuminances,
    Feature::SetMasteringDisplayPrimaries,
    Feature::ExtendedTargetVolume,
];

/// The parent: Qt's top-level window, and what the surfaces need from it.
pub struct Parent {
    /// Qt's `wl_display`.
    pub display: usize,
    /// The top-level window's `wl_surface`.
    pub surface: usize,
    /// The window's device pixel ratio now (1.5 at 150 %).
    pub scale: Box<dyn Fn() -> f64>,
    /// Where the window's content starts in its `wl_surface`, in logical
    /// pixels: the frame margins of decorations Qt draws itself.
    pub frame: Box<dyn Fn() -> (i32, i32)>,
    /// Asks Qt to draw a frame, and so commit the parent (L6).
    pub commit: Box<dyn Fn()>,
}

/// The two areas' surfaces and our Wayland objects. Lives on the GUI thread.
pub struct Surfaces {
    wl: Wl,
    queue: EventQueue<State>,
    state: State,
    parent: Parent,
    /// What the display the window is on shows: scales the images.
    display: DisplayValues,
    /// What KWin said the display is (L4), for the log.
    output: Option<OutputValues>,
    /// The parent surface's feedback: tells when the display's values change.
    watcher: Option<Watcher>,
    areas: Vec<Surface>,
}

/// What every surface shares: the connection and our globals.
struct Wl {
    conn: Connection,
    qh: QueueHandle<State>,
    // Kept for the registry's lifetime; destroyed with the queue.
    _globals: GlobalList,
    compositor: WlCompositor,
    subcompositor: WlSubcompositor,
    viewporter: WpViewporter,
    shm: WlShm,
    manager: Option<WpColorManagerV1>,
    /// L2: whether images are tagged, and how.
    tag: Tag,
}

/// How the images are tagged (L2).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Tag {
    /// scRGB, described by parameters, with the image's peak.
    Parametric,
    /// `create_windows_scrgb`, without a peak (a testing aid).
    WindowsScrgb,
    /// Not at all: the compositor can't take the description.
    None,
}

/// The events of our queue.
#[derive(Default)]
pub struct State {
    /// L4: what the parent's surface feedback has told so far.
    pub(super) display: display::Collector,
    features: Vec<WEnum<Feature>>,
    manager_done: bool,
    /// The description last asked for: `None` until KWin answers, then ready
    /// or why not.
    described: Option<Result<(), String>>,
}

struct Surface {
    name: &'static str,
    surface: WlSurface,
    subsurface: WlSubsurface,
    viewport: WpViewport,
    colour: Option<WpColorManagementSurfaceV1>,
    /// The peak the surface's description declares, in nits.
    declared: Option<u32>,
    /// The buffers the compositor hasn't released yet (the shown one too).
    buffers: Vec<(WlBuffer, Arc<AtomicBool>)>,
    /// The attached buffer's size: the shown image's size.
    buffer: (u32, u32),
    /// The area in device pixels, relative to the top-level window's content.
    area: Option<(i32, i32, i32, i32)>,
    image: Option<Arc<PreviewImage>>,
    /// Where the surface is now, to skip a commit when nothing moved.
    placed: Option<Placement>,
}

impl Surfaces {
    /// Binds our globals on our own queue and creates one hidden subsurface
    /// per area under the parent.
    pub fn new(parent: Parent, names: &[&'static str]) -> Result<Surfaces> {
        if parent.display == 0 || parent.surface == 0 {
            return Err(anyhow!(
                "no wl_display or no wl_surface: not on Wayland, or the window isn't shown yet"
            ));
        }
        // SAFETY: Qt's wl_display outlives the surfaces: `shutdown` runs
        // from `onClosing`, and the QObject that holds us goes before the
        // application.
        let backend = unsafe { Backend::from_foreign_display(parent.display as *mut _) };
        let conn = Connection::from_backend(backend);
        let (globals, mut queue) = registry_queue_init::<State>(&conn).context("the registry")?;
        let qh = queue.handle();
        let compositor: WlCompositor = globals.bind(&qh, 4..=6, ()).context("wl_compositor")?;
        let subcompositor: WlSubcompositor = globals.bind(&qh, 1..=1, ()).context("wl_subcompositor")?;
        let viewporter: WpViewporter = globals.bind(&qh, 1..=1, ()).context("wp_viewporter")?;
        let shm: WlShm = globals.bind(&qh, 1..=2, ()).context("wl_shm")?;
        let manager: Option<WpColorManagerV1> = match globals.bind(&qh, 1..=3, ()) {
            Ok(m) => Some(m),
            Err(e) => {
                log::error!("surface: no wp_color_manager_v1 ({e}): the images are not tagged");
                None
            }
        };
        let mut state = State::default();
        queue.roundtrip(&mut state).context("roundtrip")?;

        // L2: what the compositor lets us say about the images.
        let tag = match &manager {
            None => Tag::None,
            Some(m) => {
                let has = |f: Feature| state.features.contains(&WEnum::Value(f));
                let missing: Vec<Feature> = NEEDED.into_iter().filter(|f| !has(*f)).collect();
                let tag = if std::env::var("PREVIEW_TAG").as_deref() == Ok("windows-scrgb") {
                    Tag::WindowsScrgb
                } else if missing.is_empty() {
                    Tag::Parametric
                } else {
                    log::error!("surface: the compositor lacks {missing:?}: the images are not tagged");
                    Tag::None
                };
                log::info!(
                    "surface: wp_color_manager_v1 v{}, {} features{}, tag {tag:?}",
                    m.version(),
                    state.features.len(),
                    if state.manager_done { "" } else { " (no done event yet)" },
                );
                tag
            }
        };
        let wl = Wl {
            conn,
            qh,
            _globals: globals,
            compositor,
            subcompositor,
            viewporter,
            shm,
            manager,
            tag,
        };

        // SAFETY: a live wl_surface proxy of Qt's, of interface wl_surface;
        // its id is used only while the window exists (see `shutdown`).
        let parent_surface = unsafe {
            let id = ObjectId::from_ptr(WlSurface::interface(), parent.surface as *mut _)
                .map_err(|_| anyhow!("the window's wl_surface isn't a wl_surface"))?;
            WlSurface::from_id(&wl.conn, id).map_err(|_| anyhow!("the window's wl_surface is invalid"))?
        };
        let sync = std::env::var("PREVIEW_SUBSURFACE").as_deref() != Ok("desync");
        let mut areas = Vec::new();
        for &name in names {
            areas.push(Surface::new(&wl, &parent_surface, name, sync));
        }
        log::info!(
            "surface: {} subsurfaces ({}), wl_shm Abgr16161616f buffers, scale {}",
            areas.len(),
            if sync {
                "synchronised"
            } else {
                "desynchronised: PREVIEW_SUBSURFACE"
            },
            (parent.scale)()
        );

        // L4: the display's values, from the feedback of the (mapped) parent.
        let watcher = wl.manager.as_ref().map(|m| Watcher::new(m, &parent_surface, &wl.qh));
        let mut output = None;
        if watcher.is_some() {
            for _ in 0..10 {
                queue.roundtrip(&mut state).context("roundtrip")?;
                if let Some((why, values)) = state.display.take().pop() {
                    log::info!("display: {} ({why})", values.describe());
                    output = Some(values);
                    break;
                }
            }
        }
        let display = match &output {
            Some(o) => display::surface_values(o),
            None => {
                log::error!("display: KWin gave no values for the display: assuming SDR white 203 nits, headroom 1");
                display::surface_values(&OutputValues {
                    reference_nits: display::SCRGB_REFERENCE_NITS,
                    max_nits: display::SCRGB_REFERENCE_NITS,
                    ..OutputValues::default()
                })
            }
        };
        log::info!(
            "display: the surfaces' scale {:.4} (SDR white {} nits in scRGB terms), headroom {:.3}",
            display.scrgb_scale(),
            display.sdr_white_nits,
            display.headroom()
        );
        // The input regions and the tags apply with the parent's next commit.
        (parent.commit)();
        wl.conn.flush().context("flush")?;
        Ok(Surfaces {
            wl,
            queue,
            state,
            parent,
            display,
            output,
            watcher,
            areas,
        })
    }

    /// L4: runs our queue (the feedback's events) and, when KWin sent new
    /// values for the display, applies them. Returns the log line and whether
    /// the values the images are drawn with changed (so the worker needs the
    /// new headroom). Called every few hundred milliseconds on the GUI thread.
    pub fn poll_display(&mut self) -> Option<(String, bool)> {
        self.dispatch();
        let mut line = None;
        let mut changed = false;
        for (why, values) in self.state.display.take() {
            let new = display::surface_values(&values);
            let differs = new != self.display;
            line = Some(format!(
                "{} (event {why}); values {}: scale {:.4}, headroom {:.3}",
                values.describe(),
                if differs { "changed" } else { "unchanged" },
                new.scrgb_scale(),
                new.headroom()
            ));
            self.output = Some(values);
            if differs {
                changed = true;
                self.set_display(new);
            }
        }
        line.map(|l| (l, changed))
    }

    /// The display values now in use.
    pub fn display(&self) -> DisplayValues {
        self.display
    }

    /// The display's values changed: draws the current images again with the
    /// new scale. No refit is needed for a new SDR white level.
    fn set_display(&mut self, display: DisplayValues) {
        self.display = display;
        self.dispatch();
        let (scale, frame) = ((self.parent.scale)(), (self.parent.frame)());
        for s in &mut self.areas {
            let Some(image) = s.image.clone() else {
                continue;
            };
            match s.present(&self.wl, &mut self.queue, &mut self.state, &image, &self.display) {
                Ok(()) => {
                    s.place(scale, frame, true);
                    s.surface.commit();
                    log::info!(
                        "surface {}: redrawn at scRGB scale {:.3}",
                        s.name,
                        self.display.scrgb_scale()
                    );
                }
                Err(e) => log::error!("surface {}: {e:#}", s.name),
            }
        }
        self.commit_parent();
    }

    /// The area `index` moved or changed size (device pixels, relative to the
    /// top-level window's content).
    pub fn set_area(&mut self, index: usize, rect: (i32, i32, i32, i32)) {
        self.dispatch();
        let (scale, frame) = ((self.parent.scale)(), (self.parent.frame)());
        let Some(s) = self.areas.get_mut(index) else {
            return;
        };
        s.area = Some(rect);
        if s.place(scale, frame, false) {
            s.surface.commit();
            self.commit_parent();
        }
    }

    /// Shows `image` in area `index`, or hides the surface without one.
    pub fn show(&mut self, index: usize, image: Option<Arc<PreviewImage>>) {
        self.dispatch();
        let (scale, frame) = ((self.parent.scale)(), (self.parent.frame)());
        let Some(s) = self.areas.get_mut(index) else {
            return;
        };
        let same = match (&s.image, &image) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        s.image = image;
        match s.image.clone() {
            None => {
                log::info!("surface {}: no image, hidden", s.name);
                s.surface.attach(None, 0, 0);
                s.surface.commit();
                s.placed = None;
                s.buffer = (0, 0);
            }
            Some(image) => {
                if let Err(e) = s.present(&self.wl, &mut self.queue, &mut self.state, &image, &self.display) {
                    log::error!("surface {}: {e:#}", s.name);
                    return;
                }
                s.place(scale, frame, true);
                s.surface.commit();
            }
        }
        self.commit_parent();
    }

    /// Destroys our objects while Qt's window still exists (Kinoteka, problem
    /// 6): per surface the colour-management surface, the viewport, the
    /// subsurface, the surface and its buffers; then our globals and queue.
    pub fn shutdown(&mut self) {
        if let Some(w) = self.watcher.take() {
            w.destroy();
        }
        for s in self.areas.drain(..) {
            s.destroy();
        }
        if let Some(m) = self.wl.manager.take() {
            m.destroy();
        }
        self.wl.viewporter.destroy();
        self.wl.subcompositor.destroy();
        if self.wl.shm.version() >= 2 {
            self.wl.shm.release();
        }
        // The parent commits once more without the subsurfaces.
        (self.parent.commit)();
        if let Err(e) = self.wl.conn.flush() {
            log::error!("surface: flush: {e}");
        }
        log::info!("surface: shut down");
    }

    /// Runs our queue's events (buffer releases) that Qt's thread has read.
    fn dispatch(&mut self) {
        if let Err(e) = self.queue.dispatch_pending(&mut self.state) {
            log::error!("surface: dispatch: {e}");
        }
        for s in &mut self.areas {
            s.buffers.retain(|(_, released)| !released.load(Ordering::Relaxed));
        }
    }

    /// Sends our commits, then asks Qt for the parent's commit that applies
    /// them (L6).
    fn commit_parent(&self) {
        if let Err(e) = self.wl.conn.flush() {
            log::error!("surface: flush: {e}");
        }
        (self.parent.commit)();
    }
}

impl Drop for Surfaces {
    fn drop(&mut self) {
        if !self.areas.is_empty() {
            self.shutdown();
        }
    }
}

impl Surface {
    fn new(wl: &Wl, parent: &WlSurface, name: &'static str, sync: bool) -> Surface {
        let qh = &wl.qh;
        let surface = wl.compositor.create_surface(qh, ());
        // No input: the mouse and keyboard reach Qt's window underneath.
        let region = wl.compositor.create_region(qh, ());
        surface.set_input_region(Some(&region));
        region.destroy();
        let subsurface = wl.subcompositor.get_subsurface(&surface, parent, qh, ());
        if sync {
            subsurface.set_sync();
        } else {
            subsurface.set_desync();
        }
        let viewport = wl.viewporter.get_viewport(&surface, qh, ());
        let colour = match (&wl.manager, wl.tag) {
            (Some(m), Tag::Parametric | Tag::WindowsScrgb) => Some(m.get_surface(&surface, qh, ())),
            _ => None,
        };
        // Applies the input region; no buffer yet: hidden. The tag comes with
        // each image.
        surface.commit();
        Surface {
            name,
            surface,
            subsurface,
            viewport,
            colour,
            declared: None,
            buffers: Vec::new(),
            buffer: (0, 0),
            area: None,
            image: None,
            placed: None,
        }
    }

    /// Copies `image` into a new `wl_shm` buffer 1:1 and attaches it; the
    /// caller places and commits.
    fn present(
        &mut self,
        wl: &Wl,
        queue: &mut EventQueue<State>,
        state: &mut State,
        image: &PreviewImage,
        display: &DisplayValues,
    ) -> Result<()> {
        let (w, h) = (image.width, image.height);
        let n = w as usize * h as usize * 4;
        if image.pixels.len() < n || w == 0 || h == 0 {
            return Err(anyhow!("the image has {} values, not {n}", image.pixels.len()));
        }
        let stride = w
            .checked_mul(BYTES_PER_PIXEL)
            .ok_or_else(|| anyhow!("the image is too wide"))?;
        let size = i32::try_from(stride as u64 * h as u64).context("the image is too large for a wl_shm pool")?;

        // As on Windows (W4): working values × SDR white / 80 nits, then to
        // half floats. Alpha is ignored, as on Windows: set to 1.
        let mut scaled = Vec::new();
        brightness::to_display(&image.pixels[..n], display, &mut scaled);
        for a in scaled.iter_mut().skip(3).step_by(4) {
            *a = 1.0;
        }
        self.tag(wl, queue, state, declared_peak_nits(&scaled))?;
        let mut halves = vec![f16::ZERO; n];
        halves.convert_from_f32_slice(&scaled);
        let mut bytes = Vec::with_capacity(n * 2);
        for v in &halves {
            bytes.extend_from_slice(&v.to_bits().to_le_bytes());
        }

        let mut file: File = tempfile::tempfile().context("a file for the wl_shm pool")?;
        file.write_all(&bytes).context("writing the wl_shm pool")?;
        let pool: WlShmPool = wl.shm.create_pool(file.as_fd(), size, &wl.qh, ());
        let released = Arc::new(AtomicBool::new(false));
        let buffer = pool.create_buffer(
            0,
            w as i32,
            h as i32,
            stride as i32,
            wl_shm::Format::Abgr16161616f,
            &wl.qh,
            released.clone(),
        );
        // The buffer keeps the memory; the pool and the file can go.
        pool.destroy();
        drop(file);

        self.surface.attach(Some(&buffer), 0, 0);
        self.surface.damage_buffer(0, 0, w as i32, h as i32);
        if self.buffer != (w, h) {
            log::info!(
                "surface {}: buffer {}×{} → {}×{} Abgr16161616f",
                self.name,
                self.buffer.0,
                self.buffer.1,
                w,
                h
            );
        }
        self.buffer = (w, h);
        self.buffers.push((buffer, released));
        Ok(())
    }

    /// Describes the surface's next image to the compositor (L2): scRGB whose
    /// brightest value is `peak` nits. Applies with the image's commit.
    fn tag(&mut self, wl: &Wl, queue: &mut EventQueue<State>, state: &mut State, peak: u32) -> Result<()> {
        let (Some(manager), Some(colour)) = (&wl.manager, &self.colour) else {
            return Ok(());
        };
        if self.declared == Some(peak) {
            return Ok(());
        }
        state.described = None;
        let description = if wl.tag == Tag::WindowsScrgb {
            manager.create_windows_scrgb(&wl.qh, ())
        } else {
            let c = manager.create_parametric_creator(&wl.qh, ());
            c.set_tf_named(TransferFunction::ExtLinear);
            c.set_primaries_named(Primaries::Srgb);
            // 1.0 = 80 nits; SDR white is 203 nits, as in Windows scRGB.
            c.set_luminances(0, SCRGB_WHITE_NITS as u32, display::SCRGB_REFERENCE_NITS as u32);
            // The colours and brightness the image may use beyond sRGB's.
            let [rx, ry, gx, gy, bx, by, wx, wy] = BT2020;
            c.set_mastering_display_primaries(rx, ry, gx, gy, bx, by, wx, wy);
            c.set_mastering_luminance(0, peak);
            c.set_max_cll(peak);
            c.create(&wl.qh, ())
        };
        for _ in 0..10 {
            if state.described.is_some() {
                break;
            }
            queue.roundtrip(state).context("roundtrip")?;
        }
        let answer = state.described.take();
        if let Some(Ok(())) = answer {
            colour.set_image_description(&description, RenderIntent::Perceptual);
            self.declared = Some(peak);
            log::info!("surface {}: tagged {:?}, the image's peak {peak} nits", self.name, wl.tag);
        }
        // The surface keeps what it was given; the object can go.
        description.destroy();
        match answer {
            Some(Ok(())) => Ok(()),
            Some(Err(why)) => Err(anyhow!("the image description failed: {why}")),
            None => Err(anyhow!("the image description: no answer")),
        }
    }

    /// Places the surface (position and viewport, both applied on the next
    /// commit): the image's size fitted into the area (shrunk only), centred.
    /// True if something changed (or `force`), so the caller commits.
    fn place(&mut self, scale: f64, frame: (i32, i32), force: bool) -> bool {
        let (Some(area), Some(_)) = (self.area, &self.image) else {
            return false;
        };
        let Some(p) = placement(area, self.buffer, scale, frame) else {
            return false;
        };
        if !force && self.placed == Some(p) {
            return false;
        }
        if self.placed.map(|q| (q.x, q.y, q.width, q.height, q.one_to_one))
            != Some((p.x, p.y, p.width, p.height, p.one_to_one))
        {
            let (_, _, aw, ah) = area;
            log::info!(
                "surface {}: area {aw}×{ah} → surface {}×{} logical at ({}, {}), scale {scale}, {}",
                self.name,
                p.width,
                p.height,
                p.x,
                p.y,
                if p.one_to_one {
                    format!(
                        "1:1 (buffer {}×{} of {}×{})",
                        p.source.2, p.source.3, self.buffer.0, self.buffer.1
                    )
                } else {
                    format!("stretched from {}×{} until the refit", self.buffer.0, self.buffer.1)
                }
            );
        }
        self.placed = Some(p);
        self.subsurface.set_position(p.x, p.y);
        let (sx, sy, sw, sh) = p.source;
        self.viewport.set_source(sx as f64, sy as f64, sw as f64, sh as f64);
        self.viewport.set_destination(p.width, p.height);
        true
    }

    /// Destroys this surface's objects, in the order of the brief (L9).
    fn destroy(self) {
        if let Some(c) = self.colour {
            c.destroy();
        }
        self.viewport.destroy();
        self.subsurface.destroy();
        self.surface.destroy();
        for (b, released) in self.buffers {
            if !released.load(Ordering::Relaxed) {
                b.destroy();
            }
        }
    }
}

/// Where a surface goes in the parent and which part of its buffer it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Placement {
    /// The position in the parent's surface, logical pixels.
    x: i32,
    y: i32,
    /// The viewport's destination, logical pixels.
    width: i32,
    height: i32,
    /// The viewport's source in buffer pixels: x, y, width, height.
    source: (u32, u32, u32, u32),
    /// The buffer is shown at its own size: one buffer pixel per device pixel.
    one_to_one: bool,
}

/// The surface for a buffer of `buffer` device pixels in `area` (device
/// pixels, relative to the window's content), at the window's `scale`, with
/// the content at `frame` (logical) in the parent surface.
///
/// The image is fitted into the area (shrunk only) and centred, as on
/// Windows. When it fits as it is (the image was made for this area), the
/// destination is the largest whole logical size whose device size, as the
/// compositor rounds it, isn't larger than the buffer, and the source is that
/// many buffer pixels, centred: 1:1, at most a pixel cropped per edge at a
/// fractional scale (and at scale 2 with an odd size). Otherwise (the old
/// image during a live resize) the whole buffer is stretched.
fn placement(area: (i32, i32, i32, i32), buffer: (u32, u32), scale: f64, frame: (i32, i32)) -> Option<Placement> {
    let (ax, ay, aw, ah) = area;
    let (bw, bh) = buffer;
    if bw == 0 || bh == 0 || scale.is_nan() || scale <= 0.0 {
        return None;
    }
    let fit = (aw.max(1) as f64 / bw as f64)
        .min(ah.max(1) as f64 / bh as f64)
        .min(1.0);
    let w = ((bw as f64 * fit).round() as i32).max(1);
    let h = ((bh as f64 * fit).round() as i32).max(1);
    let one_to_one = (w as u32, h as u32) == buffer;
    // Per axis: logical size, crop offset and cropped size in buffer pixels.
    let axis = |device: i32, buffer: u32| -> (i32, u32, u32) {
        if one_to_one {
            let logical = ((buffer as f64 / scale + 1e-6).floor() as i32).max(1);
            let covered = ((logical as f64 * scale).round() as u32).clamp(1, buffer);
            (logical, (buffer - covered) / 2, covered)
        } else {
            (((device as f64 / scale).round() as i32).max(1), 0, buffer)
        }
    };
    let (lw, sx, sw) = axis(w, bw);
    let (lh, sy, sh) = axis(h, bh);
    let dx = ax + (aw - w) / 2 + sx as i32;
    let dy = ay + (ah - h) / 2 + sy as i32;
    Some(Placement {
        x: (dx as f64 / scale).round() as i32 + frame.0,
        y: (dy as f64 / scale).round() as i32 + frame.1,
        width: lw,
        height: lh,
        source: (sx, sy, sw, sh),
        one_to_one,
    })
}

// ------------------------------------------------------------------ events

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // Globals that come and go later don't matter to a prototype.
    }
}

impl Dispatch<WpColorManagerV1, ()> for State {
    fn event(
        st: &mut Self,
        _: &WpColorManagerV1,
        e: wp_color_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match e {
            wp_color_manager_v1::Event::SupportedFeature { feature } => st.features.push(feature),
            wp_color_manager_v1::Event::Done => st.manager_done = true,
            _ => {}
        }
    }
}

impl Dispatch<WpImageDescriptionV1, ()> for State {
    fn event(
        st: &mut Self,
        _: &WpImageDescriptionV1,
        e: wp_image_description_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match e {
            // Version 3 sends only `ready2`; `ready` is version 1's.
            wp_image_description_v1::Event::Ready { .. } | wp_image_description_v1::Event::Ready2 { .. } => {
                st.described = Some(Ok(()))
            }
            wp_image_description_v1::Event::Failed { cause, msg } => st.described = Some(Err(format!("{cause:?}: {msg}"))),
            _ => {}
        }
    }
}

impl Dispatch<WlBuffer, Arc<AtomicBool>> for State {
    fn event(
        _: &mut Self,
        b: &WlBuffer,
        e: wl_buffer::Event,
        released: &Arc<AtomicBool>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = e {
            b.destroy();
            released.store(true, Ordering::Relaxed);
        }
    }
}

delegate_noop!(State: WlCompositor);
delegate_noop!(State: WlSubcompositor);
delegate_noop!(State: WlSubsurface);
delegate_noop!(State: WlRegion);
delegate_noop!(State: WlShmPool);
delegate_noop!(State: WpViewporter);
delegate_noop!(State: WpViewport);
delegate_noop!(State: WpColorManagementSurfaceV1);
delegate_noop!(State: WpImageDescriptionCreatorParamsV1);
// Formats (Task 1 found Abgr16161616f), and enter, leave and the preferred
// scale of our surfaces: the scale is the parent's.
delegate_noop!(State: ignore WlShm);
delegate_noop!(State: ignore WlSurface);

#[cfg(test)]
mod tests {
    use super::*;

    // KWin clamps a surface at its declared maximum, and at the reference
    // white if none is declared: the peak must cover the image's highlights.
    #[test]
    fn the_declared_peak_covers_an_hdr_images_highlights() {
        // 754 nits (S3's brightest pixel) in the green channel.
        let px = [0.5, 754.3 / 80.0, 0.1, 1.0, 1.0, 1.0, 1.0, 1.0];
        assert_eq!(declared_peak_nits(&px), 755);
    }

    #[test]
    fn an_sdr_images_declared_peak_is_the_reference_white() {
        assert_eq!(declared_peak_nits(&[2.5375, 2.5375, 2.5375, 1.0]), 203);
        assert_eq!(declared_peak_nits(&[0.0, -0.2, 0.1, 1.0]), 203);
    }

    #[test]
    fn the_declared_peak_ignores_alpha_and_values_that_make_no_sense() {
        assert_eq!(declared_peak_nits(&[1.0, 1.0, 1.0, 50.0]), 203);
        assert_eq!(declared_peak_nits(&[f32::NAN, 1.0, 1.0, 1.0]), 203);
        assert_eq!(declared_peak_nits(&[1.0e6, 1.0, 1.0, 1.0]), 10_000);
    }

    #[test]
    fn at_scale_2_an_even_image_is_1_to_1_and_centred() {
        let p = placement((16, 100, 1376, 1382), (1376, 774), 2.0, (0, 0)).unwrap();
        assert_eq!(
            p,
            Placement {
                x: 8,
                y: 202,
                width: 688,
                height: 387,
                source: (0, 0, 1376, 774),
                one_to_one: true
            }
        );
    }

    #[test]
    fn at_scale_2_an_odd_size_loses_one_pixel() {
        let p = placement((0, 0, 1375, 1000), (1375, 775), 2.0, (0, 0)).unwrap();
        assert!(p.one_to_one);
        assert_eq!((p.width, p.height), (687, 387));
        assert_eq!(p.source, (0, 0, 1374, 774));
    }

    #[test]
    fn at_150_percent_the_covered_device_pixels_never_exceed_the_buffer() {
        // From 2: one logical pixel is 1.5 device pixels, so a 1-pixel image
        // can't be 1:1 at 150 %.
        for size in 2..2000u32 {
            let p = placement((0, 0, 4000, 4000), (size, size), 1.5, (0, 0)).unwrap();
            assert!(p.one_to_one);
            let covered = (p.width as f64 * 1.5).round() as u32;
            assert!(covered <= size, "{size}: {covered}");
            assert!(size - p.source.2 <= 2, "{size}: source {:?}", p.source);
            assert_eq!(p.source.2, covered);
        }
    }

    #[test]
    fn at_scale_1_the_surface_is_the_image() {
        let p = placement((10, 20, 800, 600), (400, 300), 1.0, (0, 0)).unwrap();
        assert_eq!(
            p,
            Placement {
                x: 210,
                y: 170,
                width: 400,
                height: 300,
                source: (0, 0, 400, 300),
                one_to_one: true
            }
        );
    }

    #[test]
    fn during_a_resize_the_old_buffer_is_shrunk_into_the_area_never_enlarged() {
        let p = placement((0, 0, 1000, 1000), (2000, 1000), 2.0, (0, 0)).unwrap();
        assert!(!p.one_to_one);
        assert_eq!((p.width, p.height), (500, 250));
        assert_eq!(p.source, (0, 0, 2000, 1000));
        let p = placement((0, 0, 3000, 3000), (2000, 1000), 2.0, (0, 0)).unwrap();
        assert!(p.one_to_one);
        assert_eq!((p.width, p.height), (1000, 500));
    }

    #[test]
    fn the_frame_offsets_the_position() {
        let p = placement((0, 0, 400, 300), (400, 300), 1.0, (5, 30)).unwrap();
        assert_eq!((p.x, p.y), (5, 30));
    }

    #[test]
    fn no_buffer_no_placement() {
        assert_eq!(placement((0, 0, 400, 300), (0, 0), 2.0, (0, 0)), None);
    }
}
