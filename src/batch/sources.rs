//! The batch's source images: adding files and folders, keeping their order,
//! removing them (REQ-BATCH-001).

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use crate::{Error, Source};

/// The source images of a batch, in the order they were added. A batch isn't
/// saved (REQ-BATCH-001).
#[derive(Debug, Default)]
pub struct Batch {
    /// The paths as added.
    paths: Vec<PathBuf>,
    /// The canonical path of each one: two paths are the same file when they
    /// resolve to the same file on disk.
    keys: Vec<PathBuf>,
}

/// What one [`Batch::add`] did.
#[derive(Debug, Default)]
pub struct Added {
    /// Source images that joined the batch.
    pub added: usize,
    /// Files of a folder that aren't in a supported format, skipped without
    /// an error. A file already in the batch is ignored: it counts nowhere.
    pub skipped: usize,
    /// Files the user named that can't be added, each with the reason.
    pub rejected: Vec<(PathBuf, Error)>,
}

impl Batch {
    pub fn new() -> Batch {
        Batch::default()
    }

    /// Adds a file, or the supported files directly inside a folder.
    pub fn add(&mut self, path: &Path) -> Added {
        let mut result = Added::default();
        if path.is_dir() {
            let entries = match folder_files(path) {
                Ok(entries) => entries,
                Err(e) => {
                    result.rejected.push((path.to_path_buf(), e));
                    return result;
                }
            };
            for file in entries {
                self.add_file(&file, true, &mut result);
            }
        } else {
            self.add_file(path, false, &mut result);
        }
        result
    }

    /// Adds one file. In a folder, a file that isn't in a supported format is
    /// skipped without an error (REQ-BATCH-001).
    fn add_file(&mut self, path: &Path, from_folder: bool, result: &mut Added) {
        let key = match std::fs::canonicalize(path) {
            Ok(key) => key,
            Err(e) => {
                result
                    .rejected
                    .push((path.to_path_buf(), io_error(path, e)));
                return;
            }
        };
        // A file already in the batch is ignored: neither added nor skipped.
        if self.keys.contains(&key) {
            return;
        }
        // Whether a file is supported is decided by its content, now; the
        // image is decoded only when it runs.
        match Source::open(path) {
            Ok(_) => {
                self.keys.push(key);
                self.paths.push(path.to_path_buf());
                result.added += 1;
            }
            Err(Error::NotSupported(_)) if from_folder => result.skipped += 1,
            Err(e) => result.rejected.push((path.to_path_buf(), e)),
        }
    }

    /// Removes a source image; a path that isn't in the batch is ignored.
    pub fn remove(&mut self, path: &Path) {
        let Ok(key) = std::fs::canonicalize(path) else {
            return;
        };
        if let Some(i) = self.keys.iter().position(|k| *k == key) {
            self.keys.remove(i);
            self.paths.remove(i);
        }
    }

    pub fn clear(&mut self) {
        self.keys.clear();
        self.paths.clear();
    }

    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }
}

fn io_error(path: &Path, source: std::io::Error) -> Error {
    Error::Io {
        path: path.display().to_string(),
        source,
    }
}

/// The files directly inside a folder, not those in its subfolders, in
/// natural order of their names (REQ-BATCH-001).
fn folder_files(folder: &Path) -> Result<Vec<PathBuf>, Error> {
    let mut files: Vec<(String, PathBuf)> = std::fs::read_dir(folder)
        .map_err(|e| io_error(folder, e))?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_file())
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .collect();
    // Names equal but for letter case keep a fixed order.
    files.sort_by(|a, b| natural_cmp(&a.0, &b.0).then_with(|| a.0.cmp(&b.0)));
    Ok(files.into_iter().map(|(_, path)| path).collect())
}

/// Natural order, ignoring letter case (REQ-BATCH-001): a run of digits is
/// compared as a number, and of two equal numbers written differently the
/// one with fewer leading zeros comes first.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    // The first difference in leading zeros, used when all else is equal.
    let mut zeros = Ordering::Equal;
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return zeros,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let run_a = digit_run(&mut a);
                let run_b = digit_run(&mut b);
                let (sa, sb) = (run_a.trim_start_matches('0'), run_b.trim_start_matches('0'));
                let order = sa.len().cmp(&sb.len()).then_with(|| sa.cmp(sb));
                if order != Ordering::Equal {
                    return order;
                }
                if zeros == Ordering::Equal {
                    zeros = run_a.len().cmp(&run_b.len());
                }
            }
            (Some(x), Some(y)) => {
                let order = x.to_lowercase().cmp(y.to_lowercase());
                if order != Ordering::Equal {
                    return order;
                }
                a.next();
                b.next();
            }
        }
    }
}

fn digit_run(chars: &mut std::iter::Peekable<std::str::Chars>) -> String {
    let mut run = String::new();
    while let Some(c) = chars.next_if(|c| c.is_ascii_digit()) {
        run.push(c);
    }
    run
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_compare_as_numbers() {
        assert_eq!(natural_cmp("image-9.jpg", "image-10.jpg"), Ordering::Less);
        assert_eq!(natural_cmp("image-09.jpg", "image-10.jpg"), Ordering::Less);
        assert_eq!(natural_cmp("a100", "a99"), Ordering::Greater);
    }

    #[test]
    fn letter_case_is_ignored() {
        assert_eq!(natural_cmp("Image-9.png", "image-9.png"), Ordering::Equal);
        assert_eq!(natural_cmp("B", "a"), Ordering::Greater);
    }

    #[test]
    fn equal_numbers_order_by_fewer_leading_zeros() {
        assert_eq!(natural_cmp("image-9.jpg", "image-09.jpg"), Ordering::Less);
        assert_eq!(
            natural_cmp("image-009.jpg", "image-09.jpg"),
            Ordering::Greater
        );
    }

    #[test]
    fn a_prefix_comes_first() {
        assert_eq!(natural_cmp("android.jpg", "android2.jpg"), Ordering::Less);
        assert_eq!(natural_cmp("a", "a1"), Ordering::Less);
    }
}
