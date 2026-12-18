//! REQ-BATCH: batches (docs/requirements/batches.md). Tests are named after
//! the acceptance criteria they prove.
//!
//! This file covers AC-BATCH-001.1 to 001.5, AC-BATCH-003.1 (folders are
//! created), AC-BATCH-004.1 to 004.5, AC-BATCH-005.1 to 005.3, AC-BATCH-006.1,
//! AC-BATCH-007.1 to 007.3 and AC-PROF-001.1. AC-BATCH-004.6 is a
//! measurement, in the plan's notes.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use common::{init, sample, temp};
use light_accretor::Error;
use light_accretor::batch::check::{Problem, RunPlan, check};
use light_accretor::batch::run::{Existing, Progress, Summary, run};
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
fn ac_batch_004_4_a_folder_through_a_missing_folder_and_back_is_the_sources_own() {
    init();
    let dir = temp();
    let batch = batch_of(dir.path(), &["fh.png"]);
    // `new` doesn't exist: `new/..` is the source image's folder all the same.
    let p = profile(&[("same", "png", "{name}", "new/..")]);
    let problems = check(&batch, &p).unwrap_err();
    assert!(
        matches!(problems.as_slice(), [Problem::OverwritesSource(_)]),
        "{problems:?}"
    );
    assert_eq!(entries(dir.path()), ["fh.png"]);
}

#[test]
fn ac_batch_004_2_paths_through_a_missing_folder_and_back_collide() {
    init();
    let dir = temp();
    let batch = batch_of(dir.path(), &["fh.png"]);
    let p = profile(&[
        ("one", "png", "{name}", "out"),
        ("two", "png", "{name}", "out/new/.."),
    ]);
    let problems = check(&batch, &p).unwrap_err();
    assert!(
        matches!(problems.as_slice(), [Problem::Collision { by, .. }] if by.len() == 2),
        "{problems:?}"
    );
}

#[cfg(unix)]
#[test]
fn ac_batch_004_4_a_source_image_reached_through_a_symlink_is_not_overwritten() {
    init();
    let dir = temp();
    for folder in ["a", "b", "c"] {
        std::fs::create_dir(dir.path().join(folder)).unwrap();
    }
    let real = dir.path().join("b").join("real.png");
    std::fs::copy(sample("fh.png"), &real).unwrap();
    let link = dir.path().join("a").join("link.png");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let other = dir.path().join("c").join("real.png");
    std::fs::copy(sample("fh.png"), &other).unwrap();
    let mut batch = Batch::new();
    assert_eq!(batch.add(&link).added, 1);
    assert_eq!(batch.add(&other).added, 1);

    // `c/real.png`'s result goes to `b/real.png`: the file `a/link.png` is.
    let folder = dir.path().join("b");
    let p = profile(&[("same", "png", "{name}", folder.to_str().unwrap())]);
    let problems = check(&batch, &p).unwrap_err();
    assert!(
        matches!(problems.as_slice(), [Problem::OverwritesSource(path)] if *path == real),
        "{problems:?}"
    );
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

// ------------------------------------------------------------ running

/// The profile of AC-BATCH-005.1: `thumb` (AVIF, long edge 1000) and `full`
/// (JPEG).
fn thumb_and_full() -> Profile {
    let mut p = profile(&[("thumb", "avif", "", ""), ("full", "jpeg", "", "")]);
    p.set(0, "fit", "long-edge");
    p.set(0, "long-edge", "1000");
    p
}

const THUMB_AND_FULL: &str = r#"
[[output]]
name = "thumb"
format = "avif"
fit = "long-edge"
long-edge = 1000

[[output]]
name = "full"
format = "jpeg"
"#;

/// Runs `p` on the plan with nothing cancelled; the progress is returned.
fn run_all(run_plan: &RunPlan, p: &Profile, existing: Existing) -> (Summary, Vec<Progress>) {
    let cancel = AtomicBool::new(false);
    let mut seen = Vec::new();
    let summary = run(
        run_plan,
        &p.outputs().unwrap(),
        existing,
        &cancel,
        &mut |p: &Progress| {
            seen.push(p.clone());
        },
    );
    (summary, seen)
}

/// What `light-accretor-cli convert` writes for `source` with these extra
/// arguments, into a new folder.
fn convert(source: &Path, extra: &[&str]) -> tempfile::TempDir {
    let results = temp();
    let run = Command::new(env!("CARGO_BIN_EXE_light-accretor-cli"))
        .arg("convert")
        .arg(source)
        .arg("--out")
        .arg(results.path())
        .args(extra)
        .output()
        .expect("the CLI runs");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    results
}

fn assert_same_bytes(path: &Path, expected: &Path) {
    assert_eq!(
        std::fs::read(path).unwrap(),
        std::fs::read(expected).unwrap(),
        "{} differs from {}",
        path.display(),
        expected.display()
    );
}

#[test]
fn ac_batch_005_1_every_output_is_written_for_every_source_image_as_convert_does() {
    init();
    let dir = temp();
    let batch = batch_of(dir.path(), &["android2.jpg", "fh.png"]);
    let p = thumb_and_full();
    let run_plan = plan(check(&batch, &p));
    let (summary, _) = run_all(&run_plan, &p, Existing::Overwrite);
    assert_eq!(summary.written, 4, "{:?}", summary.failed);
    assert!(summary.failed.is_empty());

    // The results, in the order of the plan.
    let written: Vec<_> = run_plan
        .results
        .iter()
        .map(|r| r.path.clone().unwrap())
        .collect();
    let names: Vec<_> = written
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names,
        [
            "android2-thumb.avif",
            "android2-full.jpg",
            "fh-thumb.avif",
            "fh-full.jpg"
        ]
    );
    let settings = temp();
    let settings = settings.path().join("settings.toml");
    std::fs::write(&settings, THUMB_AND_FULL).unwrap();
    for source in ["android2.jpg", "fh.png"] {
        let converted = convert(&sample(source), &["--settings", settings.to_str().unwrap()]);
        for name in entries(converted.path()) {
            assert_same_bytes(&dir.path().join(&name), &converted.path().join(&name));
        }
    }
}

#[test]
fn ac_batch_005_2_progress_counts_results_and_images() {
    init();
    let dir = temp();
    let batch = batch_of(dir.path(), &["android2.jpg", "fh.png"]);
    let p = profile(&[("thumb", "png", "", ""), ("full", "jpeg", "", "")]);
    let run_plan = plan(check(&batch, &p));
    let (_, seen) = run_all(&run_plan, &p, Existing::Overwrite);
    let expected: Vec<_> = [
        (1, "thumb", 0),
        (1, "full", 1),
        (2, "thumb", 2),
        (2, "full", 3),
        (2, "full", 4),
    ]
    .into_iter()
    .map(|(image, output, done)| Progress {
        image,
        images: 2,
        output: output.to_string(),
        done,
        total: 4,
    })
    .collect();
    assert_eq!(seen, expected);
}

#[test]
fn ac_batch_005_3_no_part_file_is_left_and_source_images_are_unchanged() {
    init();
    let dir = temp();
    let batch = batch_of(dir.path(), &["android2.jpg", "fh.png"]);
    let before: Vec<_> = ["android2.jpg", "fh.png"]
        .iter()
        .map(|f| std::fs::read(dir.path().join(f)).unwrap())
        .collect();
    let p = profile(&[("thumb", "png", "", ""), ("full", "jpeg", "", "")]);
    let run_plan = plan(check(&batch, &p));
    let (summary, _) = run_all(&run_plan, &p, Existing::Overwrite);
    assert_eq!(summary.written, 4);
    let names = entries(dir.path());
    assert_eq!(names.len(), 6, "{names:?}");
    assert!(names.iter().all(|n| !n.ends_with(".part")), "{names:?}");
    for (f, bytes) in ["android2.jpg", "fh.png"].iter().zip(before) {
        assert_eq!(std::fs::read(dir.path().join(f)).unwrap(), bytes, "{f}");
    }
}

#[test]
fn ac_batch_006_1_cancelling_while_the_second_result_is_written_keeps_two() {
    init();
    let dir = temp();
    let batch = batch_of(dir.path(), &["android2.jpg", "fh.png"]);
    let p = thumb_and_full();
    let run_plan = plan(check(&batch, &p));
    let cancel = AtomicBool::new(false);
    let summary = run(
        &run_plan,
        &p.outputs().unwrap(),
        Existing::Overwrite,
        &cancel,
        // The second result starts when one result is finished.
        &mut |progress: &Progress| {
            if progress.done == 1 {
                cancel.store(true, Ordering::SeqCst);
            }
        },
    );
    assert_eq!(summary.written, 2);
    assert_eq!(summary.not_run, 2);
    assert!(summary.failed.is_empty());
    assert_eq!(
        entries(dir.path()),
        [
            "android2-full.jpg",
            "android2-thumb.avif",
            "android2.jpg",
            "fh.png"
        ]
    );
}

#[test]
fn ac_batch_007_1_a_source_image_that_went_bad_fails_its_results_only() {
    init();
    let dir = temp();
    // The PNG is the one that goes bad: on Windows libvips keeps a JPEG it has
    // read mapped, and the file can't be replaced.
    let batch = batch_of(dir.path(), &["android2.jpg", "fh.png"]);
    let p = profile(&[("thumb", "png", "", ""), ("full", "jpeg", "", "")]);
    let run_plan = plan(check(&batch, &p));
    // The file goes bad after the check: the run finds it.
    std::fs::write(dir.path().join("fh.png"), "this is not an image\n").unwrap();
    let (summary, _) = run_all(&run_plan, &p, Existing::Overwrite);
    assert_eq!(summary.written, 2);
    assert_eq!(summary.failed.len(), 2, "{:?}", summary.failed);
    for (source, output, error) in &summary.failed {
        assert_eq!(source.file_name().unwrap(), "fh.png");
        assert!(["thumb", "full"].contains(&output.as_str()));
        assert!(matches!(error, Error::NotSupported(_)), "{error:?}");
    }
    assert!(dir.path().join("android2-thumb.png").exists());
    assert!(dir.path().join("android2-full.jpg").exists());
}

#[test]
fn ac_batch_007_1_a_source_image_that_went_bad_before_the_check_fails_too() {
    init();
    let dir = temp();
    let batch = batch_of(dir.path(), &["android2.jpg", "fh.png"]);
    std::fs::write(dir.path().join("fh.png"), "this is not an image\n").unwrap();
    let p = profile(&[("thumb", "png", "", ""), ("full", "jpeg", "", "")]);
    let run_plan = plan(check(&batch, &p));
    let (summary, _) = run_all(&run_plan, &p, Existing::Overwrite);
    assert_eq!(summary.written, 2);
    assert_eq!(summary.failed.len(), 2, "{:?}", summary.failed);
    assert!(
        summary
            .failed
            .iter()
            .all(|(_, _, e)| matches!(e, Error::NotSupported(_))),
        "{:?}",
        summary.failed
    );
}

#[test]
fn ac_batch_007_2_a_result_too_large_for_its_format_fails_alone() {
    init();
    let dir = temp();
    // 16400 pixels wide: a flat colour, so that the file stays small.
    let wide = dir.path().join("wide.png");
    let mut encoder = png::Encoder::new(
        std::io::BufWriter::new(std::fs::File::create(&wide).unwrap()),
        16400,
        1,
    );
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&vec![128u8; 16400 * 3]).unwrap();
    writer.finish().unwrap();

    let mut batch = Batch::new();
    assert_eq!(batch.add(&wide).added, 1);
    let p = profile(&[("web", "webp", "", ""), ("lossless", "png", "", "")]);
    let run_plan = plan(check(&batch, &p));
    let (summary, _) = run_all(&run_plan, &p, Existing::Overwrite);
    assert_eq!(summary.written, 1, "{:?}", summary.failed);
    assert_eq!(summary.failed.len(), 1);
    let (source, output, error) = &summary.failed[0];
    assert_eq!(source, &wide);
    assert_eq!(output, "web");
    assert!(
        matches!(error, Error::TooLarge { limit: 16383, .. }),
        "{error:?}"
    );
    assert!(dir.path().join("wide-lossless.png").exists());
    assert!(!dir.path().join("wide-web.webp").exists());
    assert!(
        entries(dir.path()).iter().all(|n| !n.ends_with(".part")),
        "{:?}",
        entries(dir.path())
    );
}

#[test]
fn ac_batch_007_3_skip_keeps_an_existing_result_and_overwrite_replaces_it() {
    init();
    let dir = temp();
    let batch = batch_of(dir.path(), &["android2.jpg", "fh.png"]);
    let p = thumb_and_full();
    let existing = dir.path().join("android2-full.jpg");
    std::fs::write(&existing, "an earlier result").unwrap();
    let run_plan = plan(check(&batch, &p));
    assert_eq!(run_plan.existing, std::slice::from_ref(&existing));

    let (summary, _) = run_all(&run_plan, &p, Existing::Skip);
    assert_eq!(summary.written, 3, "{:?}", summary.failed);
    assert_eq!(summary.skipped, 1);
    assert!(summary.failed.is_empty());
    assert_eq!(std::fs::read(&existing).unwrap(), b"an earlier result");

    let (summary, _) = run_all(&run_plan, &p, Existing::Overwrite);
    assert_eq!(summary.written, 4, "{:?}", summary.failed);
    assert_eq!(summary.skipped, 0);
    assert_ne!(std::fs::read(&existing).unwrap(), b"an earlier result");
}

#[test]
fn ac_batch_004_skip_looks_at_each_result_when_its_turn_comes() {
    init();
    let dir = temp();
    let batch = batch_of(dir.path(), &["android2.jpg", "fh.png"]);
    let p = thumb_and_full();
    let gone = dir.path().join("android2-full.jpg");
    std::fs::write(&gone, "an earlier result").unwrap();
    let run_plan = plan(check(&batch, &p));
    assert_eq!(run_plan.existing, std::slice::from_ref(&gone));

    // After the check, one existing result goes and another one comes.
    std::fs::remove_file(&gone).unwrap();
    let came = dir.path().join("fh-full.jpg");
    std::fs::write(&came, "a result made since").unwrap();

    let (summary, _) = run_all(&run_plan, &p, Existing::Skip);
    assert_eq!(summary.written, 3, "{:?}", summary.failed);
    assert_eq!(summary.skipped, 1);
    assert!(gone.is_file(), "the result that went is written");
    assert_eq!(std::fs::read(&came).unwrap(), b"a result made since");
}

#[test]
fn ac_batch_007_1_a_source_image_gone_after_the_check_fails_with_one_reason() {
    init();
    let dir = temp();
    let batch = batch_of(dir.path(), &["android2.jpg", "fh.png"]);
    let p = profile(&[("thumb", "png", "", ""), ("full", "jpeg", "", "")]);
    let run_plan = plan(check(&batch, &p));
    std::fs::remove_file(dir.path().join("fh.png")).unwrap();
    let (summary, _) = run_all(&run_plan, &p, Existing::Overwrite);
    assert_eq!(summary.written, 2);
    assert_eq!(summary.failed.len(), 2, "{:?}", summary.failed);
    // Both results give the same reason: the file is gone.
    for (_, _, e) in &summary.failed {
        assert!(matches!(e, Error::Io { .. }), "{:?}", summary.failed);
    }
    assert_eq!(
        summary.failed[0].2.to_string(),
        summary.failed[1].2.to_string()
    );
}

#[test]
fn ac_batch_003_1_a_run_creates_the_folders_of_its_results() {
    init();
    let dir = temp();
    let batch = batch_of(dir.path(), &["fh.png"]);
    let p = profile(&[("thumb", "avif", "", "web/thumbs")]);
    let run_plan = plan(check(&batch, &p));
    assert!(
        !dir.path().join("web").exists(),
        "the check creates nothing"
    );
    let (summary, _) = run_all(&run_plan, &p, Existing::Overwrite);
    assert_eq!(summary.written, 1, "{:?}", summary.failed);
    assert!(
        dir.path()
            .join("web")
            .join("thumbs")
            .join("fh-thumb.avif")
            .is_file()
    );
}

#[test]
fn ac_batch_003_1_a_folder_that_cant_be_created_fails_its_results_only() {
    init();
    let dir = temp();
    let batch = batch_of(dir.path(), &["fh.png"]);
    // A file where the folder should be.
    std::fs::write(dir.path().join("blocked"), "a file").unwrap();
    let p = profile(&[("one", "png", "", "blocked/sub"), ("two", "png", "", "")]);
    let run_plan = plan(check(&batch, &p));
    let (summary, _) = run_all(&run_plan, &p, Existing::Overwrite);
    assert_eq!(summary.written, 1);
    assert_eq!(summary.failed.len(), 1);
    assert_eq!(summary.failed[0].1, "one");
    assert!(
        matches!(summary.failed[0].2, Error::Io { .. }),
        "{:?}",
        summary.failed
    );
}

#[test]
fn ac_prof_001_1_a_profile_with_only_the_format_set_writes_what_convert_does() {
    init();
    let dir = temp();
    let batch = batch_of(dir.path(), &["fh.png"]);
    let p = profile(&[("thumb", "avif", "", "")]);
    let run_plan = plan(check(&batch, &p));
    let (summary, _) = run_all(&run_plan, &p, Existing::Overwrite);
    assert_eq!(summary.written, 1, "{:?}", summary.failed);
    let converted = convert(&sample("fh.png"), &["--set", "format=avif"]);
    let result = run_plan.results[0].path.clone().unwrap();
    let theirs = entries(converted.path());
    assert_eq!(theirs.len(), 1, "{theirs:?}");
    assert_same_bytes(&result, &converted.path().join(&theirs[0]));
}
