//! Preview prototype: a window with a source image and its result side by
//! side. Task 1: the window, the images, the areas' sizes. Task 2: the native
//! surfaces that show the images (Windows: `windows::surface`).
//!
//! preview [<file>] [--profile <name>] [--output <name>] [--store <folder>] [--quit-after <seconds>]

mod bridge;
mod brightness;
mod images;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

use std::path::PathBuf;
use std::sync::OnceLock;

const MAIN_QML: &str = "qrc:/qt/qml/org/lightaccretor/preview/qml/Main.qml";

/// The command line.
#[derive(Default)]
pub struct Options {
    pub file: Option<PathBuf>,
    pub profile: Option<String>,
    pub output: Option<String>,
    /// The profile store's folder, instead of the user's own (a testing aid).
    pub store: Option<PathBuf>,
    /// Closes the program after this many seconds (a testing aid).
    pub quit_after: Option<f64>,
}

static OPTIONS: OnceLock<Options> = OnceLock::new();

pub fn options() -> &'static Options {
    OPTIONS.get_or_init(Options::default)
}

fn parse_args(args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut o = Options::default();
    let mut args = args.peekable();
    while let Some(a) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} needs a value"));
        match a.as_str() {
            "--profile" => o.profile = Some(value("--profile")?),
            "--output" => o.output = Some(value("--output")?),
            "--store" => o.store = Some(PathBuf::from(value("--store")?)),
            "--quit-after" => {
                o.quit_after = Some(value("--quit-after")?.parse().map_err(|_| "--quit-after needs a number")?)
            }
            _ if a.starts_with("--") => return Err(format!("unknown option {a}")),
            _ if o.file.is_none() => o.file = Some(PathBuf::from(a)),
            _ => return Err(format!("only one file: {a}")),
        }
    }
    Ok(o)
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    match parse_args(std::env::args().skip(1)) {
        Ok(o) => {
            let _ = OPTIONS.set(o);
        }
        Err(e) => {
            log::error!("{e}");
            log::error!(
                "usage: preview [<file>] [--profile <name>] [--output <name>] [--store <folder>] [--quit-after <seconds>]"
            );
            std::process::exit(2);
        }
    }
    if let Err(e) = light_accretor::init() {
        log::error!("{e}");
        std::process::exit(1);
    }
    log::info!("libvips {}", light_accretor::libvips_version());
    if let Some(seconds) = options().quit_after {
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs_f64(seconds));
            log::info!("--quit-after: closing");
            std::process::exit(0);
        });
    }
    std::process::exit(run());
}

fn run() -> i32 {
    use cxx_qt_lib::{QGuiApplication, QQmlApplicationEngine, QString, QUrl};

    let mut app = QGuiApplication::new();
    if let Some(app) = app.as_mut() {
        app.set_application_name(&QString::from("Light Accretor Preview"));
    }
    // The style needs a C++ helper: QT_QUICK_CONTROLS_STYLE set from Rust
    // doesn't reach Qt on Windows.
    bridge::qobject::preview_set_quick_style(&QString::from(if cfg!(windows) {
        "FluentWinUI3"
    } else {
        "Fusion"
    }));
    let mut engine = QQmlApplicationEngine::new();
    if let Some(engine) = engine.as_mut() {
        engine.load(&QUrl::from(MAIN_QML));
    }
    if !engine.as_ref().is_some_and(bridge::qobject::preview_engine_loaded) {
        log::error!("the main window failed to load ({MAIN_QML})");
        return 1;
    }
    let code = app.as_mut().map_or(1, |app| app.exec());
    drop(engine);
    code
}
