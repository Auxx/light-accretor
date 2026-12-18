//! The native surface of a preview area on Windows (W1, W2, W7).
//!
//! Each area gets a plain Win32 child window of the Qt top-level window, with
//! its own flip-model DXGI swapchain: `R16G16B16A16_FLOAT` in scRGB
//! (`DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709`), so 1.0 is 80 nits and values
//! above 1.0 are HDR. The images are scaled by the display's SDR white level
//! (`crate::brightness`, W4) when they are drawn.
//!
//! The child window covers the image only, not the whole area (my call): the
//! swapchain's buffers are the image's size, and the window is placed centred
//! in the area at the image's size, so DWM shows it 1:1. While the layout
//! moves, the window is placed at the old image's size fitted into the new
//! area (shrunk only, never enlarged) and DWM stretches the buffers to it
//! (`DXGI_SCALING_STRETCH`): a live resize costs a `SetWindowPos` and no GPU
//! work. When the refitted image arrives, the buffers take its size again.

use std::sync::{Arc, Once};

use ::windows::Win32::Foundation::{HMODULE, HWND, LPARAM, LRESULT, WPARAM};
use ::windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use ::windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_FLAG, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use ::windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
    DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020, DXGI_COLOR_SPACE_TYPE, DXGI_FORMAT_R16G16B16A16_FLOAT,
    DXGI_SAMPLE_DESC,
};
use ::windows::Win32::Graphics::Dxgi::{
    DXGI_MWA_NO_ALT_ENTER, DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_COLOR_SPACE_SUPPORT_FLAG_PRESENT,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT,
    IDXGIAdapter, IDXGIAdapter1, IDXGIDevice, IDXGIFactory2, IDXGIOutput, IDXGIOutput6, IDXGISwapChain3,
};
use ::windows::Win32::System::LibraryLoader::GetModuleHandleW;
use ::windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, HTTRANSPARENT, HWND_TOP, RegisterClassW, SW_HIDE, SWP_NOACTIVATE,
    SWP_SHOWWINDOW, SetWindowPos, ShowWindow, WINDOW_EX_STYLE, WM_ERASEBKGND, WM_NCHITTEST, WNDCLASSW, WS_CHILD,
    WS_CLIPSIBLINGS,
};
use ::windows::core::{Interface, PCWSTR, w};
use anyhow::{Context, Result, anyhow};
use half::f16;
use half::slice::HalfFloatSliceExt;

use super::display::{self, Notify, Watcher};
use crate::brightness::{self, DisplayValues};
use crate::images::PreviewImage;

const CLASS: PCWSTR = w!("LightAccretorPreviewSurface");

/// The pixel format and colour space of the swapchains (W2): scRGB.
const FORMAT: ::windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_FLOAT;
const COLOUR_SPACE: DXGI_COLOR_SPACE_TYPE = DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709;
const BUFFERS: u32 = 2;

/// The surface is transparent to the mouse: input over it goes to the Qt
/// window underneath (same thread), so Qt's mouse areas and menus work over
/// the image (as in Kinoteka). It never erases its background: the swapchain
/// covers it, and a GDI erase would flicker.
unsafe extern "system" fn wnd_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_ERASEBKGND => LRESULT(1),
        _ => unsafe { DefWindowProcW(h, m, w, l) },
    }
}

/// The two areas' surfaces and the Direct3D 11 device they share. Lives on
/// the GUI thread, which owns the windows.
pub struct Surfaces {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    factory: IDXGIFactory2,
    // The watcher goes before the windows (fields drop in order).
    watcher: Option<Watcher>,
    /// What the display the window is on shows (W3): scales the images.
    display: DisplayValues,
    areas: Vec<Surface>,
}

struct Surface {
    name: &'static str,
    hwnd: HWND,
    swapchain: Option<IDXGISwapChain3>,
    /// The swapchain's buffer size: the shown image's size.
    buffer: (u32, u32),
    /// The area in device pixels, relative to the top-level window.
    area: Option<(i32, i32, i32, i32)>,
    image: Option<Arc<PreviewImage>>,
    /// The window's current rectangle, to skip `SetWindowPos` when nothing moved.
    placed: Option<(i32, i32, i32, i32)>,
    /// The last display description logged, to log it again only on a change.
    output: String,
}

impl Surfaces {
    /// Creates the device and one hidden child window per area under the
    /// top-level window `parent`.
    pub fn new(parent: u64, names: &[&'static str], notify: Notify) -> Result<Surfaces> {
        let (device, context) = create_device()?;
        // W3: the display values of the window's monitor, and the watcher.
        let top = HWND(parent as *mut _);
        let (display, watcher) = match display::read(top) {
            Ok(reading) => {
                log::info!("display: {}", reading.sources);
                let watcher = match Watcher::start(top, &reading, notify) {
                    Ok(w) => Some(w),
                    Err(e) => {
                        log::error!("display: no watcher: {e:#}");
                        None
                    }
                };
                (reading.values, watcher)
            }
            Err(e) => {
                log::error!("display: {e:#}; assuming an SDR display");
                (DisplayValues::SDR, None)
            }
        };
        // SAFETY: COM calls on live interfaces.
        let factory: IDXGIFactory2 = unsafe {
            let adapter: IDXGIAdapter = device.cast::<IDXGIDevice>()?.GetAdapter()?;
            if let Ok(desc) = adapter.cast::<IDXGIAdapter1>().and_then(|a| a.GetDesc1()) {
                log::info!("surface: Direct3D 11 on {}", wide(&desc.Description));
            }
            adapter.GetParent()?
        };
        let mut areas = Vec::new();
        for &name in names {
            let hwnd = create_window(parent)?;
            areas.push(Surface {
                name,
                hwnd,
                swapchain: None,
                buffer: (0, 0),
                area: None,
                image: None,
                placed: None,
                output: String::new(),
            });
        }
        Ok(Surfaces {
            device,
            context,
            factory,
            watcher,
            display,
            areas,
        })
    }

    /// The display values now in use.
    pub fn display(&self) -> DisplayValues {
        self.display
    }

    /// The display's values changed (W3, W4): draws the current images again
    /// with the new scale. No refit is needed for a new SDR white level.
    pub fn set_display(&mut self, display: DisplayValues) {
        self.display = display;
        for s in &mut self.areas {
            let Some(image) = s.image.clone() else {
                continue;
            };
            if let Err(e) = s.present(&self.device, &self.context, &self.factory, &image, &self.display) {
                log::error!("surface {}: {e:#}", s.name);
            } else {
                log::info!("surface {}: redrawn at scRGB scale {:.3}", s.name, self.display.scrgb_scale());
            }
        }
    }

    /// The area `index` moved or changed size (device pixels, relative to the
    /// top-level window).
    pub fn set_area(&mut self, index: usize, rect: (i32, i32, i32, i32)) {
        let Some(s) = self.areas.get_mut(index) else {
            return;
        };
        if s.area == Some(rect) {
            return;
        }
        s.area = Some(rect);
        s.place();
    }

    /// Shows `image` in area `index`, or hides the surface without one.
    pub fn show(&mut self, index: usize, image: Option<Arc<PreviewImage>>) {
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
        let Some(image) = s.image.clone() else {
            log::info!("surface {}: no image, hidden", s.name);
            // SAFETY: our own window.
            unsafe {
                let _ = ShowWindow(s.hwnd, SW_HIDE);
            }
            s.placed = None;
            return;
        };
        if let Err(e) = s.present(&self.device, &self.context, &self.factory, &image, &self.display) {
            log::error!("surface {}: {e:#}", s.name);
            return;
        }
        s.place();
        s.log_output();
    }

    /// Releases the swapchains, then destroys the windows. Runs before Qt
    /// destroys the top-level window (Kinoteka, problem 5).
    pub fn shutdown(&mut self) {
        self.watcher = None;
        for s in self.areas.drain(..) {
            drop(s);
        }
        log::info!("surface: shut down");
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
    /// Copies `image` into the back buffer 1:1 and presents it, creating or
    /// resizing the swapchain to the image's size first.
    fn present(
        &mut self,
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        factory: &IDXGIFactory2,
        image: &PreviewImage,
        display: &DisplayValues,
    ) -> Result<()> {
        let size = (image.width, image.height);
        // SAFETY: COM calls on live interfaces; the upload reads `pixels`,
        // which holds width × height × 4 values.
        unsafe {
            match &self.swapchain {
                None => {
                    self.swapchain = Some(self.create_swapchain(device, factory, size)?);
                }
                Some(sc) if self.buffer != size => {
                    sc.ResizeBuffers(BUFFERS, size.0, size.1, FORMAT, DXGI_SWAP_CHAIN_FLAG(0))
                        .context("ResizeBuffers")?;
                    log::info!(
                        "surface {}: buffers {}×{} → {}×{}",
                        self.name,
                        self.buffer.0,
                        self.buffer.1,
                        size.0,
                        size.1
                    );
                }
                Some(_) => {}
            }
            self.buffer = size;
            let sc = self.swapchain.as_ref().ok_or_else(|| anyhow!("no swapchain"))?;

            let n = image.width as usize * image.height as usize * 4;
            if image.pixels.len() < n {
                return Err(anyhow!("the image has {} values, not {n}", image.pixels.len()));
            }
            // W4: working values × SDR white / 80 nits, then to half floats.
            let mut scaled = Vec::new();
            brightness::to_display(&image.pixels[..n], display, &mut scaled);
            let mut halves = vec![f16::ZERO; n];
            halves.convert_from_f32_slice(&scaled);
            let back: ID3D11Texture2D = sc.GetBuffer(0).context("GetBuffer")?;
            context.UpdateSubresource(&back, 0, None, halves.as_ptr().cast(), image.width * 8, 0);
            drop(back);
            sc.Present(1, DXGI_PRESENT(0)).ok().context("Present")?;
        }
        Ok(())
    }

    /// The flip-model scRGB swapchain of this surface's window (W2).
    fn create_swapchain(
        &self,
        device: &ID3D11Device,
        factory: &IDXGIFactory2,
        (width, height): (u32, u32),
    ) -> Result<IDXGISwapChain3> {
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: width,
            Height: height,
            Format: FORMAT,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: BUFFERS,
            // DWM stretches the buffers to the window while the layout moves.
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            ..Default::default()
        };
        // SAFETY: a live device and our own window.
        unsafe {
            let sc1 = factory
                .CreateSwapChainForHwnd(device, self.hwnd, &desc, None, None::<&IDXGIOutput>)
                .context("CreateSwapChainForHwnd")?;
            let _ = factory.MakeWindowAssociation(self.hwnd, DXGI_MWA_NO_ALT_ENTER);
            let sc: IDXGISwapChain3 = sc1.cast().context("IDXGISwapChain3")?;
            let support = |cs| {
                sc.CheckColorSpaceSupport(cs)
                    .map_or_else(|e| format!("error {e}"), |f| format!("{f:#x}"))
            };
            log::info!(
                "surface {}: swapchain {}×{} R16G16B16A16_FLOAT, flip discard, {BUFFERS} buffers; \
                 CheckColorSpaceSupport scRGB (G10 P709) {}, HDR10 (G2084 P2020) {}, sRGB (G22 P709) {}",
                self.name,
                width,
                height,
                support(COLOUR_SPACE),
                support(DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020),
                support(DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709),
            );
            let flags = sc.CheckColorSpaceSupport(COLOUR_SPACE).unwrap_or(0);
            if flags & DXGI_SWAP_CHAIN_COLOR_SPACE_SUPPORT_FLAG_PRESENT.0 as u32 == 0 {
                log::warn!("surface {}: scRGB is not supported for presenting", self.name);
            }
            match sc.SetColorSpace1(COLOUR_SPACE) {
                Ok(()) => log::info!("surface {}: SetColorSpace1(scRGB) succeeded", self.name),
                Err(e) => log::error!("surface {}: SetColorSpace1(scRGB) failed: {e}", self.name),
            }
            Ok(sc)
        }
    }

    /// Places the window: the image's size fitted into the area (shrunk
    /// only), centred. 1:1 when the image was made for this area's size.
    fn place(&mut self) {
        let (Some((ax, ay, aw, ah)), Some(_)) = (self.area, &self.image) else {
            return;
        };
        let (bw, bh) = self.buffer;
        if bw == 0 || bh == 0 {
            return;
        }
        let scale = (aw.max(1) as f64 / bw as f64)
            .min(ah.max(1) as f64 / bh as f64)
            .min(1.0);
        let w = ((bw as f64 * scale).round() as i32).max(1);
        let h = ((bh as f64 * scale).round() as i32).max(1);
        let rect = (ax + (aw - w) / 2, ay + (ah - h) / 2, w, h);
        if self.placed == Some(rect) {
            return;
        }
        let first = self.placed.is_none();
        self.placed = Some(rect);
        log::info!(
            "surface {}: area {aw}×{ah} at ({ax}, {ay}) → window {w}×{h} at ({}, {}), {}",
            self.name,
            rect.0,
            rect.1,
            if (w as u32, h as u32) == self.buffer {
                "1:1".to_string()
            } else {
                format!("stretched from {bw}×{bh} until the refit")
            }
        );
        // SAFETY: our own window.
        unsafe {
            let flags = if first {
                SWP_NOACTIVATE | SWP_SHOWWINDOW
            } else {
                SWP_NOACTIVATE
            };
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOP), rect.0, rect.1, w, h, flags);
        }
    }

    /// Logs the display the surface is on (its colour space says whether
    /// Windows HDR is on), when it changes.
    fn log_output(&mut self) {
        let Some(sc) = &self.swapchain else {
            return;
        };
        // SAFETY: COM calls on a live swapchain.
        let text = unsafe {
            match sc
                .GetContainingOutput()
                .and_then(|o| o.cast::<IDXGIOutput6>())
                .and_then(|o| o.GetDesc1())
            {
                Ok(d) => format!(
                    "{}: colour space {}, {} bit, luminance {:.1}–{:.0} nits (full frame {:.0})",
                    wide(&d.DeviceName),
                    colour_space_name(d.ColorSpace),
                    d.BitsPerColor,
                    d.MinLuminance,
                    d.MaxLuminance,
                    d.MaxFullFrameLuminance
                ),
                Err(e) => format!("unknown ({e})"),
            }
        };
        if text != self.output {
            log::info!("surface {}: display {text}", self.name);
            self.output = text;
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // The swapchain goes before its window.
        self.swapchain = None;
        // SAFETY: our own window, destroyed once.
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn create_device() -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let mut device = None;
    let mut context = None;
    // SAFETY: out-pointers to locals.
    unsafe {
        D3D11CreateDevice(
            None::<&IDXGIAdapter>,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_FLAG(0),
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
        .context("D3D11CreateDevice")?;
    }
    Ok((
        device.ok_or_else(|| anyhow!("no Direct3D 11 device"))?,
        context.ok_or_else(|| anyhow!("no Direct3D 11 context"))?,
    ))
}

/// A hidden child window of `parent`; shown once it has an image.
fn create_window(parent: u64) -> Result<HWND> {
    static REGISTER: Once = Once::new();
    // SAFETY: plain Win32 calls with valid arguments.
    unsafe {
        let instance = GetModuleHandleW(None).context("GetModuleHandleW")?;
        REGISTER.call_once(|| {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wnd_proc),
                hInstance: instance.into(),
                lpszClassName: CLASS,
                // No background brush: nothing is painted with GDI.
                ..Default::default()
            };
            RegisterClassW(&wc);
        });
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            w!(""),
            WS_CHILD | WS_CLIPSIBLINGS,
            0,
            0,
            1,
            1,
            Some(HWND(parent as *mut _)),
            None,
            Some(instance.into()),
            None,
        )
        .context("CreateWindowExW")
    }
}

fn wide(s: &[u16]) -> String {
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..end])
}

fn colour_space_name(cs: DXGI_COLOR_SPACE_TYPE) -> String {
    match cs {
        DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709 => "sRGB (G22 P709, SDR: Windows HDR off)".into(),
        DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020 => "HDR10 (G2084 P2020: Windows HDR on)".into(),
        DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709 => "scRGB (G10 P709)".into(),
        other => format!("{}", other.0),
    }
}
