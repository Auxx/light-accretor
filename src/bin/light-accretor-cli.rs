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
use light_accretor::profile::model::{Profile, ProfileOutput};
use light_accretor::profile::store::{Store, to_toml};
use light_accretor::settings::{Output, check_output_name, parse_output_pairs};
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
    /// Manage the profiles (REQ-PROF) in the configuration folder
    Profile {
        /// The folder of the profiles, instead of the configuration folder
        #[arg(long, global = true, value_name = "FOLDER")]
        profiles: Option<PathBuf>,
        #[command(subcommand)]
        action: ProfileAction,
    },
}

#[derive(Subcommand)]
enum ProfileAction {
    /// List the profiles with their outputs, and the files that can't be read
    List,
    /// Print a profile as its TOML file holds it, and the problems of invalid
    /// outputs
    Show { name: String },
    /// Create a profile, or replace all its outputs, with the outputs of a
    /// settings file
    Save {
        name: String,
        /// A TOML file with one [[output]] table per output
        #[arg(long)]
        settings: PathBuf,
    },
    /// Rename a profile
    Rename { name: String, new_name: String },
    /// Duplicate a profile
    Duplicate { name: String },
    /// Delete a profile, without asking
    Delete { name: String },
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
        Command::Profile { profiles, action } => match run_profile(profiles, action) {
            Ok(code) => return ExitCode::from(code),
            Err(e) => Err(e),
        },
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

// ---------------------------------------------------------------- profile

/// Runs a `profile` action and returns the exit code (REQ-CLI-006).
/// Errors are runtime failures (exit 1); a settings file that breaks a rule
/// is a usage error (exit 2).
fn run_profile(folder: Option<PathBuf>, action: ProfileAction) -> Result<u8> {
    let folder = match folder {
        Some(f) => f,
        None => Store::default_folder()?,
    };
    let (mut store, unreadable) = Store::open(&folder);
    match action {
        ProfileAction::List => {
            for profile in store.list() {
                println!("{}", profile.name);
                for output in &profile.outputs {
                    println!("  {}", output.name);
                }
            }
            for u in &unreadable {
                eprintln!("unreadable: {}: {}", u.path.display(), u.reason);
            }
        }
        ProfileAction::Show { name } => {
            let profile = store
                .get(&name)
                .ok_or_else(|| anyhow::anyhow!("no profile named {name:?}"))?;
            print!("{}", to_toml(profile));
            for problem in profile.problems() {
                eprintln!("problem: {problem}");
            }
        }
        ProfileAction::Save { name, settings } => {
            let text = std::fs::read_to_string(&settings)
                .with_context(|| format!("reading {}", settings.display()))?;
            let outputs = match save_outputs(&text) {
                Ok(outputs) => outputs,
                Err(problems) => {
                    for p in problems {
                        eprintln!("error: {}: {p}", settings.display());
                    }
                    return Ok(2);
                }
            };
            // Everything is checked before the store changes, so that a
            // failure leaves no profile behind.
            Profile::check_name(&name)?;
            if store.get(&name).is_none() {
                store.create(&name)?;
            }
            store.update(&name, |p| {
                p.outputs = outputs;
                Ok(())
            })?;
        }
        ProfileAction::Rename { name, new_name } => store.rename(&name, &new_name)?,
        ProfileAction::Duplicate { name } => {
            let copy = store.duplicate(&name)?;
            println!("{}", copy.name);
        }
        ProfileAction::Delete { name } => store.delete(&name)?,
    }
    Ok(0)
}

/// The outputs of a settings file for `profile save`, held to `convert`'s
/// rules (REQ-CLI-006); `Err` holds every problem.
fn save_outputs(text: &str) -> Result<Vec<ProfileOutput>, Vec<String>> {
    let tables = parse_output_pairs(text).map_err(|e| vec![e.to_string()])?;
    let mut problems = Vec::new();
    let mut outputs: Vec<ProfileOutput> = Vec::new();
    for (name, pairs) in tables {
        let name = name.trim().to_string();
        if let Err(e) = check_output_name(&name) {
            problems.push(e.to_string());
        }
        if outputs
            .iter()
            .any(|o| o.name.to_lowercase() == name.to_lowercase())
        {
            problems.push(format!(
                "{name:?}: two outputs have this name, ignoring letter case"
            ));
        }
        let pairs: Vec<(String, String)> = pairs.into_iter().filter(|(k, _)| k != "name").collect();
        problems.extend(
            Output::problems(&name, &pairs)
                .iter()
                .map(|e| e.to_string()),
        );
        outputs.push(ProfileOutput { name, pairs });
    }
    if outputs.is_empty() {
        problems.push("no [[output]] tables".to_string());
    }
    if problems.is_empty() {
        Ok(outputs)
    } else {
        Err(problems)
    }
}
