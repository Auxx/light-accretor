//! The display's SDR white level, peak and HDR state on Windows, and the
//! events that say they changed (W3).
//!
//! Where each value comes from (the log names the API on every line):
//! - the SDR white level: `DisplayConfigGetDeviceInfo` with
//!   `DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL` (1000 = 80 nits), for the
//!   path whose source GDI name is the monitor's device name;
//! - the peak and HDR on or off: `IDXGIOutput6::GetDesc1` (`MaxLuminance`,
//!   `ColorSpace` G2084 = HDR on) of the output of the window's monitor;
//! - for comparison: `DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO` and
//!   WinRT `DisplayInformation::GetAdvancedColorInfo` (SDR white level, peak,
//!   kind), through `IDisplayInformationStaticsInterop::GetForWindow`.
//!
//! The changes arrive as messages to the Qt top-level window (the surfaces'
//! child windows get none of them), which [`Watcher`] subclasses, plus the
//! WinRT `AdvancedColorInfoChanged` event, plus a once-a-second poll that
//! says when it found a change that no event announced.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::sync::Arc;

use ::windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL,
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO,
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SDR_WHITE_LEVEL, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
    DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use ::windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use ::windows::Win32::Graphics::Dxgi::Common::{DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020, DXGI_COLOR_SPACE_TYPE};
use ::windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput6};
use ::windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFOEXW, MonitorFromWindow,
};
// (HMONITOR also names the DXGI output's monitor.)
use ::windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
    RoGetActivationFactory,
};
use ::windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use ::windows::Win32::UI::WindowsAndMessaging::{KillTimer, PostMessageW, SetTimer, WM_APP, WM_DPICHANGED, WM_TIMER};
use ::windows::core::{GUID, HRESULT, HSTRING, IInspectable, Interface};
use anyhow::{Context, Result, anyhow};

use crate::brightness::{DisplayValues, SCRGB_WHITE_NITS};

const WM_DISPLAYCHANGE: u32 = 0x007E;
const WM_SETTINGCHANGE: u32 = 0x001A;
const WM_DEVICECHANGE: u32 = 0x0219;
const WM_THEMECHANGED: u32 = 0x031A;
const WM_DWMCOMPOSITIONCHANGED: u32 = 0x031E;
const WM_DWMCOLORIZATIONCOLORCHANGED: u32 = 0x0320;
const WM_WINDOWPOSCHANGED: u32 = 0x0047;
/// Posted by the WinRT `AdvancedColorInfoChanged` handler (its own thread).
const WM_ADVANCED_COLOUR_INFO_CHANGED: u32 = WM_APP + 1;

/// The check after an event runs this long after the last one (events come in
/// bursts), and the poll runs every second.
const EVENT_TIMER: usize = 0x4C41;
const EVENT_DELAY_MS: u32 = 200;
const POLL_TIMER: usize = 0x4C42;
const POLL_MS: u32 = 1000;
const SUBCLASS_ID: usize = 0x4C41_0001;

// ---------------------------------------------------------------- reading

/// What was read, and from which APIs.
#[derive(Clone, Debug)]
pub struct Reading {
    pub values: DisplayValues,
    /// One line for the log: every value with the API it came from.
    pub sources: String,
}

/// The Windows Runtime's `IDisplayInformationStaticsInterop` (Windows 11
/// 24H2 and later; not in the `windows` crate, and the `interface` macro
/// needs the `windows-core` crate by name): its IID and the slot of
/// `GetForWindow` after IUnknown's three and IInspectable's three methods.
const IID_DISPLAY_INFORMATION_STATICS_INTEROP: GUID = GUID::from_u128(0x7449121C_382B_4705_8DA7_A795BA482013);
const GET_FOR_WINDOW_SLOT: usize = 6;
type GetForMonitorFn = unsafe extern "system" fn(*mut c_void, HMONITOR, *const GUID, *mut *mut c_void) -> HRESULT;
type GetForWindowFn = unsafe extern "system" fn(*mut c_void, HWND, *const GUID, *mut *mut c_void) -> HRESULT;

/// The values for the display that `window` is mostly on.
pub fn read(window: HWND) -> Result<Reading> {
    // SAFETY: plain Win32 calls with valid arguments and live interfaces.
    unsafe {
        let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if !GetMonitorInfoW(monitor, (&mut info as *mut MONITORINFOEXW).cast()).as_bool() {
            return Err(anyhow!("GetMonitorInfoW failed"));
        }
        let device = wide(&info.szDevice);

        // The peak and HDR on or off: DXGI.
        let (peak, colour_space, min_nits) = dxgi_output(monitor)?;
        let hdr = colour_space == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;

        // The SDR white level: the display configuration.
        let sdr_white = sdr_white_level(&device);
        let advanced = advanced_colour_info(&device);
        let winrt = winrt_info(window);

        let mut sdr_white_nits = match &sdr_white {
            Ok(n) => *n,
            Err(_) => winrt.as_ref().map(|w| w.sdr_white).unwrap_or(SCRGB_WHITE_NITS),
        };
        // A testing aid: pretend the SDR brightness slider is elsewhere, to see
        // gain map JPEGs at other headrooms without touching Settings.
        if let Some(n) = std::env::var("PREVIEW_SDR_WHITE_NITS")
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
        {
            sdr_white_nits = n;
        }
        let values = DisplayValues {
            sdr_white_nits,
            peak_nits: peak,
            hdr,
        };
        let sources = format!(
            "{device} | SDR white level {} [DisplayConfigGetDeviceInfo GET_SDR_WHITE_LEVEL] | peak {peak:.0} nits (min {min_nits:.2}), \
             {} [IDXGIOutput6::GetDesc1: MaxLuminance, ColorSpace {}] | {} [GET_ADVANCED_COLOR_INFO] | {} [WinRT AdvancedColorInfo] \
             → headroom {:.2}×, scRGB scale {:.3}",
            match &sdr_white {
                Ok(n) => format!("{n:.0} nits"),
                Err(e) => format!("unavailable ({e})"),
            },
            if hdr { "HDR on" } else { "HDR off" },
            colour_space.0,
            advanced.unwrap_or_else(|e| format!("unavailable ({e})")),
            match &winrt {
                Ok(w) => format!(
                    "kind {}, SDR white {:.0} nits, peak {:.0} nits, min {:.2}",
                    w.kind, w.sdr_white, w.peak, w.min
                ),
                Err(e) => format!("unavailable ({e:#})"),
            },
            values.headroom(),
            values.scrgb_scale(),
        );
        Ok(Reading { values, sources })
    }
}

/// The peak (`MaxLuminance`), colour space and minimum luminance of the DXGI
/// output of `monitor`.
unsafe fn dxgi_output(monitor: HMONITOR) -> Result<(f64, DXGI_COLOR_SPACE_TYPE, f64)> {
    // A new factory each time: an old one stops enumerating after a change.
    // SAFETY: COM calls on live interfaces.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().context("CreateDXGIFactory1")?;
        let mut a = 0;
        while let Ok(adapter) = factory.EnumAdapters1(a) {
            let mut o = 0;
            while let Ok(output) = adapter.EnumOutputs(o) {
                if let Ok(d) = output.cast::<IDXGIOutput6>().and_then(|o| o.GetDesc1())
                    && d.Monitor == monitor
                {
                    return Ok((d.MaxLuminance as f64, d.ColorSpace, d.MinLuminance as f64));
                }
                o += 1;
            }
            a += 1;
        }
    }
    Err(anyhow!("no DXGI output for the window's monitor"))
}

/// The display configuration's path whose source's GDI name is `device`:
/// (the source's and the target's adapter and id).
unsafe fn path_of(device: &str) -> Result<DISPLAYCONFIG_PATH_INFO> {
    // SAFETY: the buffers have the sizes the system asked for.
    unsafe {
        let (mut paths, mut modes) = (0u32, 0u32);
        GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes)
            .ok()
            .context("GetDisplayConfigBufferSizes")?;
        let mut path_buf = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
        let mut mode_buf = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut paths,
            path_buf.as_mut_ptr(),
            &mut modes,
            mode_buf.as_mut_ptr(),
            None,
        )
        .ok()
        .context("QueryDisplayConfig")?;
        for path in &path_buf[..paths as usize] {
            let mut name = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            name.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                adapterId: path.sourceInfo.adapterId,
                id: path.sourceInfo.id,
            };
            if DisplayConfigGetDeviceInfo(&mut name.header) == 0 && wide(&name.viewGdiDeviceName) == device {
                return Ok(*path);
            }
        }
    }
    Err(anyhow!("no active display path for {device}"))
}

/// The SDR white level in nits (`SDRWhiteLevel` is in units where 1000 = 80).
unsafe fn sdr_white_level(device: &str) -> Result<f64> {
    // SAFETY: as `path_of`.
    unsafe {
        let path = path_of(device)?;
        let mut level = DISPLAYCONFIG_SDR_WHITE_LEVEL::default();
        level.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL,
            size: size_of::<DISPLAYCONFIG_SDR_WHITE_LEVEL>() as u32,
            adapterId: path.targetInfo.adapterId,
            id: path.targetInfo.id,
        };
        let status = DisplayConfigGetDeviceInfo(&mut level.header);
        if status != 0 {
            return Err(anyhow!("DisplayConfigGetDeviceInfo error {status}"));
        }
        Ok(level.SDRWhiteLevel as f64 / 1000.0 * SCRGB_WHITE_NITS)
    }
}

/// The advanced colour state of the display configuration, as text.
unsafe fn advanced_colour_info(device: &str) -> Result<String> {
    // SAFETY: as `path_of`.
    unsafe {
        let path = path_of(device)?;
        let mut info = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO::default();
        info.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
            size: size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32,
            adapterId: path.targetInfo.adapterId,
            id: path.targetInfo.id,
        };
        let status = DisplayConfigGetDeviceInfo(&mut info.header);
        if status != 0 {
            return Err(anyhow!("DisplayConfigGetDeviceInfo error {status}"));
        }
        let v = info.Anonymous.value;
        Ok(format!(
            "advanced colour: supported {}, enabled {}, wide colour enforced {}, force disabled {} (bits {v:#x}), {} bit",
            v & 1,
            (v >> 1) & 1,
            (v >> 2) & 1,
            (v >> 3) & 1,
            info.bitsPerColorChannel
        ))
    }
}

struct WinRtInfo {
    kind: String,
    sdr_white: f64,
    peak: f64,
    min: f64,
}

/// `DisplayInformation::GetAdvancedColorInfo` for the window.
fn winrt_info(window: HWND) -> Result<WinRtInfo> {
    let info = winrt_display_information(window)?;
    let info = info.GetAdvancedColorInfo().context("GetAdvancedColorInfo")?;
    Ok(WinRtInfo {
        kind: format!("{:?}", info.CurrentAdvancedColorKind()?),
        sdr_white: info.SdrWhiteLevelInNits()? as f64,
        peak: info.MaxLuminanceInNits()? as f64,
        min: info.MinLuminanceInNits()? as f64,
    })
}

fn winrt_display_information(window: HWND) -> Result<::windows::Graphics::Display::DisplayInformation> {
    // SAFETY: COM calls on a live factory; `out` receives an owned interface.
    unsafe {
        let factory: IInspectable =
            RoGetActivationFactory(&HSTRING::from("Windows.Graphics.Display.DisplayInformation"))
                .context("RoGetActivationFactory(DisplayInformation)")?;
        let mut raw = std::ptr::null_mut();
        factory
            .query(&IID_DISPLAY_INFORMATION_STATICS_INTEROP, &mut raw)
            .ok()
            .context("IDisplayInformationStaticsInterop (needs Windows 11 24H2)")?;
        // Released when it drops.
        let interop = ::windows::core::IUnknown::from_raw(raw);
        let vtable = *(raw as *const *const usize);
        let get_for_window: GetForWindowFn = std::mem::transmute(*vtable.add(GET_FOR_WINDOW_SLOT));
        let mut out = std::ptr::null_mut();
        let iid = ::windows::Graphics::Display::DisplayInformation::IID;
        let hr = get_for_window(raw, window, &iid, &mut out);
        if hr.is_err() {
            // On this machine `GetForWindow` answers E_NOTIMPL for Qt's
            // window; `GetForMonitor` works.
            let get_for_monitor: GetForMonitorFn = std::mem::transmute(*vtable.add(GET_FOR_WINDOW_SLOT + 1));
            let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
            let hr2 = get_for_monitor(raw, monitor, &iid, &mut out);
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| log::info!("display: WinRT GetForWindow {hr:?}, GetForMonitor {hr2:?}"));
            hr2.ok().context("GetForWindow and GetForMonitor")?;
        }
        drop(interop);
        Ok(::windows::core::Type::from_abi(out)?)
    }
}

// ---------------------------------------------------------------- watching

/// What the watcher tells its owner (on the GUI thread, from the window's
/// message handling): why it looked, and what it read after a change.
pub type Notify = Arc<dyn Fn(String, Reading) + Send + Sync>;

struct Inner {
    notify: Notify,
    last: RefCell<Option<DisplayValues>>,
    monitor: Cell<isize>,
    /// Events since the last check.
    events: RefCell<Vec<String>>,
}

/// Subclasses the Qt top-level window and tells when the display values
/// change.
pub struct Watcher {
    window: HWND,
    inner: *mut Inner,
    winrt: Option<(::windows::Graphics::Display::DisplayInformation, i64)>,
    /// Kept for the WinRT event; dropped last.
    _queue: Option<::windows::System::DispatcherQueueController>,
}

impl Watcher {
    /// Starts watching `window` (Qt's top-level window, on this thread).
    /// `initial` is the reading the owner already has.
    pub fn start(window: HWND, initial: &Reading, notify: Notify) -> Result<Watcher> {
        let inner = Box::into_raw(Box::new(Inner {
            notify,
            last: RefCell::new(Some(initial.values)),
            // SAFETY: a plain call.
            monitor: Cell::new(unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) }.0 as isize),
            events: RefCell::new(Vec::new()),
        }));
        // SAFETY: the subclass is removed (and `inner` freed) in `Drop`, before
        // the window goes (`shutdown` runs from `onClosing`).
        unsafe {
            if !SetWindowSubclass(window, Some(subclass_proc), SUBCLASS_ID, inner as usize).as_bool() {
                drop(Box::from_raw(inner));
                return Err(anyhow!("SetWindowSubclass failed"));
            }
            SetTimer(Some(window), POLL_TIMER, POLL_MS, None);
        }

        // The WinRT event: on its own thread, so it only posts a message. It
        // needs a DispatcherQueue on this thread (Qt's message loop runs it).
        let hwnd_value = window.0 as isize;
        // SAFETY: a plain call.
        let queue = unsafe {
            CreateDispatcherQueueController(DispatcherQueueOptions {
                dwSize: size_of::<DispatcherQueueOptions>() as u32,
                threadType: DQTYPE_THREAD_CURRENT,
                apartmentType: DQTAT_COM_NONE,
            })
        };
        if let Err(e) = &queue {
            log::warn!("display: no DispatcherQueue on the GUI thread: {e}");
        }
        let winrt = winrt_display_information(window).and_then(|info| {
            let handler = ::windows::Foundation::TypedEventHandler::<
                ::windows::Graphics::Display::DisplayInformation,
                IInspectable,
            >::new(move |sender, _| {
                let detail = sender
                    .as_ref()
                    .and_then(|s| s.GetAdvancedColorInfo().ok())
                    .map(|i| {
                        format!(
                            "kind {:?}, SDR white {:.0} nits, peak {:.0} nits",
                            i.CurrentAdvancedColorKind().ok(),
                            i.SdrWhiteLevelInNits().unwrap_or_default(),
                            i.MaxLuminanceInNits().unwrap_or_default()
                        )
                    })
                    .unwrap_or_default();
                log::info!("display event: WinRT AdvancedColorInfoChanged ({detail})");
                // SAFETY: PostMessageW may be called from any thread.
                unsafe {
                    let _ = PostMessageW(
                        Some(HWND(hwnd_value as *mut _)),
                        WM_ADVANCED_COLOUR_INFO_CHANGED,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
                Ok(())
            });
            let token = info.AdvancedColorInfoChanged(&handler)?;
            Ok((info, token))
        });
        let winrt = match winrt {
            Ok(w) => {
                log::info!("display: subscribed to WinRT AdvancedColorInfoChanged");
                Some(w)
            }
            Err(e) => {
                log::warn!("display: no WinRT AdvancedColorInfoChanged: {e:#}");
                None
            }
        };
        log::info!(
            "display: watching for WM_DISPLAYCHANGE, WM_SETTINGCHANGE, WM_DPICHANGED, WM_THEMECHANGED, WM_DWMCOMPOSITIONCHANGED, \
             WM_DWMCOLORIZATIONCOLORCHANGED, WM_DEVICECHANGE, a change of monitor on WM_WINDOWPOSCHANGED, the WinRT event, and \
             a {POLL_MS} ms poll"
        );
        Ok(Watcher {
            window,
            inner,
            winrt,
            _queue: queue.ok(),
        })
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        if let Some((info, token)) = self.winrt.take() {
            let _ = info.RemoveAdvancedColorInfoChanged(token);
        }
        // SAFETY: undoes `start` on the same thread; `inner` is freed once.
        unsafe {
            let _ = KillTimer(Some(self.window), POLL_TIMER);
            let _ = KillTimer(Some(self.window), EVENT_TIMER);
            let _ = RemoveWindowSubclass(self.window, Some(subclass_proc), SUBCLASS_ID);
            drop(Box::from_raw(self.inner));
        }
    }
}

unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    data: usize,
) -> LRESULT {
    // SAFETY: `data` is the `Inner` that `Watcher::start` made; it outlives
    // the subclass.
    let inner = unsafe { &*(data as *const Inner) };
    let event = match msg {
        WM_DISPLAYCHANGE => Some(format!(
            "WM_DISPLAYCHANGE ({} bit, {}×{})",
            wparam.0,
            lparam.0 & 0xFFFF,
            (lparam.0 >> 16) & 0xFFFF
        )),
        WM_SETTINGCHANGE => {
            // For a named setting `wParam` is 0 and `lParam` the name.
            let name = if wparam.0 == 0 && lparam.0 != 0 {
                // SAFETY: the system passes a NUL-terminated string.
                unsafe {
                    ::windows::core::PCWSTR(lparam.0 as *const u16)
                        .to_string()
                        .unwrap_or_default()
                }
            } else {
                String::new()
            };
            Some(format!("WM_SETTINGCHANGE (wParam {:#x}, {name:?})", wparam.0))
        }
        WM_DPICHANGED => Some(format!("WM_DPICHANGED ({} dpi)", wparam.0 & 0xFFFF)),
        WM_THEMECHANGED => Some("WM_THEMECHANGED".into()),
        WM_DWMCOMPOSITIONCHANGED => Some("WM_DWMCOMPOSITIONCHANGED".into()),
        WM_DWMCOLORIZATIONCOLORCHANGED => Some("WM_DWMCOLORIZATIONCOLORCHANGED".into()),
        WM_DEVICECHANGE => Some(format!("WM_DEVICECHANGE (wParam {:#x})", wparam.0)),
        WM_ADVANCED_COLOUR_INFO_CHANGED => Some("WinRT AdvancedColorInfoChanged".into()),
        WM_WINDOWPOSCHANGED => {
            // Moves are frequent; only a move to another monitor counts.
            // SAFETY: a plain call.
            let now = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) }.0 as isize;
            if now != inner.monitor.replace(now) {
                Some(format!("WM_WINDOWPOSCHANGED: another monitor ({now:#x})"))
            } else {
                None
            }
        }
        WM_TIMER if wparam.0 == EVENT_TIMER || wparam.0 == POLL_TIMER => {
            // SAFETY: our own timer.
            unsafe {
                let _ = KillTimer(Some(hwnd), EVENT_TIMER);
            }
            check(hwnd, inner, wparam.0 == POLL_TIMER);
            return LRESULT(0);
        }
        _ => None,
    };
    if let Some(event) = event {
        log::info!("display event: {event}");
        inner.events.borrow_mut().push(event);
        // SAFETY: our own window.
        unsafe {
            SetTimer(Some(hwnd), EVENT_TIMER, EVENT_DELAY_MS, None);
        }
    }
    // SAFETY: passes the message on.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// Reads the values; tells the owner if they changed since the last check.
fn check(hwnd: HWND, inner: &Inner, poll: bool) {
    let events: Vec<String> = inner.events.borrow_mut().drain(..).collect();
    let reading = match read(hwnd) {
        Ok(r) => r,
        Err(e) => {
            if !poll {
                log::warn!("display: reading after {events:?} failed: {e:#}");
            }
            return;
        }
    };
    if *inner.last.borrow() == Some(reading.values) {
        if !events.is_empty() {
            log::info!("display: no change after {}", events.join(", "));
        }
        return;
    }
    inner.last.replace(Some(reading.values));
    let why = if events.is_empty() {
        "the poll alone (no event came before)".to_string()
    } else {
        events.join(", ")
    };
    log::info!("display: changed, found by {why}");
    (inner.notify)(why, reading);
}

fn wide(s: &[u16]) -> String {
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..end])
}
