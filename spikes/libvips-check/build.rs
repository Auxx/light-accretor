//! Finds libvips and libheif for the spike.
//!
//! Windows (MSVC): the official libvips build unpacked by
//! `scripts/fetch-libvips.ps1` into `third_party/libvips/windows-x86_64`
//! (override with the `LIBVIPS_DIR` environment variable). rs-vips itself
//! only links `libvips.lib`, so glib and gobject, which its safe wrapper
//! calls directly, are linked here too.
//!
//! Elsewhere: pkg-config.
//!
//! Also embeds `VIPS_CONFIG` from `vips/version.h` as the `SPIKE_VIPS_CONFIG`
//! environment variable, since libvips has no run-time function for it.

use std::env;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=LIBVIPS_DIR");
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap();

    let include_dirs: Vec<PathBuf> = if target_os == "windows" {
        let root = match env::var_os("LIBVIPS_DIR") {
            Some(dir) => PathBuf::from(dir),
            None => Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../third_party/libvips/windows-x86_64"),
        };
        let lib = root.join("lib");
        if !lib.join("libvips.lib").exists() {
            panic!(
                "{} has no libvips.lib; run scripts/fetch-libvips.ps1 first",
                lib.display()
            );
        }
        println!("cargo:rustc-link-search=native={}", lib.display());
        for name in ["libvips", "libglib-2.0", "libgobject-2.0", "libheif"] {
            println!("cargo:rustc-link-lib=dylib={name}");
        }
        vec![root.join("include")]
    } else {
        let vips = pkg_config::probe_library("vips").expect("pkg-config: vips");
        pkg_config::probe_library("libheif").expect("pkg-config: libheif");
        vips.include_paths
    };

    let config = include_dirs
        .iter()
        .map(|dir| dir.join("vips/version.h"))
        .find(|path| path.exists())
        .and_then(|path| {
            println!("cargo:rerun-if-changed={}", path.display());
            let text = std::fs::read_to_string(path).ok()?;
            let line = text.lines().find(|l| l.starts_with("#define VIPS_CONFIG"))?;
            let start = line.find('"')? + 1;
            let end = line.rfind('"')?;
            Some(line[start..end].replace("\\n", "\n"))
        })
        .unwrap_or_else(|| "(vips/version.h not found)".to_string());
    // Cargo env values must be one line; main.rs turns `|` back into newlines.
    println!("cargo:rustc-env=SPIKE_VIPS_CONFIG={}", config.replace('\n', "|"));
}
