//! Light Accretor's core: reads every supported format, recognises and
//! decodes its colour into the working colour space, resizes it, and writes
//! every supported format with the right tags and encoding settings.
//!
//! The pipeline per source image follows "Consequences for the
//! architecture" in `docs/architecture/decisions.md`:
//!
//! 1. load ([`Source::open`]), with the loader whitelist of REQ-FMT-001;
//! 2. identify the colour encoding (REQ-FMT-002, [`source::Encoding`]);
//! 3. decode to scRGB (REQ-FMT-003) and apply the orientation
//!    (REQ-META-005);
//! 4. resize and crop ([`sizing`], REQ-SIZE);
//! 5. per output, set the colour encoding ([`encode`], REQ-FMT-005 to 007);
//! 6. encode with the output's settings (REQ-FMT-008, 009).
//!
//! Call [`init`] before anything else; the entry points that make libvips
//! images ([`Source::open`], [`process::encode_working`],
//! [`vips::from_floats`]) call it themselves, since libvips must not be
//! used from one thread while another is still starting it.

pub mod batch;
pub mod check;
pub mod colour;
pub mod encode;
mod error;
pub mod hdr;
pub mod jxl;
pub mod metadata;
pub mod process;
pub mod profile;
pub mod settings;
pub mod sizing;
pub mod source;
pub mod vips;

pub use error::{Error, Result};
pub use process::{Processed, process, process_output};
pub use settings::{Format, Output};
pub use source::Source;

use std::sync::OnceLock;

/// The loaders of the five supported formats (REQ-FMT-001): the libvips
/// class names, which cover their file, buffer and source variants.
const ALLOWED_LOADERS: &[&str] = &[
    "VipsForeignLoadPng",
    "VipsForeignLoadJpeg",
    "VipsForeignLoadUhdr",
    "VipsForeignLoadJxl",
    "VipsForeignLoadWebp",
    "VipsForeignLoadHeif",
];

/// Starts libvips, routes its log messages to the core's log, and blocks
/// every loader except those of the supported formats (REQ-FMT-001).
///
/// Safe to call more than once; only the first call does anything. libvips
/// is never shut down: it lives as long as the process.
pub fn init() -> Result<()> {
    static STARTED: OnceLock<bool> = OnceLock::new();
    let started = *STARTED.get_or_init(|| {
        limit_malloc_arenas();
        if rs_vips::Vips::init("light-accretor").is_err() {
            return false;
        }
        vips::route_log();
        vips::block_loaders(ALLOWED_LOADERS);
        true
    });
    if !started {
        return Err(Error::Vips("libvips could not be started".into()));
    }
    Ok(())
}

/// libvips' threads each get their own glibc malloc arena, which grows the
/// peak memory of a large image by 0.3–0.5 GB without making it faster
/// (D-1.7); two arenas keep the speed. Only on Linux with glibc.
fn limit_malloc_arenas() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        // M_ARENA_MAX from <malloc.h>; set before libvips starts its threads.
        const M_ARENA_MAX: libc::c_int = -8;
        if std::env::var_os("MALLOC_ARENA_MAX").is_none() {
            // SAFETY: mallopt only changes glibc's allocator settings.
            unsafe { libc::mallopt(M_ARENA_MAX, 2) };
        }
    }
}

/// The libvips version, such as "8.19.0".
pub fn libvips_version() -> String {
    rs_vips::Vips::version_string()
        .unwrap_or_default()
        .split('-')
        .next()
        .unwrap_or_default()
        .to_string()
}
