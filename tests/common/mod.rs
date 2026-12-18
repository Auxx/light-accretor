//! Helpers shared by the conversion tests.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

use light_accretor::check::{self, Class, Expected, Reference};
use light_accretor::encode::Resolved;
use light_accretor::settings::{Format, Output};
use light_accretor::source::{Encoding, Source, Working};
use light_accretor::{Processed, process};

pub fn init() {
    light_accretor::init().expect("libvips starts");
}

pub fn sample(file: &str) -> PathBuf {
    check::samples_dir().join(file)
}

pub fn open(file: &str) -> Source {
    init();
    Source::open(&sample(file)).unwrap_or_else(|e| panic!("{file}: {e}"))
}

pub fn temp() -> tempfile::TempDir {
    tempfile::tempdir().expect("a temporary folder")
}

/// Writes one result of a source into `dir`.
pub fn write(source: &Source, working: &Working, output: &Output, dir: &Path) -> Processed {
    let name = process::result_name(source, output)
        .unwrap_or_else(|e| panic!("{} → {}: {e}", source.path.display(), output.name));
    let path = dir.join(name);
    process::process_output(source, working, output, &path)
        .unwrap_or_else(|e| panic!("{} → {}: {e}", source.path.display(), output.name))
}

/// Writes one result of a reference into `dir`, as the check does.
pub fn write_reference(r: &Reference, output: &Output, dir: &Path) -> (PathBuf, Resolved) {
    let (bytes, resolved, _) = process::encode_working(
        &check::reference_encoding(output),
        &r.to_working().unwrap(),
        output,
    )
    .unwrap_or_else(|e| panic!("{} → {}: {e}", r.name, output.name));
    let path = dir.join(format!(
        "{}-{}.{}",
        r.name,
        output.name,
        output.format.extension()
    ));
    process::write_atomically(&path, &bytes).unwrap();
    (path, resolved)
}

/// The check of a result: tags and ΔE ITP within the class. Panics with
/// the problems when it fails.
pub fn assert_passes(what: &str, path: &Path, r: &Resolved, expected: &Expected, class: Class) {
    let ev = check::evaluate(path, r, expected, class);
    assert!(
        ev.passed(),
        "{what}: {} ({})",
        ev.problems.join("; "),
        ev.stats.map(|s| s.to_string()).unwrap_or_default()
    );
}

/// The expected image of a reference (no resize).
pub fn expected_of(r: &Reference, output: &Output) -> Expected {
    check::expected(&r.to_working().unwrap(), output).unwrap()
}

pub fn output(name: &str, format: Format) -> Output {
    Output::new(name, format)
}

/// The class of a result of a source.
pub fn class(r: &Resolved, e: &Encoding, resized: bool) -> Class {
    Class::of(r, Some(e), resized)
}

/// ΔE ITP statistics of two linear BT.709 images, nothing clipped.
pub fn stats(a: &[f32], b: &[f32], width: usize) -> check::Stats {
    check::compare::compare(a, b, width, &check::Clip::None, None).unwrap()
}

/// Every pixel's floats of a working image's colour.
pub fn floats(w: &Working) -> Vec<f32> {
    light_accretor::vips::floats(&w.rgb).unwrap()
}
