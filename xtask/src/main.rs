//! Light Accretor's release tool (REQ-REL).
//!
//! - `cargo xtask check-version`: every file that carries the version agrees
//!   with `Cargo.toml` (REQ-REL-005).
//! - `cargo xtask check-pins`: the libvips pins in `third_party/libvips.toml`
//!   are complete and the Linux libraries are at the Windows build's versions
//!   (AC-REL-002.2).
//!
//! Preparing and tagging a release (REQ-REL-007, REQ-REL-008) come later.

mod pins;
mod version;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = repo_root();
    let result = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["check-version"] => {
            version::check(&root).map(|v| format!("Every version carrier is at {v}"))
        }
        ["check-pins"] => {
            pins::check(&root).map(|n| format!("The {n} Linux libraries match the Windows build"))
        }
        _ => {
            eprintln!("usage: cargo xtask <check-version | check-pins>");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(message) => {
            println!("{message}");
            ExitCode::SUCCESS
        }
        Err(errors) => {
            for e in errors {
                eprintln!("error: {e}");
            }
            ExitCode::FAILURE
        }
    }
}

/// The repository root: xtask lives in `<root>/xtask`.
fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

/// Reads a file relative to the repository root.
fn read(root: &Path, path: &str) -> Result<String, String> {
    std::fs::read_to_string(root.join(path)).map_err(|e| format!("{path}: {e}"))
}
