//! `light-accretor-cli`: runs the core without a UI (REQ-CLI). A test tool,
//! not a product: it isn't packaged and has no stability promise.
//!
//! Exit codes (REQ-CLI-001): 0 when everything succeeded, 1 when any source
//! image or check failed, 2 for a usage error (clap's own).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand, ValueEnum};

use light_accretor::batch::check::{Problem, check as check_batch};
use light_accretor::batch::run::{Existing, run as run_batch};
use light_accretor::batch::sources::Batch;
use light_accretor::check;
use light_accretor::encode::Target;
use light_accretor::process;
use light_accretor::profile::model::ProfileOutput;
use light_accretor::profile::store::{Store, to_toml};
use light_accretor::settings::{Output, parse_output_pairs};
use light_accretor::source::Source;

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
    /// Run a profile on a batch and write its results (REQ-BATCH)
    Run {
        /// The profile's name
        #[arg(long)]
        profile: String,
        /// Source images, or folders whose supported files are added
        #[arg(required = true)]
        paths: Vec<PathBuf>,
        /// The folder of the profiles, instead of the configuration folder
        #[arg(long, value_name = "FOLDER")]
        profiles: Option<PathBuf>,
        /// What to do with results that already exist; without it they are
        /// listed and nothing is written
        #[arg(long, value_enum)]
        existing: Option<ExistingArg>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum ExistingArg {
    Overwrite,
    Skip,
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
        Command::Run {
            profile,
            paths,
            profiles,
            existing,
        } => run_profile_on_batch(&profile, &paths, profiles, existing),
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

/// Adds `paths` to a batch as REQ-BATCH-001 says; each rejected path is
/// reported on stderr and clears the returned flag.
fn add_to_batch(paths: &[PathBuf]) -> (Batch, bool) {
    let mut batch = Batch::new();
    let mut ok = true;
    for path in paths {
        for (rejected, e) in batch.add(path).rejected {
            ok = false;
            eprintln!("{}: {e}", rejected.display());
        }
    }
    (batch, ok)
}

fn convert(paths: &[PathBuf], out: &Path, outputs: &[Output]) -> Result<bool> {
    std::fs::create_dir_all(out).with_context(|| format!("creating {}", out.display()))?;
    let (batch, mut ok) = add_to_batch(paths);
    for path in batch.paths() {
        let source = match Source::open(path) {
            Ok(s) => s,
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

// ---------------------------------------------------------------- run

/// Runs a profile on a batch (REQ-CLI-007). `Ok(false)` is exit code 1.
fn run_profile_on_batch(
    name: &str,
    paths: &[PathBuf],
    folder: Option<PathBuf>,
    existing: Option<ExistingArg>,
) -> Result<bool> {
    let folder = match folder {
        Some(f) => f,
        None => Store::default_folder()?,
    };
    let (store, unreadable) = Store::open(&folder);
    let Some(profile) = store.get(name) else {
        // The profile may be in one of the files that can't be read.
        for u in &unreadable {
            eprintln!("unreadable: {}: {}", u.path.display(), u.reason);
        }
        anyhow::bail!("no profile named {name:?}");
    };
    // A rejected path is reported, but doesn't change the exit code: that
    // counts the checks and the results only (REQ-CLI-007).
    let (batch, _) = add_to_batch(paths);

    let plan = match check_batch(&batch, profile) {
        Ok(plan) => plan,
        Err(problems) => {
            for problem in problems {
                match problem {
                    Problem::Empty => eprintln!("error: the batch has no source images"),
                    Problem::Invalid(e) => eprintln!("error: {e}"),
                    Problem::Collision { path, by } => {
                        eprintln!("error: collision: {} would be written by", path.display());
                        for (source, output) in by {
                            eprintln!("  {} ({output})", source.display());
                        }
                    }
                    Problem::OverwritesSource(path) => {
                        eprintln!(
                            "error: a result would overwrite the source image {}",
                            path.display()
                        );
                    }
                }
            }
            return Ok(false);
        }
    };

    // Cancel is the answer when results exist and `--existing` isn't given.
    let existing = match existing {
        Some(ExistingArg::Overwrite) => Existing::Overwrite,
        Some(ExistingArg::Skip) => Existing::Skip,
        None if !plan.existing.is_empty() => {
            eprintln!(
                "{} results already exist; pass --existing overwrite or skip:",
                plan.existing.len()
            );
            for path in &plan.existing {
                eprintln!("  {}", path.display());
            }
            return Ok(false);
        }
        None => Existing::Overwrite,
    };

    // Ctrl+C cancels the run (REQ-BATCH-006); a second one stops the CLI at
    // once, with exit code 130 (REQ-CLI-007). Without a handler the run just
    // can't be cancelled.
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancel);
    let _ = ctrlc::set_handler(move || {
        if flag.swap(true, Ordering::SeqCst) {
            std::process::exit(130);
        }
    });

    let outputs = profile.outputs()?;
    let summary = run_batch(&plan, &outputs, existing, &cancel, &mut |p| {
        // The last report (done == total) only closes the run.
        if let Some(planned) = plan.results.get(p.done) {
            let place = planned.path.as_deref().unwrap_or(&planned.source).display();
            println!(
                "[{}/{}] {place}  (image {} of {}, output {})",
                p.done + 1,
                p.total,
                p.image,
                p.images,
                p.output
            );
        }
    });
    println!(
        "{} written, {} skipped, {} failed, {} not run",
        summary.written,
        summary.skipped,
        summary.failed.len(),
        summary.not_run
    );
    for (source, output, e) in &summary.failed {
        println!("{} ({output}): {e}", source.display());
    }
    Ok(summary.failed.is_empty() && summary.not_run == 0)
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
            // A new profile is saved with its outputs in one write, so
            // that a failure leaves no profile behind.
            if store.get(&name).is_some() {
                store.update(&name, |p| {
                    p.outputs = outputs;
                    Ok(())
                })?;
            } else {
                store.create_with(&name, outputs)?;
            }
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
        // `Output::problems` checks the name's rules (key `name`).
        let name = name.trim().to_string();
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
