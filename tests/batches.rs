//! REQ-BATCH: batches (docs/requirements/batches.md). Tests are named after
//! the acceptance criteria they prove.
//!
//! This file covers AC-BATCH-001.1 to 001.5.

mod common;

use std::path::PathBuf;

use common::{init, sample, temp};
use light_accretor::Error;
use light_accretor::batch::sources::Batch;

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
