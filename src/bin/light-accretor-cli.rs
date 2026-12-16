//! `light-accretor-cli`: runs the core without a UI (REQ-CLI). A test tool,
//! not a product: it isn't packaged and has no stability promise.
//!
//! Exit codes (REQ-CLI-001): 0 when everything succeeded, 1 when any source
//! image or check failed, 2 for a usage error (clap's own).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};

use light_accretor::check;
use light_accretor::encode::Target;
use light_accretor::settings::Output;
use light_accretor::source::Source;
use light_accretor::{Error, process};

#[derive(Parser)]
#[command(
    name = "light-accretor-cli",
    about = "Runs Light Accretor's core without a UI (a test tool)",
    version = version()
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

fn version() -> &'static str {
    // The app's version and libvips' (AC-CLI-001.1). clap wants it before
    // libvips starts, so it's computed once here.
    static V: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    V.get_or_init(|| {
        let _ = light_accretor::init();
        format!(
            "{} (libvips {})",
            env!("CARGO_PKG_VERSION"),
            light_accretor::libvips_version()
        )
    })
}

#[derive(Subcommand)]
enum Command {
    /// Print what the core recognises in each file (folders are searched
    /// recursively)
    Inspect {
        #[arg(required = true)]
        paths: Vec<PathBuf>,
    },
    /// Process each source image with each output
    Convert {
        /// Source images, or folders whose supported files are added (not
        /// those in subfolders)
        #[arg(required = true)]
        paths: Vec<PathBuf>,
        /// The folder the results are written to
        #[arg(long)]
        out: PathBuf,
        /// A TOML file with one [[output]] table per output
        #[arg(long)]
        settings: Option<PathBuf>,
        /// key=value; applies to every output and wins over the file
        #[arg(long = "set", value_name = "KEY=VALUE")]
        set: Vec<String>,
    },
    /// Run the test profile on the samples and write the results, report.md
    /// and index.html
    Check {
        /// The samples folder
        #[arg(long, default_value = "samples")]
        samples: PathBuf,
        /// The folder the results and the report are written to
        #[arg(long)]
        out: PathBuf,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    if let Err(e) = light_accretor::init() {
        eprintln!("error: {e}");
        return ExitCode::from(1);
    }
    let result = match cli.command {
        Command::Inspect { paths } => inspect(&paths),
        Command::Convert {
            paths,
            out,
            settings,
            set,
        } => match outputs(settings.as_deref(), &set) {
            Ok(outputs) => convert(&paths, &out, &outputs),
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::from(2);
            }
        },
        Command::Check { samples, out } => run_check(&samples, &out),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::from(1)
        }
    }
}

// ---------------------------------------------------------------- inspect

fn collect_recursive(p: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    if p.is_dir() {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(p)
            .with_context(|| p.display().to_string())?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .collect();
        entries.sort();
        for e in entries {
            collect_recursive(&e, out)?;
        }
    } else {
        out.push(p.to_path_buf());
    }
    Ok(())
}

fn inspect(paths: &[PathBuf]) -> Result<bool> {
    let mut files = Vec::new();
    for p in paths {
        collect_recursive(p, &mut files)?;
    }
    let mut ok = true;
    for file in files {
        println!("{}", file.display());
        match Source::open(&file) {
            Ok(source) => {
                for line in check::describe(&source) {
                    println!("  {line}");
                }
            }
            Err(e) => {
                ok = false;
                println!("  {e}");
            }
        }
        println!();
    }
    Ok(ok)
}

// ---------------------------------------------------------------- convert

/// The outputs from a settings file and `--set` options (REQ-CLI-002).
/// Errors here are usage errors.
fn outputs(settings: Option<&Path>, set: &[String]) -> Result<Vec<Output>, String> {
    let mut pairs = Vec::new();
    for s in set {
        let Some((k, v)) = s.split_once('=') else {
            return Err(format!("--set {s:?}: expected key=value"));
        };
        pairs.push((k.trim().to_string(), v.trim().to_string()));
    }
    let text = match settings {
        Some(path) => Some(
            std::fs::read_to_string(path)
                .map_err(|e| format!("reading {}: {e}", path.display()))?,
        ),
        None => None,
    };
    light_accretor::settings::parse_outputs(text.as_deref(), &pairs).map_err(|e| match settings {
        Some(path) => format!("{}: {e}", path.display()),
        None => e.to_string(),
    })
}

/// The source images: files as given, and the supported files directly
/// inside folders (REQ-CLI-003).
fn sources(paths: &[PathBuf]) -> Result<Vec<(PathBuf, bool)>> {
    let mut out = Vec::new();
    for p in paths {
        if p.is_dir() {
            let mut entries: Vec<PathBuf> = std::fs::read_dir(p)
                .with_context(|| p.display().to_string())?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|e| e.is_file())
                .collect();
            entries.sort();
            out.extend(entries.into_iter().map(|e| (e, true)));
        } else {
            out.push((p.clone(), false));
        }
    }
    Ok(out)
}

fn convert(paths: &[PathBuf], out: &Path, outputs: &[Output]) -> Result<bool> {
    std::fs::create_dir_all(out).with_context(|| format!("creating {}", out.display()))?;
    let mut ok = true;
    for (path, from_folder) in sources(paths)? {
        let source = match Source::open(&path) {
            Ok(s) => s,
            // Folders skip unsupported files without an error.
            Err(Error::NotSupported(_)) if from_folder => continue,
            Err(e) => {
                ok = false;
                eprintln!("{}: {e}", path.display());
                continue;
            }
        };
        for (output, result) in outputs.iter().zip(process(&source, outputs, out)) {
            match result {
                Ok(r) => println!("{}", result_line(&r)),
                Err(e) => {
                    ok = false;
                    eprintln!("{} ({}): {e}", path.display(), output.name);
                }
            }
        }
    }
    Ok(ok)
}

fn result_line(r: &light_accretor::Processed) -> String {
    let (range, tf, prim) = match &r.resolved.target {
        Target::Hdr {
            transfer,
            primaries,
        } => (
            "HDR",
            format!("{transfer:?}").to_uppercase(),
            check::standard_name(*primaries),
        ),
        Target::Sdr { primaries } => ("SDR", "sRGB".into(), check::standard_name(*primaries)),
        Target::SdrProfile { profile } => (
            "SDR",
            "the profile's".into(),
            light_accretor::colour::icc::parse(profile)
                .and_then(|p| p.description)
                .unwrap_or_else(|| "ICC profile".into()),
        ),
    };
    format!(
        "{}  {}×{}  {}  {range}  {tf}  {prim}  {:.2} s",
        r.path.display(),
        r.width,
        r.height,
        check::file_size(r.bytes),
        r.elapsed.as_secs_f64()
    )
}

// ---------------------------------------------------------------- check

fn run_check(samples: &Path, out: &Path) -> Result<bool> {
    let report = check::run(samples, out, |line| println!("{line}"))?;
    println!(
        "{} results, {} failed; wrote {} and {}",
        report.total,
        report.failed,
        out.join("report.md").display(),
        out.join("index.html").display()
    );
    Ok(report.failed == 0)
}
