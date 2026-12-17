//! Light Accretor's developer and release tool.
//!
//! - `cargo xtask check-version`: every file that carries the version agrees
//!   with `Cargo.toml` (REQ-REL-005).
//! - `cargo xtask check-pins`: the libvips pins in `third_party/libvips.toml`
//!   are complete and the Linux libraries are at the Windows build's versions
//!   (AC-REL-002.2).
//! - The developer tools of REQ-DEV: `test`, `fedora`, `doc-ids`, `plan` and
//!   `procs`.
//!
//! Preparing and tagging a release (REQ-REL-007, REQ-REL-008) come later.

// Items of one task are used by a later one (summary by test, ids by plan);
// the wrap-up removes this.
#![allow(dead_code)]

mod cli;
mod fedora;
mod ids;
mod pins;
mod plan;
mod procs;
mod summary;
mod test;
mod version;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use cli::{Command, Ctx, Outcome, Usage};

/// Every command of `cargo xtask`, in the order `--help` lists them.
fn commands() -> Vec<Command> {
    vec![
        test::command(),
        fedora::command(),
        ids::command(),
        plan::command(),
        procs::command(),
        Command {
            name: "check-version",
            summary: "Check that every file that carries the version agrees with Cargo.toml",
            usage: "usage: cargo xtask check-version",
            run: check_version,
        },
        Command {
            name: "check-pins",
            summary: "Check the libvips pins in third_party/libvips.toml",
            usage: "usage: cargo xtask check-pins",
            run: check_pins,
        },
    ]
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ctx = Ctx { root: repo_root() };
    ExitCode::from(cli::dispatch(&commands(), &ctx, &args))
}

fn check_version(ctx: &Ctx, args: &[String]) -> Result<Outcome, Usage> {
    no_arguments(args)?;
    Ok(report(
        version::check(&ctx.root).map(|v| format!("Every version carrier is at {v}")),
    ))
}

fn check_pins(ctx: &Ctx, args: &[String]) -> Result<Outcome, Usage> {
    no_arguments(args)?;
    Ok(report(pins::check(&ctx.root).map(|n| {
        format!("The {n} Linux libraries match the Windows build")
    })))
}

fn no_arguments(args: &[String]) -> Result<(), Usage> {
    match args.first() {
        None => Ok(()),
        Some(a) => Err(Usage(format!("unexpected argument `{a}`"))),
    }
}

/// Prints a check's message or its errors.
fn report(result: Result<String, Vec<String>>) -> Outcome {
    match result {
        Ok(message) => {
            println!("{message}");
            Outcome::Passed
        }
        Err(errors) => {
            for e in errors {
                eprintln!("error: {e}");
            }
            Outcome::Failed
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
