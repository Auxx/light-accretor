//! The checks before a run (REQ-BATCH-004): every result's path is worked out
//! and the run is checked, from the headers of the source images only. Nothing
//! is written and no folder is created here.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

use crate::batch::naming;
use crate::batch::sources::Batch;
use crate::profile::model::Profile;
use crate::{Error, Source};

/// One result of the run: one source image processed by one output
/// (REQ-BATCH-004).
#[derive(Debug)]
pub struct Planned {
    pub source: PathBuf,
    /// The output's index in the profile.
    pub output: usize,
    /// The result's path, or `None` when it can't be worked out.
    pub path: Option<PathBuf>,
    /// Why the path can't be worked out: the source image's header can't be
    /// read, or the file name is invalid. The result fails in the run
    /// (REQ-BATCH-007); it isn't a reason to stop it.
    pub error: Option<Error>,
}

/// A reason to stop the run, before anything is written (REQ-BATCH-004).
#[derive(Debug)]
pub enum Problem {
    /// The batch has no source images.
    Empty,
    /// An output is invalid (REQ-PROF-003) or its pattern is (REQ-BATCH-002).
    Invalid(Error),
    /// Two results would get the same path: the path as worked out for the
    /// first one, and each source image and output name that would write it.
    Collision {
        path: PathBuf,
        by: Vec<(PathBuf, String)>,
    },
    /// A result's path is that of a source image in the batch.
    OverwritesSource(PathBuf),
}

/// The checked run (REQ-BATCH-004).
#[derive(Debug)]
pub struct RunPlan {
    /// Every result, source images in the batch's order and for each the
    /// outputs in the profile's order.
    pub results: Vec<Planned>,
    /// The results that already exist on disk, in run order.
    pub existing: Vec<PathBuf>,
}

/// Works out every result's path and checks the run (REQ-BATCH-004): every
/// problem is returned, or the plan.
pub fn check(batch: &Batch, profile: &Profile) -> Result<RunPlan, Vec<Problem>> {
    let mut problems = Vec::new();
    if batch.paths().is_empty() {
        problems.push(Problem::Empty);
    }
    let invalid = profile.problems();
    if !invalid.is_empty() {
        // The outputs can't be resolved, so no path can be worked out.
        problems.extend(invalid.into_iter().map(Problem::Invalid));
        return Err(problems);
    }
    let outputs = match profile.outputs() {
        Ok(outputs) => outputs,
        Err(e) => {
            problems.push(Problem::Invalid(e));
            return Err(problems);
        }
    };

    let mut results = Vec::new();
    for source in batch.paths() {
        let size = Source::open(source).map(|s| {
            let (w, h) = s.upright_size();
            (w as u32, h as u32)
        });
        let first = size.as_ref().err().map(|e| e.to_string());
        for (i, output) in outputs.iter().enumerate() {
            let planned = match &size {
                Ok(size) => match naming::result_path(source, *size, output) {
                    Ok(path) => (Some(path), None),
                    Err(e) => (None, Some(e)),
                },
                Err(_) => {
                    // Errors aren't `Clone`: each output reads the header
                    // again, which is rare and cheap.
                    let error = Source::open(source)
                        .err()
                        .unwrap_or_else(|| Error::Damaged(first.clone().unwrap_or_default()));
                    (None, Some(error))
                }
            };
            results.push(Planned {
                source: source.clone(),
                output: i,
                path: planned.0,
                error: planned.1,
            });
        }
    }

    // Paths are compared as files on the platform (REQ-BATCH-004).
    let mut folders = HashMap::new();
    let source_keys: HashSet<PathBuf> =
        batch.paths().iter().map(|p| key(p, &mut folders)).collect();
    let mut groups: Vec<(PathBuf, Vec<(PathBuf, String)>)> = Vec::new();
    let mut index: HashMap<PathBuf, usize> = HashMap::new();
    let mut overwrites = Vec::new();
    for planned in &results {
        let Some(path) = &planned.path else { continue };
        let k = key(path, &mut folders);
        if source_keys.contains(&k) {
            overwrites.push(Problem::OverwritesSource(path.clone()));
        }
        let by = (planned.source.clone(), outputs[planned.output].name.clone());
        match index.get(&k) {
            Some(&g) => groups[g].1.push(by),
            None => {
                index.insert(k, groups.len());
                groups.push((path.clone(), vec![by]));
            }
        }
    }
    problems.extend(
        groups
            .into_iter()
            .filter(|(_, by)| by.len() > 1)
            .map(|(path, by)| Problem::Collision { path, by }),
    );
    problems.extend(overwrites);
    if !problems.is_empty() {
        return Err(problems);
    }

    let existing = results
        .iter()
        .filter_map(|r| r.path.as_ref())
        .filter(|p| p.exists())
        .cloned()
        .collect();
    Ok(RunPlan { results, existing })
}

/// The key two paths are compared by: an existing file canonicalized, so that
/// a symbolic link is the file it points to; otherwise the folder resolved as
/// far as it exists (it may not exist yet, and is never created) and the file
/// name appended. In lower case on Windows.
fn key(path: &Path, folders: &mut HashMap<PathBuf, PathBuf>) -> PathBuf {
    let key = match std::fs::canonicalize(path) {
        Ok(file) => file,
        Err(_) => {
            let folder = path.parent().unwrap_or_else(|| Path::new(""));
            let resolved = folders
                .entry(folder.to_path_buf())
                .or_insert_with(|| resolve_folder(folder))
                .clone();
            match path.file_name() {
                Some(name) => resolved.join(name),
                None => resolved,
            }
        }
    };
    #[cfg(windows)]
    let key = PathBuf::from(key.to_string_lossy().to_lowercase());
    key
}

/// The deepest existing ancestor of `folder`, canonicalized, with the
/// components below it applied: `..` goes up from the folder before it, even
/// when that folder doesn't exist yet, and `.` is dropped.
fn resolve_folder(folder: &Path) -> PathBuf {
    let start = if folder.as_os_str().is_empty() {
        Path::new(".")
    } else {
        folder
    };
    for ancestor in start.ancestors() {
        let base = if ancestor.as_os_str().is_empty() {
            Path::new(".")
        } else {
            ancestor
        };
        let Ok(mut resolved) = std::fs::canonicalize(base) else {
            continue;
        };
        let Ok(rest) = start.strip_prefix(ancestor) else {
            break;
        };
        for part in rest.components() {
            match part {
                Component::ParentDir => {
                    resolved.pop();
                }
                Component::Normal(name) => resolved.push(name),
                Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
            }
        }
        return resolved;
    }
    // Nothing of it exists: as it is.
    folder.to_path_buf()
}
