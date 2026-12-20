//! The core links libvips, but its rpath doesn't reach this binary: on Linux
//! add one to the same folder the core's `build.rs` uses (`LIBVIPS_DIR`, or
//! `third_party/libvips/linux-x86_64`), so that `cargo run` needs no
//! environment. On Windows the libvips `bin` folder must be on `PATH`.

use std::env;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=LIBVIPS_DIR");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        let root = match env::var_os("LIBVIPS_DIR") {
            Some(dir) => PathBuf::from(dir),
            None => {
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../../third_party/libvips/linux-x86_64")
            }
        };
        println!(
            "cargo:rustc-link-arg=-Wl,-rpath,{}",
            root.join("lib").display()
        );
    }
}
