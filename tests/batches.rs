//! REQ-BATCH: batches (docs/requirements/batches.md). Tests are named after
//! the acceptance criteria they prove.
//!
//! This file covers AC-BATCH-001.1 to 001.5 and AC-BATCH-004.1 to 004.5.
//! AC-BATCH-004.6 is a measurement, in the plan's notes.

mod common;

use std::path::PathBuf;

use common::{init, sample, temp};
use light_accretor::Error;
use light_accretor::batch::check::{Problem, RunPlan, check};
use light_accretor::batch::sources::Batch;
use light_accretor::profile::model::Profile;

fn samples() -> PathBuf {
    sample("")
}

fn file_names(batch: &Batch) -> Vec<String> {
    batch
        .paths()
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn ac_batch_001_1_a_folder_adds_its_supported_files_in_natural_order() {
    init();
    let mut batch = Batch::new();
    let added = batch.add(&samples());
    assert_eq!(
        file_names(&batch),
        ["android.jpg", "android2.jpg", "fh.png", "settings.png"]
    );
    assert_eq!(added.added, 4);
    assert_eq!(added.skipped, 1, "README.md");
    assert!(added.rejected.is_empty());
}

#[test]
fn ac_batch_001_2_an_unsupported_file_is_rejected_with_the_reason() {
    init();
    let dir = temp();
    let bad = dir.path().join("bad.jpg");
    std::fs::write(&bad, "this is not an image\n").unwrap();
    let mut batch = Batch::new();
    let added = batch.add(&bad);
    assert!(batch.paths().is_empty());
    assert_eq!(added.added, 0);
    assert_eq!(added.rejected.len(), 1);
    let (path, error) = &added.rejected[0];
    assert_eq!(path.file_name().unwrap(), "bad.jpg");
    assert!(matches!(error, Error::NotSupported(_)), "{error:?}");
    // REQ-FMT-001's reason is the one `Source::open` gives.
    let reason = light_accretor::Source::open(&bad).err().unwrap();
    assert_eq!(error.to_string(), reason.to_string());
}

#[test]
fn ac_batch_001_3_a_file_already_in_the_batch_is_ignored() {
    init();
    let mut batch = Batch::new();
    batch.add(&sample("fh.png"));
    batch.add(&samples());
    let again = batch.add(&samples().join(".").join("fh.png"));
    assert_eq!(again.added, 0);
    assert!(again.rejected.is_empty());
    assert_eq!(
        file_names(&batch),
        ["fh.png", "android.jpg", "android2.jpg", "settings.png"]
    );
}

#[cfg(windows)]
#[test]
fn ac_batch_001_3_windows_ignores_letter_case() {
    init();
    let mut batch = Batch::new();
    batch.add(&sample("fh.png"));
    batch.add(&samples());
    let again = batch.add(&samples().join("FH.PNG"));
    assert_eq!(again.added, 0);
    assert_eq!(batch.paths().len(), 4);
}

#[test]
fn ac_batch_001_4_removing_an_image_keeps_the_order_of_the_others() {
    init();
    let mut batch = Batch::new();
    batch.add(&sample("fh.png"));
    batch.add(&samples());
    batch.remove(&sample("fh.png"));
    assert_eq!(
        file_names(&batch),
        ["android.jpg", "android2.jpg", "settings.png"]
    );
    batch.clear();
    assert!(batch.paths().is_empty());
}

#[test]
fn ac_batch_001_5_a_folder_is_added_in_natural_order() {
    init();
    let dir = temp();
    for name in [
        "image-10.png",
        "Image-9.png",
        "image-09.png",
        "image-1.png",
        "image-100.png",
    ] {
        std::fs::copy(sample("settings.png"), dir.path().join(name)).unwrap();
    }
    let mut batch = Batch::new();
    let added = batch.add(dir.path());
    assert_eq!(added.added, 5);
    assert_eq!(
        file_names(&batch),
        [
            "image-1.png",
            "Image-9.png",
            "image-09.png",
            "image-10.png",
            "image-100.png"
        ]
    );
}

/// A profile with these outputs: name, format, pattern (empty is the
/// default) and folder.
fn profile(outputs: &[(&str, &str, &str, &str)]) -> Profile {
    let mut p = Profile::new("test").unwrap();
    for (i, (name, format, pattern, folder)) in outputs.iter().enumerate() {
        if i > 0 {
            p.add_output();
        }
        p.rename_output(i, name).unwrap();
        p.set(i, "format", format);
        if !pattern.is_empty() {
            p.set(i, "pattern", pattern);
        }
        if !folder.is_empty() {
            p.set(i, "folder", folder);
        }
    }
    p
}

/// A batch of the files copied from the samples into `dir`.
fn batch_of(dir: &std::path::Path, files: &[&str]) -> Batch {
    let mut batch = Batch::new();
    for file in files {
        let copy = dir.join(file);
        std::fs::copy(sample(file), &copy).unwrap();
        let added = batch.add(&copy);
        assert_eq!(added.added, 1);
    }
    batch
}

fn entries(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn plan(result: Result<RunPlan, Vec<Problem>>) -> RunPlan {
    result.unwrap_or_else(|problems| panic!("the run should be allowed: {problems:?}"))
}

#[test]
fn ac_batch_004_1_an_empty_batch_is_an_error() {
    init();
    let problems = check(&Batch::new(), &profile(&[("a", "png", "", "")])).unwrap_err();
    assert!(
        matches!(problems.as_slice(), [Problem::Empty]),
        "{problems:?}"
    );
}

#[test]
fn ac_batch_004_invalid_outputs_are_listed_with_their_setting() {
    init();
    let dir = temp();
    let batch = batch_of(dir.path(), &["fh.png"]);
    let p = profile(&[
        ("a", "png", "{name}/x", ""),
        ("b", "png", "", ""),
        ("c", "jpeg", "", ""),
    ]);
    let mut p = p;
    p.set(2, "quality", "500");
    let problems = check(&batch, &p).unwrap_err();
    assert!(problems.len() >= 2, "{problems:?}");
    assert!(
        problems
            .iter()
            .all(|p| matches!(p, Problem::Invalid(Error::Setting { .. }))),
        "{problems:?}"
    );
    let text = format!("{problems:?}");
    assert!(
        text.contains("pattern") && text.contains("quality"),
        "{text}"
    );
    assert_eq!(entries(dir.path()), ["fh.png"]);
}

#[test]
fn ac_batch_004_2_two_outputs_with_the_same_path_collide() {
    init();
    let dir = temp();
    let batch = batch_of(dir.path(), &["fh.png"]);
    let p = profile(&[
        ("one", "png", "{name}", "out"),
        ("two", "png", "{name}", "out"),
    ]);
    let problems = check(&batch, &p).unwrap_err();
    assert_eq!(problems.len(), 1, "{problems:?}");
    let Problem::Collision { path, by } = &problems[0] else {
        panic!("{problems:?}");
    };
    assert_eq!(*path, dir.path().join("out").join("fh.png"));
    let source = dir.path().join("fh.png");
    assert_eq!(
        *by,
        [
            (source.clone(), "one".to_string()),
            (source, "two".to_string())
        ]
    );
    // Nothing is written, and no folder is created.
    assert!(!dir.path().join("out").exists());
    assert_eq!(entries(dir.path()), ["fh.png"]);
}

#[cfg(windows)]
#[test]
fn ac_batch_004_3_windows_ignores_letter_case_in_paths() {
    init();
    let dir = temp();
    let batch = batch_of(dir.path(), &["fh.png"]);
    let p = profile(&[
        ("one", "png", "{name}-A", ""),
        ("two", "png", "{name}-a", ""),
    ]);
    let problems = check(&batch, &p).unwrap_err();
    assert!(
        matches!(problems.as_slice(), [Problem::Collision { by, .. }] if by.len() == 2),
        "{problems:?}"
    );
}

#[cfg(not(windows))]
#[test]
fn ac_batch_004_3_linux_compares_paths_exactly() {
    init();
    let dir = temp();
    let batch = batch_of(dir.path(), &["fh.png"]);
    let p = profile(&[
        ("one", "png", "{name}-A", ""),
        ("two", "png", "{name}-a", ""),
    ]);
    let run = plan(check(&batch, &p));
    assert_eq!(run.results.len(), 2);
    assert!(run.existing.is_empty());
}

#[test]
fn ac_batch_004_4_a_result_may_not_overwrite_a_source_image() {
    init();
    let dir = temp();
    let batch = batch_of(dir.path(), &["fh.png"]);
    let before = std::fs::read(dir.path().join("fh.png")).unwrap();
    let p = profile(&[("same", "png", "{name}", "")]);
    let problems = check(&batch, &p).unwrap_err();
    assert!(
        matches!(problems.as_slice(), [Problem::OverwritesSource(path)] if *path == dir.path().join("fh.png")),
        "{problems:?}"
    );
    assert_eq!(std::fs::read(dir.path().join("fh.png")).unwrap(), before);
    assert_eq!(entries(dir.path()), ["fh.png"]);
}

#[test]
fn ac_batch_004_5_an_existing_result_is_reported_and_named() {
    init();
    let dir = temp();
    let batch = batch_of(dir.path(), &["android2.jpg", "fh.png"]);
    let mut p = profile(&[("thumb", "avif", "", ""), ("full", "jpeg", "", "")]);
    p.set(0, "fit", "long-edge");
    p.set(0, "long-edge", "1000");
    let existing = dir.path().join("android2-full.jpg");
    std::fs::write(&existing, "an earlier result").unwrap();
    let run = plan(check(&batch, &p));

    assert_eq!(run.existing, [existing]);
    // Four results, in the batch's order and the profile's.
    let paths: Vec<_> = run
        .results
        .iter()
        .map(|r| (r.output, r.path.as_ref().unwrap().file_name().unwrap()))
        .map(|(o, n)| (o, n.to_string_lossy().into_owned()))
        .collect();
    assert_eq!(
        paths,
        [
            (0, "android2-thumb.avif".to_string()),
            (1, "android2-full.jpg".to_string()),
            (0, "fh-thumb.avif".to_string()),
            (1, "fh-full.jpg".to_string()),
        ]
    );
    // Nothing is written.
    assert_eq!(
        entries(dir.path()),
        ["android2-full.jpg", "android2.jpg", "fh.png"]
    );
}

#[test]
fn ac_batch_004_a_source_whose_header_cant_be_read_is_not_a_problem() {
    init();
    let dir = temp();
    let batch = batch_of(dir.path(), &["fh.png"]);
    // The file goes bad after it joined the batch.
    std::fs::write(dir.path().join("fh.png"), "gone bad").unwrap();
    let run = plan(check(&batch, &profile(&[("a", "jpeg", "", "")])));
    assert_eq!(run.results.len(), 1);
    assert!(run.results[0].path.is_none());
    assert!(run.results[0].error.is_some());
}
