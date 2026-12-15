//! Links libvips (D-1.3, REQ-REL-003, REQ-REL-004).
//!
//! `LIBVIPS_DIR` names the libvips folder; without it, the folder in
//! `third_party/libvips/` that the scripts fill is used:
//!
//! - Windows (MSVC): the official build that `scripts/fetch-libvips.ps1`
//!   unpacks into `third_party/libvips/windows-x86_64`. rs-vips itself links
//!   only `libvips.lib`, so glib and gobject, which its safe wrapper calls
//!   directly, are linked here too (RV-1). Running needs its `bin` folder on
//!   `PATH`.
//! - Linux: the prefix that `scripts/build-linux-deps.sh` builds into
//!   `third_party/libvips/linux-x86_64`, found with `pkg-config`. The
//!   binaries get an rpath to its `lib` folder, so they run without
//!   `LD_LIBRARY_PATH`.

use std::env;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=LIBVIPS_DIR");
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap();
    let default_dir = if target_os == "windows" {
        "windows-x86_64"
    } else {
        "linux-x86_64"
    };
    let root = match env::var_os("LIBVIPS_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("third_party/libvips")
            .join(default_dir),
    };
    let lib = root.join("lib");

    if target_os == "windows" {
        if !lib.join("libvips.lib").exists() {
            panic!(
                "{} has no libvips.lib; run scripts/fetch-libvips.ps1 first",
                lib.display()
            );
        }
        println!(
            "cargo:rerun-if-changed={}",
            lib.join("libvips.lib").display()
        );
        println!("cargo:rustc-link-search=native={}", lib.display());
        for name in ["libvips", "libglib-2.0", "libgobject-2.0"] {
            println!("cargo:rustc-link-lib=dylib={name}");
        }
    } else {
        let pc = lib.join("pkgconfig");
        if !pc.join("vips.pc").exists() {
            panic!(
                "{} has no vips.pc; run scripts/build-linux-deps.sh first",
                pc.display()
            );
        }
        println!("cargo:rerun-if-changed={}", pc.join("vips.pc").display());
        let path = match env::var_os("PKG_CONFIG_PATH") {
            Some(old) => {
                env::join_paths([pc.clone()].into_iter().chain(env::split_paths(&old))).unwrap()
            }
            None => pc.clone().into_os_string(),
        };
        // SAFETY: build scripts are single-threaded.
        unsafe { env::set_var("PKG_CONFIG_PATH", path) };
        pkg_config::probe_library("vips").expect("pkg-config: vips");
        println!("cargo:rustc-link-arg=-Wl,-rpath,{}", lib.display());
    }
}
