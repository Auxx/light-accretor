//! REQ-CLI: the CLI (docs/requirements/cli.md). Tests are named after the
//! acceptance criteria they prove.
//!
//! Waiting for later parts:
//! - AC-CLI-001.3 (no package contains the CLI): the packages (REQ-PKG).
//! - AC-CLI-002.1 writing `fh-print.jpg` (an SDR JPEG of S7 needs tone
//!   mapping, REQ-HDR) and its DPI and metadata (REQ-META); the settings it
//!   reads are checked here.
//! - AC-CLI-003.1's exit code 0 and the PNG of `android.jpg`: gain map JPEG
//!   sources (REQ-HDR).
//! - AC-CLI-004.1's peak brightness for HDR sources (REQ-HDR).
//! - AC-CLI-005.1's rows for the HDR conversions and metadata.
//! - AC-CLI-005.4 is the owner's browser check.

mod common;

use std::path::Path;
use std::process::{Command, Output as Run};

use common::*;
use light_accretor::check;
use light_accretor::settings::{Fit, Format, HdrHandling, Metadata, parse_outputs};

const EXAMPLE: &str = r#"
[[output]]
name = "thumb"
format = "avif"
fit = "long-edge"
long-edge = 1024

[[output]]
name = "print"
format = "jpeg"
hdr = "sdr"
dpi = 300
metadata = "remove-all"
"#;

fn cli(args: &[&str]) -> Run {
    Command::new(env!("CARGO_BIN_EXE_light-accretor-cli"))
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("the CLI runs")
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn files(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|r| {
            r.filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

// ---------------------------------------------------------------- REQ-CLI-001

#[test]
fn ac_cli_001_1_version() {
    let run = cli(&["--version"]);
    assert!(run.status.success());
    let out = text(&run.stdout);
    let pins: toml::Table = include_str!("../third_party/libvips.toml").parse().unwrap();
    let libvips = pins["linux"]["vips"]["version"].as_str().unwrap();
    assert!(out.contains(env!("CARGO_PKG_VERSION")), "{out}");
    assert!(out.contains(&format!("libvips {libvips}")), "{out}");
}

#[test]
fn ac_cli_001_2_usage_errors_exit_with_2() {
    for args in [&["frobnicate"][..], &["convert", "--colour", "x"][..]] {
        let run = cli(args);
        assert_eq!(run.status.code(), Some(2), "{args:?}");
        assert!(
            text(&run.stderr).contains("Usage"),
            "{args:?}: {}",
            text(&run.stderr)
        );
    }
}

// ---------------------------------------------------------------- REQ-CLI-002

#[test]
fn ac_cli_002_1_the_example_file() {
    let outputs = parse_outputs(Some(EXAMPLE), &[]).unwrap();
    assert_eq!(outputs.len(), 2);
    let (thumb, print) = (&outputs[0], &outputs[1]);
    assert_eq!(
        (thumb.name.as_str(), thumb.format, thumb.fit),
        ("thumb", Format::Avif, Fit::LongEdge(1024))
    );
    assert_eq!(thumb.quality(), 60, "the default");
    assert_eq!((print.name.as_str(), print.format), ("print", Format::Jpeg));
    assert_eq!(
        (print.hdr, print.dpi, print.metadata),
        (Some(HdrHandling::Sdr), Some(300), Metadata::RemoveAll)
    );
    // The thumbnail is written now; the print needs tone mapping (part 2).
    let dir = temp();
    let settings = dir.path().join("example.toml");
    std::fs::write(&settings, EXAMPLE).unwrap();
    let out = dir.path().join("out");
    cli(&[
        "convert",
        "samples/fh.png",
        "--out",
        out.to_str().unwrap(),
        "--settings",
        settings.to_str().unwrap(),
    ]);
    assert!(out.join("fh-thumb.avif").exists(), "{:?}", files(&out));
    let s = light_accretor::Source::open(&out.join("fh-thumb.avif")).unwrap();
    assert_eq!((s.image.get_width(), s.image.get_height()), (1024, 576));
}

#[test]
fn ac_cli_002_2_set_applies_to_every_output() {
    let outputs = parse_outputs(Some(EXAMPLE), &[("quality".into(), "50".into())]).unwrap();
    assert!(outputs.iter().all(|o| o.quality == Some(50)));
}

#[test]
fn ac_cli_002_3_bad_settings_name_the_output_and_the_key() {
    let dir = temp();
    for (toml, key) in [
        (
            "[[output]]\nname = \"a\"\nformat = \"png\"\nqualty = 50\n",
            "qualty",
        ),
        (
            "[[output]]\nname = \"a\"\nformat = \"jpeg\"\nquality = 0\n",
            "quality",
        ),
        (
            "[[output]]\nname = \"a\"\nformat = \"png\"\nfit = \"fill\"\nwidth = 10\n",
            "height",
        ),
    ] {
        let settings = dir.path().join("bad.toml");
        std::fs::write(&settings, toml).unwrap();
        let out = dir.path().join("out");
        let run = cli(&[
            "convert",
            "samples/settings.png",
            "--out",
            out.to_str().unwrap(),
            "--settings",
            settings.to_str().unwrap(),
        ]);
        let err = text(&run.stderr);
        assert_eq!(run.status.code(), Some(2), "{key}: {err}");
        assert!(err.contains("\"a\"") && err.contains(key), "{key}: {err}");
        assert!(files(&out).is_empty(), "{key}: wrote {:?}", files(&out));
    }
}

// ---------------------------------------------------------------- REQ-CLI-003

#[test]
fn ac_cli_003_1_a_folder_adds_its_supported_files() {
    let dir = temp();
    let out = dir.path().join("out");
    let run = cli(&[
        "convert",
        "samples",
        "--out",
        out.to_str().unwrap(),
        "--set",
        "format=png",
    ]);
    let written = files(&out);
    // android.jpg, a gain map JPEG, waits for part 2.
    assert_eq!(
        written,
        ["android2-out.png", "fh-out.png", "settings-out.png"],
        "{}",
        text(&run.stderr)
    );
    let lines = text(&run.stdout);
    assert_eq!(lines.lines().count(), 3, "{lines}");
    assert!(
        text(&run.stderr).contains("android.jpg"),
        "{}",
        text(&run.stderr)
    );
}

#[test]
fn ac_cli_003_2_a_bad_file_doesnt_stop_the_others() {
    let dir = temp();
    let bad = dir.path().join("bad.jpg");
    std::fs::write(&bad, "this is text").unwrap();
    let out = dir.path().join("out");
    let run = cli(&[
        "convert",
        "samples/settings.png",
        bad.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
        "--set",
        "format=webp",
    ]);
    assert_eq!(files(&out), ["settings-out.webp"]);
    let err = text(&run.stderr);
    assert!(
        err.contains("bad.jpg") && err.contains("not supported"),
        "{err}"
    );
    assert_eq!(run.status.code(), Some(1));
}

#[test]
fn ac_cli_003_3_results_are_overwritten() {
    let dir = temp();
    let out = dir.path().join("out");
    let args = [
        "convert",
        "samples/settings.png",
        "--out",
        out.to_str().unwrap(),
        "--set",
        "format=png",
    ];
    assert!(cli(&args).status.success());
    let result = out.join("settings-out.png");
    let first = std::fs::read(&result).unwrap();
    std::fs::write(&result, b"stale").unwrap();
    assert!(cli(&args).status.success());
    assert_eq!(std::fs::read(&result).unwrap(), first);
}

// ---------------------------------------------------------------- REQ-CLI-004

/// The lines `inspect` prints for each file.
fn inspect(args: &[&str]) -> Vec<(String, String)> {
    let mut all = vec!["inspect"];
    all.extend(args);
    let out = text(&cli(&all).stdout);
    out.split("\n\n")
        .filter(|b| !b.trim().is_empty())
        .map(|b| {
            let (name, rest) = b.trim().split_once('\n').unwrap_or((b.trim(), ""));
            (name.replace('\\', "/"), rest.to_string())
        })
        .collect()
}

#[test]
fn ac_cli_004_1_inspect_prints_the_recognised_encoding() {
    let blocks = inspect(&["samples"]);
    let find = |file: &str| {
        blocks
            .iter()
            .find(|(n, _)| n.ends_with(file))
            .map(|(_, b)| b.clone())
            .unwrap_or_else(|| panic!("no block for {file}"))
    };
    for (file, line) in [
        (
            "resolve/pq.png",
            "HDR: transfer function PQ, colour primaries BT.2020, from the ICC profile's cicp tag (step 2)",
        ),
        (
            "resolve/hlg.png",
            "HDR: transfer function HLG, colour primaries BT.2020, from the ICC profile's cicp tag (step 2)",
        ),
        (
            "lr/sample.avif",
            "HDR: transfer function PQ, colour primaries BT.2020, from CICP (step 1)",
        ),
        (
            "lr/sample.jxl",
            "HDR: transfer function PQ, colour primaries BT.2020, from CICP (step 1)",
        ),
        (
            "lr/sample.jpg",
            "HDR: transfer function sRGB, colour primaries Display P3, from the ICC profile (step 3) and the gain map (step 4)",
        ),
        (
            "lr/sample-sdr.jpg",
            "SDR: transfer function the profile's, colour primaries Adobe RGB, from the ICC profile (step 3)",
        ),
        (
            "fh.png",
            "HDR: transfer function PQ, colour primaries BT.2020, from CICP (step 1)",
        ),
        (
            "android.jpg",
            "HDR: transfer function sRGB, colour primaries Display P3, from the ICC profile (step 3) and the gain map (step 4)",
        ),
        (
            "android2.jpg",
            "SDR: transfer function sRGB, colour primaries sRGB, from the ICC profile (step 3)",
        ),
        (
            "generated/android2-rotated.jpg",
            "SDR: transfer function sRGB, colour primaries sRGB, from the ICC profile (step 3)",
        ),
        (
            "lr/sample-sdr2.jpg",
            "SDR: transfer function sRGB, colour primaries Display P3, from the ICC profile (step 3)",
        ),
        (
            "generated/prophoto-sdr.jxl",
            "SDR: transfer function the profile's, colour primaries custom, from the ICC profile (step 3)",
        ),
        (
            "generated/davinci-wg-pq.jxl",
            "HDR: transfer function PQ, colour primaries custom, from the ICC profile (step 3)",
        ),
        (
            "lr/sample-large.jxl",
            "HDR: transfer function PQ, colour primaries BT.2020, from CICP (step 1)",
        ),
        (
            "settings.png",
            "SDR: transfer function sRGB, colour primaries sRGB, from nothing (step 5)",
        ),
    ] {
        let block = find(file);
        assert!(block.contains(line), "{file}:\n{block}");
    }
}

#[test]
fn ac_cli_004_2_orientation_dpi_and_gps() {
    let b = inspect(&["samples/generated/android2-rotated.jpg"]);
    assert!(
        b[0].1.contains("orientation: 6") && b[0].1.contains("upright 4080×3072"),
        "{}",
        b[0].1
    );
    let b = inspect(&["samples/lr/sample-sdr.jpg"]);
    assert!(b[0].1.contains("DPI: 240"), "{}", b[0].1);
    let b = inspect(&["samples/android.jpg"]);
    let metadata = b[0]
        .1
        .lines()
        .find(|l| l.contains("metadata:"))
        .unwrap_or_default()
        .to_string();
    assert!(metadata.contains("GPS"), "{metadata}");
}

// ---------------------------------------------------------------- REQ-CLI-005

#[test]
fn ac_cli_005_1_check_passes() {
    let dir = temp();
    let out = dir.path().join("check");
    let run = cli(&["check", "--out", out.to_str().unwrap()]);
    let stdout = text(&run.stdout);
    let failed: Vec<&str> = stdout.lines().filter(|l| l.starts_with("FAIL")).collect();
    assert!(
        run.status.success(),
        "{}\n{}",
        failed.join("\n"),
        text(&run.stderr)
    );
    let results = files(&out.join("results"));
    assert_eq!(results.len(), check::rows().len());
    assert!(out.join("report.md").exists() && out.join("index.html").exists());
}

#[test]
fn ac_cli_005_2_a_wrong_reference_fails() {
    init();
    let dir = temp();
    let rows: Vec<check::Row> = check::rows()
        .into_iter()
        .filter(|r| r.section == "Repaired HDR PNGs")
        .collect();
    let mut results = check::run_rows(&rows, &check::samples_dir(), dir.path(), |_| {}).unwrap();
    assert!(results.iter().all(|r| r.passed()));
    // A deliberately wrong reference: S1's decode 10% brighter.
    let r = &mut results[0];
    let opened = check::open_input(&r.row.input, &check::samples_dir()).unwrap();
    let mut expected = check::expected(&opened.working, &r.row.output).unwrap();
    for v in &mut expected.reference.data {
        *v *= 1.1;
    }
    let path = dir.path().join(r.file.as_ref().unwrap());
    r.evaluation = check::evaluate(
        &path,
        r.resolved.as_ref().unwrap(),
        &expected,
        check::Class::Exact,
    );
    assert!(!r.passed());
    check::write_report(dir.path(), &results).unwrap();
    let report = std::fs::read_to_string(dir.path().join("report.md")).unwrap();
    assert!(
        report.contains("**FAIL**") && report.contains("1 failed"),
        "{report}"
    );
}

#[test]
fn ac_cli_005_3_the_page_opens_from_the_folder() {
    init();
    let dir = temp();
    let rows: Vec<check::Row> = check::rows()
        .into_iter()
        .filter(|r| r.section == "Custom primaries" || r.section == "Transparency")
        .collect();
    let results = check::run_rows(&rows, &check::samples_dir(), dir.path(), |_| {}).unwrap();
    check::write_report(dir.path(), &results).unwrap();
    let html = std::fs::read_to_string(dir.path().join("index.html")).unwrap();
    assert!(!html.contains("http://") && !html.contains("https://"));
    let mut images = 0;
    for part in html.split("src=\"").skip(1) {
        let src = &part[..part.find('"').unwrap()];
        assert!(dir.path().join(src).exists(), "{src} is missing");
        images += 1;
    }
    // Each result above its reference; S12's beside S4.
    assert!(
        images >= 2 * rows.len(),
        "{images} images for {} rows",
        rows.len()
    );
}
