//! The `Preview` QML element: the window's state (profiles, descriptions,
//! status) and the commands from QML; the images are made by
//! [`crate::images::Worker`] off the GUI thread.

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qstringlist.h");
        type QStringList = cxx_qt_lib::QStringList;

        include!("cxx-qt-lib/qqmlapplicationengine.h");
        type QQmlApplicationEngine = cxx_qt_lib::QQmlApplicationEngine;

        include!("helpers.h");
        type QQuickItem;
        /// The native window ID of `item`'s top-level window, or 0.
        ///
        /// # Safety
        ///
        /// `item` must be null or point to a live `QQuickItem`.
        unsafe fn preview_window_id(item: *mut QQuickItem) -> u64;
        /// Selects the Qt Quick Controls style; call before loading QML.
        fn preview_set_quick_style(name: &QString);
        /// True if `engine` has created a root object: its last load worked.
        fn preview_engine_loaded(engine: &QQmlApplicationEngine) -> bool;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        /// The names of the saved profiles.
        #[qproperty(QStringList, profiles)]
        /// The names of the chosen profile's outputs.
        #[qproperty(QStringList, outputs)]
        #[qproperty(i32, profile_index)]
        #[qproperty(i32, output_index)]
        /// The status line, and whether it is an error.
        #[qproperty(QString, status)]
        #[qproperty(bool, is_error)]
        #[qproperty(bool, busy)]
        /// What the areas show about the source image and the result.
        #[qproperty(QString, source_info)]
        #[qproperty(QString, result_info)]
        /// Counts the images made: Task 2 redraws when it changes.
        #[qproperty(i32, images_changed)]
        type Preview = super::PreviewRust;

        /// Applies the command line and starts the worker.
        #[qinvokable]
        fn start(self: Pin<&mut Preview>);

        /// Opens a `file:` URL from the file dialog.
        #[qinvokable]
        fn open_file_url(self: Pin<&mut Preview>, url: &QString);

        #[qinvokable]
        fn select_profile(self: Pin<&mut Preview>, index: i32);

        #[qinvokable]
        fn select_output(self: Pin<&mut Preview>, index: i32);

        /// An area's size in device pixels: 0 the source image's, 1 the
        /// result's.
        #[qinvokable]
        fn set_area_size(self: Pin<&mut Preview>, area: i32, width: i32, height: i32);

        /// Creates the native surfaces of the areas in `item`'s window
        /// (Task 2; Windows only for now).
        #[qinvokable]
        unsafe fn attach_surfaces(self: Pin<&mut Preview>, item: *mut QQuickItem);

        /// An area's place in device pixels, relative to the window.
        #[qinvokable]
        fn set_area_geometry(self: Pin<&mut Preview>, area: i32, x: i32, y: i32, width: i32, height: i32);

        /// Releases the native surfaces while the window still exists; call
        /// from `onClosing`.
        #[qinvokable]
        fn shutdown(self: Pin<&mut Preview>);
    }

    impl cxx_qt::Threading for Preview {}
}

use std::path::PathBuf;
use std::pin::Pin;

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QStringList};

use crate::images::{self, Description, Event, ProfileInfo, Worker};

pub struct PreviewRust {
    profiles: QStringList,
    outputs: QStringList,
    profile_index: i32,
    output_index: i32,
    status: QString,
    is_error: bool,
    busy: bool,
    source_info: QString,
    result_info: QString,
    images_changed: i32,
    worker: Option<Worker>,
    store_folder: PathBuf,
    profile_list: Vec<ProfileInfo>,
    #[cfg(windows)]
    surfaces: Option<crate::windows::surface::Surfaces>,
}

impl Default for PreviewRust {
    fn default() -> Self {
        PreviewRust {
            profiles: QStringList::default(),
            outputs: QStringList::default(),
            profile_index: -1,
            output_index: -1,
            status: QString::from("Open an image"),
            is_error: false,
            busy: false,
            source_info: QString::default(),
            result_info: QString::default(),
            images_changed: 0,
            worker: None,
            store_folder: PathBuf::new(),
            profile_list: Vec::new(),
            #[cfg(windows)]
            surfaces: None,
        }
    }
}

fn qstring(s: &str) -> QString {
    QString::from(s)
}

fn string_list<'a>(names: impl Iterator<Item = &'a str>) -> QStringList {
    names.map(qstring).collect()
}

fn describe(d: Option<Description>) -> QString {
    d.map(|d| qstring(&d.text())).unwrap_or_default()
}

impl qobject::Preview {
    fn start(mut self: Pin<&mut Self>) {
        if self.worker.is_some() {
            return;
        }
        let options = crate::options();
        let qt = self.qt_thread();
        let worker = Worker::start(move |event| {
            let _ = qt.queue(move |p| p.apply(event));
        });

        match images::list_profiles(options.store.as_deref()) {
            Ok((folder, list)) => {
                log::info!(
                    "profiles in {}: {}",
                    folder.display(),
                    list.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ")
                );
                if list.is_empty() {
                    let text = format!(
                        "No saved profiles in {}: save one with `light-accretor-cli profile save <name> --settings <file>`",
                        folder.display()
                    );
                    log::warn!("{text}");
                    self.as_mut().set_status(qstring(&text));
                    self.as_mut().set_is_error(true);
                }
                let mut rust = self.as_mut().rust_mut();
                rust.store_folder = folder;
                rust.profile_list = list;
            }
            Err(e) => {
                log::error!("profiles: {e:#}");
                self.as_mut().set_status(qstring(&format!("Profiles: {e:#}")));
                self.as_mut().set_is_error(true);
            }
        }
        let names = string_list(self.profile_list.iter().map(|p| p.name.as_str()));
        self.as_mut().set_profiles(names);
        self.as_mut().rust_mut().worker = Some(worker);
        // The surfaces (and so the display's headroom) exist before `start`.
        self.as_mut().send_headroom();

        // `--profile` and `--output`, else the first of each.
        let profile = options
            .profile
            .as_deref()
            .and_then(|n| self.profile_list.iter().position(|p| p.name.eq_ignore_ascii_case(n)))
            .map(|i| i as i32)
            .or(if self.profile_list.is_empty() { None } else { Some(0) });
        if options.profile.is_some() && profile.is_none() {
            log::error!("no profile named {:?}", options.profile);
        }
        if let Some(profile) = profile {
            let output = options
                .output
                .as_deref()
                .and_then(|n| {
                    self.profile_list[profile as usize].outputs.iter().position(|o| o.eq_ignore_ascii_case(n))
                })
                .unwrap_or(0) as i32;
            self.as_mut().choose(profile, output);
        }
        if let Some(file) = options.file.clone() {
            self.worker.as_ref().map(|w| w.open(file));
        }
    }

    fn open_file_url(self: Pin<&mut Self>, url: &QString) {
        let url = url.to_string();
        let path = url_to_path(&url);
        log::info!("open {path}");
        if let Some(w) = &self.worker {
            w.open(PathBuf::from(path));
        }
    }

    fn select_profile(mut self: Pin<&mut Self>, index: i32) {
        self.as_mut().choose(index, 0);
    }

    fn select_output(mut self: Pin<&mut Self>, index: i32) {
        let profile = *self.profile_index();
        self.as_mut().choose(profile, index);
    }

    fn set_area_size(self: Pin<&mut Self>, area: i32, width: i32, height: i32) {
        if let Some(w) = &self.worker
            && (0..2).contains(&area)
            && width > 0
            && height > 0
        {
            w.area(area as usize, width as u32, height as u32);
        }
    }

    #[allow(unused_mut, unused_variables)]
    unsafe fn attach_surfaces(mut self: Pin<&mut Self>, item: *mut qobject::QQuickItem) {
        #[cfg(windows)]
        {
            if self.surfaces.is_some() {
                return;
            }
            // SAFETY: QML passes a live item.
            let parent = unsafe { qobject::preview_window_id(item) };
            if parent == 0 {
                log::error!("surface: the item has no window");
                return;
            }
            // W3: the watcher runs on the GUI thread; it hands each change
            // to the QObject through the event queue.
            let qt = self.qt_thread();
            let notify: crate::windows::display::Notify = std::sync::Arc::new(move |why, reading| {
                let _ = qt.queue(move |p| p.display_changed(&why, reading));
            });
            match crate::windows::surface::Surfaces::new(parent, &["source", "result"], notify) {
                Ok(s) => {
                    self.as_mut().rust_mut().surfaces = Some(s);
                    for area in [images::SOURCE_AREA, images::RESULT_AREA] {
                        self.as_mut().refresh(area);
                    }
                    self.as_mut().send_headroom();
                }
                Err(e) => log::error!("surface: {e:#}"),
            }
        }
    }

    #[allow(unused_mut, unused_variables)]
    fn set_area_geometry(mut self: Pin<&mut Self>, area: i32, x: i32, y: i32, width: i32, height: i32) {
        #[cfg(windows)]
        if let Some(s) = self.as_mut().rust_mut().surfaces.as_mut()
            && (0..2).contains(&area)
        {
            s.set_area(area as usize, (x, y, width.max(1), height.max(1)));
        }
    }

    #[allow(unused_mut)]
    fn shutdown(mut self: Pin<&mut Self>) {
        #[cfg(windows)]
        if let Some(mut s) = self.as_mut().rust_mut().surfaces.take() {
            s.shutdown();
        }
    }

    /// Tells the worker the display's headroom (W6), when both exist.
    #[allow(unused_mut, unused_variables)]
    fn send_headroom(mut self: Pin<&mut Self>) {
        #[cfg(windows)]
        if let (Some(w), Some(s)) = (&self.worker, &self.surfaces) {
            w.headroom(s.display().headroom());
        }
    }

    /// The display's values changed (W3): draws the images again with the new
    /// SDR white level and renders gain map JPEGs again at the new headroom.
    #[cfg(windows)]
    fn display_changed(mut self: Pin<&mut Self>, why: &str, reading: crate::windows::display::Reading) {
        log::info!("display changed (found by {why}): {}", reading.sources);
        if let Some(s) = self.as_mut().rust_mut().surfaces.as_mut() {
            s.set_display(reading.values);
        }
        self.as_mut().send_headroom();
    }

    /// Shows the latest image of `area` on its surface.
    #[allow(unused_mut, unused_variables)]
    fn refresh(mut self: Pin<&mut Self>, area: usize) {
        #[cfg(windows)]
        if let Some(s) = self.as_mut().rust_mut().surfaces.as_mut() {
            s.show(area, images::latest(area));
        }
    }

    /// Selects a profile's output and has the result made.
    fn choose(mut self: Pin<&mut Self>, profile: i32, output: i32) {
        let Some(info) = self.profile_list.get(profile.max(0) as usize).cloned() else {
            return;
        };
        let outputs = string_list(info.outputs.iter().map(String::as_str));
        self.as_mut().set_outputs(outputs);
        self.as_mut().set_profile_index(profile);
        self.as_mut().set_output_index(output);
        if let Some(w) = &self.worker {
            w.choose(self.store_folder.clone(), info.name, output.max(0) as usize);
        }
    }

    /// Applies what the worker reports; runs on the GUI thread.
    fn apply(mut self: Pin<&mut Self>, event: Event) {
        match event {
            Event::Busy(b) => self.as_mut().set_busy(b),
            Event::Status { text, error } => {
                self.as_mut().set_status(qstring(&text));
                self.as_mut().set_is_error(error);
            }
            // A new source image or result clears the area's image (`latest`).
            Event::Source(d) => {
                self.as_mut().set_source_info(describe(d));
                self.as_mut().refresh(images::SOURCE_AREA);
            }
            Event::Result(d) => {
                self.as_mut().set_result_info(describe(d));
                self.as_mut().refresh(images::RESULT_AREA);
            }
            Event::Image(area) => {
                self.as_mut().refresh(area);
                let n = *self.images_changed() + 1;
                self.as_mut().set_images_changed(n);
            }
        }
    }
}

/// `file:///C:/a%20b.png` → `C:/a b.png`; `file:///home/x` → `/home/x`.
fn url_to_path(url: &str) -> String {
    let rest = url.strip_prefix("file://").unwrap_or(url);
    // `file:///C:/…` leaves `/C:/…`; Windows paths have no leading slash.
    let rest = if cfg!(windows) { rest.strip_prefix('/').unwrap_or(rest) } else { rest };
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Some(v) = std::str::from_utf8(&bytes[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
