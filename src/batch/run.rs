//! Running a profile on a batch (REQ-BATCH-005, 006, 007): one source image at
//! a time, decoded once for all its outputs (D-1.7).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::batch::check::{Planned, RunPlan};
use crate::batch::naming;
use crate::process::{self, SourceCache, clone_error};
use crate::settings::Output;
use crate::source::Working;
use crate::{Error, Source};

/// What to do with a result that already exists (AC-BATCH-007.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Existing {
    Overwrite,
    Skip,
}

/// Where the run is (REQ-BATCH-005): reported before each result is written,
/// and once more when the run is over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    /// The source image the run is on, counted from 1.
    pub image: usize,
    /// The number of source images.
    pub images: usize,
    /// The name of the output being written.
    pub output: String,
    /// The results finished (written, skipped or failed) before this one.
    pub done: usize,
    /// The number of results.
    pub total: usize,
}

/// How the run ended (REQ-BATCH-007).
#[derive(Debug)]
pub struct Summary {
    pub written: usize,
    /// Results that existed, with [`Existing::Skip`].
    pub skipped: usize,
    /// Results never started, as the run was cancelled (REQ-BATCH-006).
    pub not_run: usize,
    /// Each failed result: its source image, its output's name and the reason.
    pub failed: Vec<(PathBuf, String, Error)>,
}

/// A source image opened and decoded for its results.
struct Loaded {
    source: Source,
    working: Working,
    cache: SourceCache,
}

/// The state of the source image the run is on.
enum Current {
    /// Not opened yet: it is opened when a result needs it.
    Unopened,
    Ready(Box<Loaded>),
    Failed(Error),
}

/// Runs the checked `plan` (REQ-BATCH-005). `outputs` are the profile's
/// resolved outputs, indexed by [`Planned::output`]. `cancel` is read before
/// each result; once set, the results not started are `not_run`
/// (REQ-BATCH-006). A failure fails its result only (REQ-BATCH-007).
pub fn run(
    plan: &RunPlan,
    outputs: &[Output],
    existing: Existing,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(&Progress),
) -> Summary {
    let total = plan.results.len();
    let mut images = 0;
    let mut previous: Option<&Path> = None;
    for planned in &plan.results {
        if previous != Some(planned.source.as_path()) {
            images += 1;
            previous = Some(planned.source.as_path());
        }
    }

    let mut summary = Summary {
        written: 0,
        skipped: 0,
        not_run: 0,
        failed: Vec::new(),
    };
    let mut image = 0;
    let mut current_source: Option<&Path> = None;
    let mut current = Current::Unopened;
    let mut last: Option<Progress> = None;

    for (i, planned) in plan.results.iter().enumerate() {
        if cancel.load(Ordering::SeqCst) {
            summary.not_run = total - i;
            return summary;
        }
        if current_source != Some(planned.source.as_path()) {
            current_source = Some(planned.source.as_path());
            current = Current::Unopened;
            image += 1;
        }
        let output = &outputs[planned.output];
        let report = Progress {
            image,
            images,
            output: output.name.clone(),
            done: i,
            total,
        };
        progress(&report);
        last = Some(report);

        match write_one(planned, output, existing, &mut current) {
            Ok(Done::Written) => summary.written += 1,
            Ok(Done::Skipped) => summary.skipped += 1,
            Err(e) => summary
                .failed
                .push((planned.source.clone(), output.name.clone(), e)),
        }
    }

    if let Some(mut report) = last {
        report.done = total;
        progress(&report);
    }
    summary
}

enum Done {
    Written,
    Skipped,
}

/// One result: skipped, written or failed.
fn write_one(
    planned: &Planned,
    output: &Output,
    existing: Existing,
    current: &mut Current,
) -> Result<Done, Error> {
    let Some(path) = &planned.path else {
        return Err(planned_error(planned, output));
    };
    // Whether it exists when its turn comes, not when the run was checked
    // (REQ-BATCH-004).
    if existing == Existing::Skip && path.exists() {
        return Ok(Done::Skipped);
    }

    if let Current::Unopened = current {
        *current = match load(&planned.source) {
            Ok(loaded) => Current::Ready(Box::new(loaded)),
            Err(e) => Current::Failed(e),
        };
    }
    let loaded = match current {
        Current::Ready(loaded) => loaded,
        Current::Failed(e) => return Err(clone_error(e)),
        // Opened just above.
        Current::Unopened => return Err(Error::Damaged(planned.source.display().to_string())),
    };

    // Missing folders are created when the first result goes into them
    // (REQ-BATCH-003).
    if let Some(folder) = path.parent().filter(|f| !f.as_os_str().is_empty()) {
        std::fs::create_dir_all(folder).map_err(|source| Error::Io {
            path: folder.display().to_string(),
            source,
        })?;
    }
    process::process_output_cached(&loaded.source, &loaded.working, output, path, &loaded.cache)?;
    Ok(Done::Written)
}

fn load(path: &Path) -> Result<Loaded, Error> {
    let source = Source::open(path)?;
    let working = source.decode()?;
    Ok(Loaded {
        source,
        working,
        cache: SourceCache::new(),
    })
}

/// The reason a result's path couldn't be worked out. The plan is borrowed
/// and errors aren't `Clone`, so it is worked out again, as `check` did.
fn planned_error(planned: &Planned, output: &Output) -> Error {
    match Source::open(&planned.source) {
        Err(e) => e,
        Ok(source) => {
            let (w, h) = source.upright_size();
            match naming::result_path(&planned.source, (w as u32, h as u32), output) {
                Err(e) => e,
                Ok(_) => Error::Damaged("the result's path can't be worked out".to_string()),
            }
        }
    }
}
