//! REQ-CLI: the CLI (docs/requirements/cli.md). Tests are named after the
//! acceptance criteria they prove.
//!
//! Waiting for later parts:
//! - AC-CLI-001.3 (no package contains the CLI): the packages (REQ-PKG).
//! - AC-CLI-002.1's DPI and metadata of `fh-print.jpg` (REQ-META); the
//!   settings it reads are checked here.
//! - AC-CLI-004's peak of a gain map JPEG (part 2b).
//! - AC-CLI-005.4 is the owner's browser check.

mod common;

use std::path::Path;
use std::process::{Command, Output as Run};

use common::*;
use light_accretor::check;
use light_accretor::metadata::{app13, dpi};
use light_accretor::settings::{Anchor, Fit, Format, HdrHandling, Metadata, parse_outputs};
use light_accretor::vips;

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
    // Both results are written: the print is the tone-mapped SDR JPEG of S7.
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
    // The print: an SDR JPEG of the HDR source (REQ-HDR-003); its DPI and
    // metadata wait for REQ-META.
    assert!(out.join("fh-print.jpg").exists(), "{:?}", files(&out));
    let p = light_accretor::Source::open(&out.join("fh-print.jpg")).unwrap();
    assert_eq!(p.loader, "jpegload");
    assert!(!p.encoding.is_hdr(), "{:?}", p.encoding);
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
    assert_eq!(
        written,
        [
            "android-out.png",
            "android2-out.png",
            "fh-out.png",
            "settings-out.png"
        ],
        "{}",
        text(&run.stderr)
    );
    let lines = text(&run.stdout);
    assert_eq!(lines.lines().count(), 4, "{lines}");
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

/// The line `inspect` prints for a gain map JPEG's gain map (REQ-CLI-004:
/// "the gain map's size, bands and headroom"; it has no criterion of its own).
fn gain_map_line(file: &str) -> String {
    let b = inspect(&[file]);
    b[0].1
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("gain map:"))
        .unwrap_or_else(|| panic!("no gain map line for {file}:\n{}", b[0].1))
        .to_string()
}

#[test]
fn ac_cli_004_the_gain_map_line_has_size_bands_and_headroom() {
    // The numbers of AC-HDR-006.2's sources: S5 has a 3-band gain map at full
    // size and a headroom of 3.5; S8's is 1 band, 505×505, headroom 5.36.
    assert_eq!(
        gain_map_line("samples/lr/sample.jpg"),
        "gain map: 800×450, 3 bands, headroom 3.50×"
    );
    assert_eq!(
        gain_map_line("samples/android.jpg"),
        "gain map: 505×505, 1 band, headroom 5.36×"
    );
    // A JPEG without a gain map has no such line.
    let b = inspect(&["samples/android2.jpg"]);
    assert!(!b[0].1.contains("gain map:"), "{}", b[0].1);
}

/// The line `inspect` prints for the peak brightness of an HDR file
/// (REQ-CLI-004: "the peak brightness and where it came from"; it has no
/// criterion of its own).
fn peak_line(file: &str) -> String {
    let b = inspect(&[file]);
    b[0].1
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("peak brightness:"))
        .unwrap_or_else(|| panic!("no peak brightness line for {file}:\n{}", b[0].1))
        .to_string()
}

#[test]
fn ac_cli_004_peak_is_printed_with_its_origin() {
    // S3 has a MaxCLL of 704 nits (AC-HDR-003.3).
    let l = peak_line("samples/lr/sample.avif");
    assert!(
        l.contains("704 nits")
            && l.contains("3.47× SDR white")
            && l.contains("content light level"),
        "{l}"
    );
    // S1 has none: its peak is measured.
    let l = peak_line("samples/resolve/pq.png");
    assert!(
        l.contains("measured") && l.contains("nits") && l.contains("× SDR white"),
        "{l}"
    );
    // S13's is the JPEG XL intensity target of 604 nits, without decoding it.
    let l = peak_line("samples/lr/sample-large.jxl");
    assert!(
        l.contains("604 nits") && l.contains("intensity target"),
        "{l}"
    );
    // A file whose pixels are damaged still has its content light level:
    // S7 cut off in the middle of its image data (cLLI comes before it).
    let dir = temp();
    let bytes = std::fs::read("samples/fh.png").unwrap();
    let cut = dir.path().join("fh-cut.png");
    std::fs::write(&cut, &bytes[..bytes.len() * 3 / 5]).unwrap();
    let l = peak_line(cut.to_str().unwrap());
    assert!(
        l.contains("562 nits") && l.contains("content light level"),
        "{l}"
    );
    // An SDR file has no peak to print.
    let b = inspect(&["samples/settings.png"]);
    assert!(!b[0].1.contains("peak brightness"), "{}", b[0].1);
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

// The HDR sections of the test profile.

fn rows_of(section: &str) -> Vec<check::Row> {
    check::rows()
        .into_iter()
        .filter(|r| r.section == section)
        .collect()
}

fn sample_id(r: &check::Row) -> String {
    match &r.input {
        check::Input::Sample(id, _) => (*id).to_string(),
        check::Input::Reference(name) => (*name).to_string(),
        check::Input::Made(id, _, _) => (*id).to_string(),
    }
}

fn ids(rows: &[check::Row]) -> Vec<String> {
    let mut v: Vec<String> = rows.iter().map(sample_id).collect();
    v.sort();
    v.dedup();
    v
}

#[test]
fn ac_cli_005_1_the_profile_has_the_hdr_sections() {
    // PQ ↔ HLG: PNG, AVIF and JPEG XL with HLG and PQ, for six sources.
    let rows = rows_of("PQ ↔ HLG");
    assert_eq!(ids(&rows), ["S1", "S13", "S2", "S3", "S4", "S7"]);
    assert_eq!(rows.len(), 6 * 6);
    for r in &rows {
        assert!(
            matches!(r.output.format, Format::Png | Format::Avif | Format::JpegXl),
            "{}",
            r.output.name
        );
        assert!(matches!(
            r.output.hdr,
            Some(HdrHandling::Hlg | HdrHandling::Pq)
        ));
        let long2000 = r.output.fit == Fit::LongEdge(2000);
        assert_eq!(long2000, sample_id(r) == "S13", "{}", r.output.name);
    }
    // Tone mapping: SDR PNG, JPEG and WebP at knee 0.75 for eight sources,
    // and S3 also at 0.5 and 0.95.
    let rows = rows_of("Tone mapping");
    assert_eq!(
        ids(&rows),
        ["S1", "S13", "S2", "S3", "S4", "S7", "patches", "ramp"]
    );
    assert_eq!(rows.len(), 8 * 3 + 3 * 2);
    for r in &rows {
        assert_eq!(r.output.hdr, Some(HdrHandling::Sdr), "{}", r.output.name);
        assert!(matches!(
            r.output.format,
            Format::Png | Format::Jpeg | Format::Webp
        ));
        // S13 at a long edge of 2000 (owner decision, 2026-12-16).
        assert_eq!(
            r.output.fit == Fit::LongEdge(2000),
            sample_id(r) == "S13",
            "{}",
            r.output.name
        );
        // `patches` is written as lossless WebP (owner decision, 2026-12-16);
        // every other WebP is lossy.
        if r.output.format == Format::Webp {
            assert_eq!(r.output.lossless, sample_id(r) == "patches");
        }
        let knees_of_s3 = sample_id(r) == "S3";
        assert!(
            r.output.knee == 0.75 || (knees_of_s3 && [0.5, 0.95].contains(&r.output.knee)),
            "{} {}",
            sample_id(r),
            r.output.knee
        );
    }
    // SDR sources, HDR outputs: every format by default, JPEG included
    // (AC-HDR-001.2: an SDR source gives an SDR JPEG).
    let rows = rows_of("SDR sources, HDR outputs");
    assert_eq!(ids(&rows), ["S10", "S14"]);
    assert_eq!(rows.len(), 2 * 5);
    assert!(rows.iter().all(|r| r.output.hdr.is_none()));
    assert_eq!(
        rows.iter()
            .filter(|r| r.output.format == Format::Jpeg)
            .count(),
        2
    );
    // Every row names its result differently (libvips caches loads by name).
    let all = check::rows();
    let mut names: Vec<String> = all
        .iter()
        .map(|r| format!("{}/{}/{}", r.section, r.input.label(), r.output.name))
        .collect();
    let n = names.len();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), n);
    // The page has the sections.
    for s in ["PQ ↔ HLG", "Tone mapping", "SDR sources, HDR outputs"] {
        assert!(check::SECTIONS.iter().any(|(name, _)| *name == s), "{s}");
    }
}

#[test]
fn ac_cli_005_1_the_profile_has_the_gain_map_sections() {
    // Gain map resizing: S5 and S8, a box of 400×400 and a fill of 300×300
    // with each anchor.
    let rows = rows_of("Gain map resizing");
    assert_eq!(ids(&rows), ["S5", "S8"]);
    assert_eq!(rows.len(), 2 * 4);
    for r in &rows {
        assert_eq!(r.output.format, Format::Jpeg, "{}", r.output.name);
        assert!(
            matches!(
                r.output.fit,
                Fit::Box {
                    width: Some(400),
                    height: Some(400)
                } | Fit::Fill {
                    width: 300,
                    height: 300
                }
            ),
            "{}",
            r.output.name
        );
    }
    let anchors: Vec<_> = rows
        .iter()
        .filter(|r| matches!(r.output.fit, Fit::Fill { .. }) && sample_id(r) == "S5")
        .map(|r| r.output.anchor)
        .collect();
    assert_eq!(
        anchors,
        [Anchor::Left, Anchor::Centre, Anchor::Right],
        "S5's fills"
    );

    // Making gain map JPEGs: nine HDR sources, default settings; the
    // synthetic references stand for HDR sources.
    let rows = rows_of("Making gain map JPEGs");
    assert_eq!(
        ids(&rows),
        [
            "S1",
            "S13",
            "S2",
            "S3",
            "S4",
            "S7",
            "highlights",
            "patches",
            "ramp"
        ]
    );
    assert_eq!(rows.len(), 9);
    for r in &rows {
        assert_eq!(r.output.format, Format::Jpeg);
        assert_eq!(r.output.hdr, None, "default settings");
        assert_eq!(r.output.fit, Fit::None);
        assert_eq!(
            r.hdr_reference,
            matches!(r.input, check::Input::Reference(_)),
            "{}",
            r.input.label()
        );
    }

    // Gain map JPEG sources: five results of each of S5 and S8.
    let rows = rows_of("Gain map JPEG sources");
    assert_eq!(ids(&rows), ["S5", "S8"]);
    assert_eq!(rows.len(), 2 * 5);
    let s5: Vec<_> = rows.iter().filter(|r| sample_id(r) == "S5").collect();
    let kinds: Vec<_> = s5.iter().map(|r| (r.output.format, r.output.hdr)).collect();
    assert_eq!(
        kinds,
        [
            (Format::JpegXl, Some(HdrHandling::Pq)),
            (Format::Avif, Some(HdrHandling::Hlg)),
            (Format::Jpeg, None),
            (Format::Png, Some(HdrHandling::Sdr)),
            (Format::Jpeg, Some(HdrHandling::Sdr)),
        ]
    );
    assert!(s5.iter().all(|r| r.output.fit == Fit::None));

    // The page has the sections, in the profile's order.
    let names: Vec<&str> = check::SECTIONS.iter().map(|(n, _)| *n).collect();
    let at = |s: &str| {
        names
            .iter()
            .position(|n| *n == s)
            .unwrap_or_else(|| panic!("no section {s}"))
    };
    assert!(at("Resizing HDR") < at("Gain map resizing"));
    assert!(at("Gain map resizing") < at("PQ ↔ HLG"));
    assert!(at("Tone mapping") < at("Making gain map JPEGs"));
    assert!(at("Making gain map JPEGs") < at("Gain map JPEG sources"));
    assert!(at("Gain map JPEG sources") < at("SDR sources, HDR outputs"));
}

/// Runs the rows of a section whose source is among `inputs`.
fn run_section(section: &str, inputs: &[&str], dir: &Path) -> Vec<check::RowResult> {
    init();
    let rows: Vec<check::Row> = rows_of(section)
        .into_iter()
        .filter(|r| inputs.contains(&sample_id(r).as_str()))
        .collect();
    assert!(!rows.is_empty(), "no {section} rows for {inputs:?}");
    check::run_rows(&rows, &check::samples_dir(), dir, |_| {}).unwrap()
}

fn failures(results: &[check::RowResult]) -> Vec<String> {
    results
        .iter()
        .filter(|r| !r.passed())
        .map(|r| {
            format!(
                "{} {}: {}",
                r.row.input.label(),
                r.row.output.name,
                r.evaluation.problems.join("; ")
            )
        })
        .collect()
}

#[test]
fn ac_cli_005_1_tone_mapping_rows_pass_in_the_tone_mapped_class() {
    let dir = temp();
    let results = run_section("Tone mapping", &["S3", "patches"], dir.path());
    assert_eq!(
        results.len(),
        3 * 3 + 3,
        "S3 at three knees, patches at one"
    );
    assert_eq!(failures(&results), Vec::<String>::new());
    let mut converted = 0;
    for r in &results {
        let resolved = r.resolved.as_ref().unwrap();
        assert_eq!(resolved.tone_map, Some(r.row.output.knee));
        let class = r.evaluation.class.unwrap();
        // Lossless 8 bit is "8 bit, converted" (`patches` as lossless WebP
        // too, owner decision 2026-12-16); S3's PNG is 16 bit, which keeps
        // its own class (Exact); the rest is Lossy.
        let want = match (r.row.output.is_lossless(), resolved.depth) {
            (false, _) => check::Class::Lossy,
            (true, 8) => check::Class::Bit8Converted,
            (true, _) => check::Class::Exact,
        };
        assert_eq!(class, want, "{}", r.row.output.name);
        converted += usize::from(class == check::Class::Bit8Converted);
        assert!(dir.path().join(r.file.as_ref().unwrap()).exists());
    }
    // `patches` as PNG and as lossless WebP are 8 bit, converted.
    assert_eq!(converted, 2);
    // The three knees of S3 are three different pictures.
    let bytes: Vec<Vec<u8>> = results
        .iter()
        .filter(|r| sample_id(&r.row) == "S3" && r.row.output.format == Format::Png)
        .map(|r| std::fs::read(dir.path().join(r.file.as_ref().unwrap())).unwrap())
        .collect();
    assert_eq!(bytes.len(), 3);
    assert!(bytes[0] != bytes[1] && bytes[1] != bytes[2] && bytes[0] != bytes[2]);
}

#[test]
fn ac_cli_005_2_an_untone_mapped_reference_fails_a_tone_mapped_result() {
    let dir = temp();
    let results = run_section("Tone mapping", &["S3"], dir.path());
    let r = results
        .iter()
        .find(|r| r.row.output.format == Format::Png && r.row.output.knee == 0.75)
        .unwrap();
    let opened = check::open_input(&r.row.input, &check::samples_dir()).unwrap();
    // The source clipped at SDR white, as if no tone mapping happened.
    let expected = check::expected(&opened.working, &r.row.output).unwrap();
    let ev = check::evaluate(
        &dir.path().join(r.file.as_ref().unwrap()),
        r.resolved.as_ref().unwrap(),
        &expected,
        check::Class::Bit8Converted,
    );
    assert!(!ev.passed(), "{:?}", ev.stats);
}

#[test]
fn ac_cli_005_1_pq_hlg_and_sdr_source_rows_pass() {
    let dir = temp();
    let results = run_section("PQ ↔ HLG", &["S3"], dir.path());
    assert_eq!(results.len(), 6);
    assert_eq!(failures(&results), Vec::<String>::new());
    let results = run_section("SDR sources, HDR outputs", &["S14"], dir.path());
    assert_eq!(results.len(), 5);
    assert_eq!(failures(&results), Vec::<String>::new());
}

/// Runs the rows of a section that `keep` accepts.
fn run_section_where(
    section: &str,
    keep: impl Fn(&check::Row) -> bool,
    dir: &Path,
) -> Vec<check::RowResult> {
    init();
    let rows: Vec<check::Row> = rows_of(section).into_iter().filter(|r| keep(r)).collect();
    assert!(!rows.is_empty(), "no {section} rows");
    check::run_rows(&rows, &check::samples_dir(), dir, |_| {}).unwrap()
}

#[test]
fn ac_cli_005_1_making_gain_map_jpegs_pass_the_gain_map_class() {
    let dir = temp();
    // S3 (a sample) and the three references; S13 runs in the full check.
    let results = run_section_where(
        "Making gain map JPEGs",
        |r| {
            sample_id(r) != "S13"
                && sample_id(r) != "S1"
                && !["S2", "S4", "S7"].contains(&sample_id(r).as_str())
        },
        dir.path(),
    );
    assert_eq!(results.len(), 4);
    assert_eq!(failures(&results), Vec::<String>::new());
    for r in &results {
        let reference = matches!(r.row.input, check::Input::Reference(_));
        let ev = &r.evaluation;
        assert_eq!(
            ev.class,
            Some(check::Class::GainMap { reference }),
            "{}",
            r.row.input.label()
        );
        assert!(r.resolved.as_ref().unwrap().gain_map);
        // The tags: a 3-band gain map at the image's full size.
        let gm = ev.tags.as_ref().and_then(|t| t.gain_map);
        assert_eq!(gm, Some((r.width, r.height, 3)), "{}", r.row.input.label());
        // The peak rule applies to samples only.
        match (reference, ev.stats.as_ref().and_then(|s| s.peak_kept)) {
            (true, None) => {}
            (false, Some(p)) => assert!(p >= 0.9, "{}: peak kept {p}", r.row.input.label()),
            (_, p) => panic!("{}: peak kept {p:?}", r.row.input.label()),
        }
    }
}

#[test]
fn ac_cli_005_1_gain_map_jpeg_source_rows_pass() {
    let dir = temp();
    let results = run_section("Gain map JPEG sources", &["S5", "S8"], dir.path());
    assert_eq!(results.len(), 10);
    assert_eq!(failures(&results), Vec::<String>::new());
    for r in &results {
        let ev = &r.evaluation;
        let o = &r.row.output;
        let class = ev.class.unwrap();
        let what = format!("{} {}", r.row.input.label(), o.name);
        match (o.format, o.hdr) {
            // The PQ and HLG results against the core's own rendition.
            (Format::JpegXl | Format::Avif, _) => assert_eq!(class, check::Class::Lossy, "{what}"),
            // The gain map JPEG at its own size: Gain map kept, and the gain
            // map keeps its own size.
            (Format::Jpeg, None) => {
                assert_eq!(class, check::Class::GainMapKept, "{what}");
                assert!(
                    ev.tags.as_ref().is_some_and(|t| t.gain_map.is_some()),
                    "{what}"
                );
            }
            // The SDR results against the base image: no gain map.
            _ => assert!(
                ev.tags.as_ref().is_some_and(|t| t.gain_map.is_none()),
                "{what}"
            ),
        }
        assert!(dir.path().join(r.file.as_ref().unwrap()).exists());
    }
    // S8's gain map keeps its size, 505×505 with one band.
    let s8 = results
        .iter()
        .find(|r| {
            sample_id(&r.row) == "S8"
                && r.row.output.format == Format::Jpeg
                && r.row.output.hdr.is_none()
        })
        .unwrap();
    assert_eq!(
        s8.evaluation.tags.as_ref().and_then(|t| t.gain_map),
        Some((505, 505, 1))
    );
}

#[test]
fn ac_cli_005_1_gain_map_resizing_rows_pass() {
    let dir = temp();
    let results = run_section("Gain map resizing", &["S5", "S8"], dir.path());
    assert_eq!(results.len(), 8);
    assert_eq!(failures(&results), Vec::<String>::new());
    for r in &results {
        assert_eq!(r.evaluation.class, Some(check::Class::GainMapResized));
        assert!(
            r.evaluation
                .tags
                .as_ref()
                .is_some_and(|t| t.gain_map.is_some()),
            "{}: no gain map",
            r.row.output.name
        );
        if let Fit::Fill { width, height } = r.row.output.fit {
            assert_eq!((r.width, r.height), (width, height));
        }
    }
}

#[test]
fn ac_cli_005_1_the_sdr_jpeg_rows_have_no_gain_map() {
    let dir = temp();
    let results = run_section_where(
        "SDR sources, HDR outputs",
        |r| r.output.format == Format::Jpeg,
        dir.path(),
    );
    assert_eq!(results.len(), 2);
    assert_eq!(failures(&results), Vec::<String>::new());
    for r in &results {
        assert!(!r.resolved.as_ref().unwrap().gain_map);
        let t = r.evaluation.tags.as_ref().unwrap();
        assert_eq!(t.gain_map, None);
        let loaded =
            light_accretor::Source::open(&dir.path().join(r.file.as_ref().unwrap())).unwrap();
        assert_eq!(loaded.loader, "jpegload");
    }
}

#[test]
fn ac_cli_005_2_a_gain_map_in_an_sdr_jpeg_fails_the_tag_check() {
    init();
    let dir = temp();
    let s = light_accretor::Source::open(&check::samples_dir().join("lr/sample.jpg")).unwrap();
    let w = s.decode().unwrap();
    // A gain map JPEG, and what an SDR JPEG result of the same source is.
    let gain_map = write(&s, &w, &output("gm", Format::Jpeg), dir.path());
    let mut sdr = output("sdr", Format::Jpeg);
    sdr.hdr = Some(HdrHandling::Sdr);
    let sdr = write(&s, &w, &sdr, dir.path());
    assert!(gain_map.resolved.gain_map && !sdr.resolved.gain_map);
    let tags = check::tags::read(&gain_map.path, Format::Jpeg).unwrap();
    let problems = check::tags::check(&tags, &sdr.resolved);
    assert!(
        problems.iter().any(|p| p.contains("gain map")),
        "{problems:?}"
    );
    // And the other way round: an SDR JPEG where a gain map JPEG is due.
    let tags = check::tags::read(&sdr.path, Format::Jpeg).unwrap();
    let problems = check::tags::check(&tags, &gain_map.resolved);
    assert!(
        problems.iter().any(|p| p.contains("gain map")),
        "{problems:?}"
    );
}

// ---------------------------------------------------------------- Metadata

const PRESETS: [(&str, Metadata); 3] = [
    ("keep-all", Metadata::KeepAll),
    ("keep-all-but-gps", Metadata::KeepAllButGps),
    ("remove-all", Metadata::RemoveAll),
];

#[test]
fn ac_cli_005_1_the_profile_has_the_metadata_section() {
    // S6 with IPTC, S8, S10 rotated and S7: each preset in each format with
    // the DPI empty (3 × 5), and each format with DPI 300 (5): 20 rows each.
    let rows = rows_of("Metadata");
    assert_eq!(ids(&rows), ["S10", "S6", "S7", "S8"]);
    assert_eq!(rows.len(), 4 * (3 * 5 + 5));
    let labels: Vec<String> = [
        "S6 with IPTC",
        "S8 android.jpg",
        "S10 generated/android2-rotated.jpg",
        "S7 fh.png",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    for label in &labels {
        let mine: Vec<&check::Row> = rows.iter().filter(|r| r.input.label() == *label).collect();
        assert_eq!(mine.len(), 20, "{label}");
        // The section is about metadata, not pixels: a long edge of 1000,
        // every other setting at its default.
        let mut want = Vec::new();
        for f in Format::ALL {
            for (key, preset) in PRESETS {
                let mut o = output(&format!("{}-{key}", f.key()), f);
                o.metadata = preset;
                o.fit = Fit::LongEdge(1000);
                want.push(o);
            }
        }
        for f in Format::ALL {
            let mut o = output(&format!("{}-dpi300", f.key()), f);
            o.dpi = Some(300);
            o.fit = Fit::LongEdge(1000);
            want.push(o);
        }
        for o in &want {
            assert!(
                mine.iter().any(|r| r.output == *o),
                "{label}: no row for {o:?}"
            );
        }
    }
    // The page has the section, last, and says that its checks are automated.
    let (name, text) = check::SECTIONS.last().unwrap();
    assert_eq!(*name, "Metadata");
    assert!(text.contains("automated"), "{text}");
    // Every row of the profile still names its result differently.
    let mut names: Vec<String> = check::rows()
        .iter()
        .map(|r| format!("{}/{}/{}", r.section, r.input.label(), r.output.name))
        .collect();
    let n = names.len();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), n);
}

#[test]
fn ac_cli_005_1_the_check_makes_s6_with_iptc() {
    init();
    let dir = temp();
    let path = check::make_s6_with_iptc(&check::samples_dir(), dir.path()).unwrap();
    assert_eq!(path, dir.path().join("sources").join("s6-iptc.jpg"));
    let s = light_accretor::Source::open(&path).unwrap();
    // S6's own metadata is still there, and so is its DPI.
    assert_eq!(dpi::of_source(&s), Some(240.0));
    let block = vips::blob(&s.image, "iptc-data").expect("an APP13 block");
    let records = app13::iptc_records(&block);
    for (dataset, value) in [
        (25, "Light Accretor"),
        (25, "metadata"),
        (80, "Test author"),
    ] {
        assert!(
            records
                .iter()
                .any(|(r, d, v)| (*r, *d, v.as_slice()) == (2, dataset, value.as_bytes())),
            "no record 2:{dataset} {value}: {records:?}"
        );
    }
    // The check opens it as an input of its own, into the output folder.
    let opened = check::open_input_in(
        &check::Input::Made("S6", "with IPTC", "sources/s6-iptc.jpg"),
        &check::samples_dir(),
        dir.path(),
    )
    .unwrap();
    assert!(opened.source.is_some());
}

/// S10 rotated, Keep all and Keep all but GPS as JPEGs, run by the check.
fn run_s10_rotated_metadata(dir: &Path) -> Vec<check::RowResult> {
    run_section_where(
        "Metadata",
        |r| {
            sample_id(r) == "S10"
                && ["jpeg-keep-all", "jpeg-keep-all-but-gps"].contains(&r.output.name.as_str())
        },
        dir,
    )
}

#[test]
fn ac_cli_005_1_metadata_rows_pass_and_the_report_shows_what_they_carry() {
    let dir = temp();
    let results = run_s10_rotated_metadata(dir.path());
    assert_eq!(results.len(), 2);
    assert_eq!(failures(&results), Vec::<String>::new());
    let found = |name: &str| {
        results
            .iter()
            .find(|r| r.row.output.name == name)
            .and_then(|r| r.evaluation.metadata.clone())
            .unwrap_or_else(|| panic!("no metadata line for {name}"))
    };
    // S10 rotated has GPS: Keep all keeps it, Keep all but GPS doesn't.
    let all = found("jpeg-keep-all");
    assert!(
        all.contains("EXIF") && all.contains("GPS") && !all.contains("no GPS"),
        "{all}"
    );
    let but_gps = found("jpeg-keep-all-but-gps");
    assert!(but_gps.contains("EXIF (no GPS)"), "{but_gps}");
    for line in [&all, &but_gps] {
        assert!(
            line.contains("orientation 1") && line.contains("ICC"),
            "{line}"
        );
    }
    // report.md has the kinds beside the usual line; index.html has no
    // pictures for the section (it has nothing to look at).
    check::write_report(dir.path(), &results).unwrap();
    let report = std::fs::read_to_string(dir.path().join("report.md")).unwrap();
    assert!(
        report.contains("## Metadata") && report.contains("EXIF (no GPS)"),
        "{report}"
    );
    let html = std::fs::read_to_string(dir.path().join("index.html")).unwrap();
    let (_, section) = html
        .split_once(">Metadata</h2>")
        .expect("the page has the Metadata section");
    assert!(
        !section.contains("<img"),
        "pictures in the Metadata section"
    );
    assert!(section.contains("orientation 1"), "no report line");
    assert!(!html.contains("http://") && !html.contains("https://"));
}

#[test]
fn ac_cli_005_2_a_wrong_metadata_expectation_fails() {
    let dir = temp();
    let results = run_s10_rotated_metadata(dir.path());
    let r = results
        .iter()
        .find(|r| r.row.output.name == "jpeg-keep-all")
        .unwrap();
    let opened = check::open_input(&r.row.input, &check::samples_dir()).unwrap();
    let source = opened.source.unwrap();
    let path = dir.path().join(r.file.as_ref().unwrap());
    let resolved = r.resolved.as_ref().unwrap();
    // As the row says, the result is right.
    let right = check::metadata::check(&path, &source, &r.row.output, resolved);
    assert_eq!(right.problems, Vec::<String>::new());
    // A Keep all result, expected to have no GPS or to have nothing at all,
    // or to have another DPI, names the kind that is wrong.
    let mut but_gps = r.row.output.clone();
    but_gps.metadata = Metadata::KeepAllButGps;
    let mut remove_all = r.row.output.clone();
    remove_all.metadata = Metadata::RemoveAll;
    let mut other_dpi = r.row.output.clone();
    other_dpi.dpi = Some(300);
    let mut failed = Vec::new();
    for (wrong, kind) in [
        (&but_gps, "GPS"),
        (&remove_all, "XMP"),
        (&remove_all, "EXIF"),
        (&other_dpi, "DPI"),
    ] {
        let found = check::metadata::check(&path, &source, wrong, resolved);
        assert!(
            found
                .problems
                .iter()
                .any(|p| p.starts_with("metadata: ") && p.contains(kind)),
            "{kind}: {:?}",
            found.problems
        );
        failed.extend(found.problems);
    }
    // The problems fail the row and show in report.md.
    let mut row = results
        .into_iter()
        .find(|x| x.row.output.name == "jpeg-keep-all")
        .unwrap();
    row.evaluation.problems.extend(failed);
    assert!(!row.passed());
    check::write_report(dir.path(), &[row]).unwrap();
    let report = std::fs::read_to_string(dir.path().join("report.md")).unwrap();
    assert!(
        report.contains("**FAIL**") && report.contains("metadata: ") && report.contains("1 failed"),
        "{report}"
    );
}

// ---------------------------------------------------------------- REQ-CLI-006

fn profile_cli(folder: &Path, args: &[&str]) -> Run {
    let folder = folder.to_str().expect("a UTF-8 path");
    let mut all = vec!["profile"];
    all.extend_from_slice(args);
    all.extend_from_slice(&["--profiles", folder]);
    cli(&all)
}

fn settings_file(dir: &Path, text: &str) -> String {
    let path = dir.join("settings.toml");
    std::fs::write(&path, text).unwrap();
    path.to_str().unwrap().to_string()
}

#[test]
fn ac_cli_006_help_lists_profile() {
    let run = cli(&["--help"]);
    assert!(run.status.success());
    // The command's own line in the list of commands, not the word in
    // another command's description.
    assert!(
        text(&run.stdout)
            .lines()
            .any(|l| l.trim_start().starts_with("profile ")),
        "{}",
        text(&run.stdout)
    );
}

#[test]
fn ac_cli_006_1_save_then_show_keeps_only_the_keys_the_file_sets() {
    let dir = temp();
    let profiles = dir.path().join("profiles");
    let file = settings_file(dir.path(), EXAMPLE);
    let run = profile_cli(&profiles, &["save", "Blog", "--settings", &file]);
    assert!(run.status.success(), "{}", text(&run.stderr));
    let run = profile_cli(&profiles, &["show", "blog"]);
    assert!(run.status.success(), "{}", text(&run.stderr));
    let shown: toml::Table = text(&run.stdout).parse().expect("TOML");
    assert_eq!(shown["name"].as_str(), Some("Blog"));
    let outputs = shown["output"].as_array().unwrap();
    assert_eq!(outputs.len(), 2);
    let keys = |i: usize| -> Vec<String> {
        let mut k: Vec<String> = outputs[i].as_table().unwrap().keys().cloned().collect();
        k.sort();
        k
    };
    assert_eq!(outputs[0]["name"].as_str(), Some("thumb"));
    assert_eq!(keys(0), ["fit", "format", "long-edge", "name"]);
    assert_eq!(outputs[0]["long-edge"].as_integer(), Some(1024));
    assert_eq!(outputs[1]["name"].as_str(), Some("print"));
    assert_eq!(keys(1), ["dpi", "format", "hdr", "metadata", "name"]);
}

#[test]
fn ac_cli_006_2_duplicate_list_and_delete() {
    let dir = temp();
    let profiles = dir.path().join("profiles");
    let file = settings_file(dir.path(), EXAMPLE);
    assert!(
        profile_cli(&profiles, &["save", "Blog", "--settings", &file])
            .status
            .success()
    );
    let run = profile_cli(&profiles, &["duplicate", "Blog"]);
    assert!(run.status.success(), "{}", text(&run.stderr));
    let run = profile_cli(&profiles, &["list"]);
    assert!(run.status.success());
    let names: Vec<String> = text(&run.stdout)
        .lines()
        .filter(|l| !l.starts_with(' '))
        .map(str::to_string)
        .collect();
    assert_eq!(names, ["Blog", "Blog copy"]);
    let run = profile_cli(&profiles, &["delete", "Blog copy"]);
    assert!(run.status.success(), "{}", text(&run.stderr));
    let run = profile_cli(&profiles, &["list"]);
    let list = text(&run.stdout);
    assert!(list.starts_with("Blog\n  thumb\n  print\n"), "{list}");
    assert!(!list.contains("copy"), "{list}");
}

#[test]
fn ac_cli_006_3_an_invalid_output_name_exits_with_2_and_creates_nothing() {
    let dir = temp();
    let profiles = dir.path().join("profiles");
    let file = settings_file(
        dir.path(),
        "[[output]]\nname = \"a/b\"\nformat = \"jpeg\"\n",
    );
    let run = profile_cli(&profiles, &["save", "Blog", "--settings", &file]);
    assert_eq!(run.status.code(), Some(2), "{}", text(&run.stderr));
    assert!(files(&profiles).is_empty());
    // The broken name is reported once, not by two checks.
    assert_eq!(
        text(&run.stderr).lines().count(),
        1,
        "{}",
        text(&run.stderr)
    );
}

#[test]
fn ac_cli_006_1_a_name_with_spaces_around_it_is_saved_trimmed() {
    let dir = temp();
    let profiles = dir.path().join("profiles");
    let file = settings_file(dir.path(), EXAMPLE);
    for _ in 0..2 {
        // The second save replaces the outputs of the profile it made.
        let run = profile_cli(&profiles, &["save", " Blog ", "--settings", &file]);
        assert!(run.status.success(), "{}", text(&run.stderr));
    }
    let run = profile_cli(&profiles, &["list"]);
    assert_eq!(
        text(&run.stdout),
        "Blog
  thumb
  print
"
    );
    assert_eq!(files(&profiles).len(), 1);
    assert!(profile_cli(&profiles, &["show", " blog "]).status.success());
    assert!(
        profile_cli(&profiles, &["delete", " Blog "])
            .status
            .success()
    );
    assert!(files(&profiles).is_empty());
}

// ---------------------------------------------------------------- REQ-CLI-007

#[test]
fn ac_cli_001_help_lists_five_commands() {
    let run = cli(&["--help"]);
    assert!(run.status.success());
    let help = text(&run.stdout);
    for command in ["inspect", "convert", "check", "profile", "run"] {
        assert!(
            help.lines()
                .any(|l| l.trim_start().starts_with(&format!("{command} "))),
            "{command}: {help}"
        );
    }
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

const SAME_PNG_NAME: &str = r#"
[[output]]
name = "a"
format = "png"
pattern = "{name}"
folder = "out"

[[output]]
name = "b"
format = "png"
pattern = "{name}"
folder = "out"
"#;

const RESULTS: [&str; 4] = [
    "android2-thumb.avif",
    "android2-full.jpg",
    "fh-thumb.avif",
    "fh-full.jpg",
];

/// A temporary folder with the two samples and a profile "Web" made from
/// `settings` in `profiles/`.
fn run_setup(settings: &str) -> tempfile::TempDir {
    let dir = temp();
    for sample in ["android2.jpg", "fh.png"] {
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("samples")
                .join(sample),
            dir.path().join(sample),
        )
        .unwrap();
    }
    let file = settings_file(dir.path(), settings);
    let profiles = dir.path().join("profiles");
    let saved = profile_cli(&profiles, &["save", "Web", "--settings", &file]);
    assert!(saved.status.success(), "{}", text(&saved.stderr));
    dir
}

fn run_cli(dir: &Path, extra: &[&str]) -> Run {
    let profiles = dir.join("profiles");
    let a = dir.join("android2.jpg");
    let b = dir.join("fh.png");
    let mut args = vec![
        "run",
        "--profile",
        "Web",
        a.to_str().unwrap(),
        b.to_str().unwrap(),
        "--profiles",
        profiles.to_str().unwrap(),
    ];
    args.extend_from_slice(extra);
    cli(&args)
}

fn result_bytes(dir: &Path) -> Vec<Vec<u8>> {
    RESULTS
        .iter()
        .map(|n| std::fs::read(dir.join(n)).unwrap_or_default())
        .collect()
}

fn summary_line(out: &str) -> &str {
    out.lines()
        .find(|l| l.contains(" written, "))
        .unwrap_or_else(|| panic!("no summary in {out}"))
}

#[test]
fn ac_cli_007_1_run_writes_the_results_and_prints_the_summary() {
    let dir = run_setup(THUMB_AND_FULL);
    let run = run_cli(dir.path(), &[]);
    let out = text(&run.stdout);
    assert_eq!(run.status.code(), Some(0), "{out}{}", text(&run.stderr));
    for name in RESULTS {
        assert!(dir.path().join(name).is_file(), "{name} missing: {out}");
    }
    let lines: Vec<&str> = out.lines().filter(|l| l.starts_with('[')).collect();
    assert_eq!(lines.len(), 4, "{out}");
    assert!(lines[0].starts_with("[1/4]"), "{}", lines[0]);
    assert!(lines[0].contains("image 1 of 2"), "{}", lines[0]);
    assert!(lines[3].contains("image 2 of 2"), "{}", lines[3]);
    for (line, name) in lines.iter().zip(RESULTS) {
        assert!(line.contains(name), "{line}");
    }
    assert!(
        summary_line(&out).starts_with("4 written, 0 skipped, 0 failed, 0 not run"),
        "{out}"
    );
}

#[test]
fn ac_cli_007_2_existing_results_cancel_skip_or_overwrite() {
    let dir = run_setup(THUMB_AND_FULL);
    assert_eq!(run_cli(dir.path(), &[]).status.code(), Some(0));
    let before = result_bytes(dir.path());

    // No --existing: lists them, exits with 1, changes nothing.
    let run = run_cli(dir.path(), &[]);
    assert_eq!(run.status.code(), Some(1));
    let err = text(&run.stderr);
    for name in RESULTS {
        assert!(err.contains(name), "{name} not listed: {err}");
    }
    assert!(!text(&run.stdout).contains(" written, "));
    assert_eq!(result_bytes(dir.path()), before);

    let run = run_cli(dir.path(), &["--existing", "skip"]);
    assert_eq!(run.status.code(), Some(0), "{}", text(&run.stderr));
    assert!(
        summary_line(&text(&run.stdout)).starts_with("0 written, 4 skipped, 0 failed, 0 not run"),
        "{}",
        text(&run.stdout)
    );
    assert_eq!(result_bytes(dir.path()), before);

    let run = run_cli(dir.path(), &["--existing", "overwrite"]);
    assert_eq!(run.status.code(), Some(0), "{}", text(&run.stderr));
    assert!(
        summary_line(&text(&run.stdout)).starts_with("4 written, 0 skipped, 0 failed, 0 not run"),
        "{}",
        text(&run.stdout)
    );
}

#[test]
fn ac_cli_007_3_a_collision_stops_the_run_and_writes_nothing() {
    let dir = run_setup(SAME_PNG_NAME);
    let fh = dir.path().join("fh.png");
    let profiles = dir.path().join("profiles");
    let before = files(dir.path());
    let run = cli(&[
        "run",
        "--profile",
        "Web",
        fh.to_str().unwrap(),
        "--profiles",
        profiles.to_str().unwrap(),
    ]);
    assert_eq!(run.status.code(), Some(1));
    let err = text(&run.stderr);
    assert!(err.contains("collision"), "{err}");
    // The path, and each source image with the output that would write it.
    assert!(
        err.contains(&format!(
            "{}",
            dir.path().join("out").join("fh.png").display()
        )),
        "{err}"
    );
    assert!(
        err.contains("fh.png (a)") && err.contains("fh.png (b)"),
        "{err}"
    );
    assert!(!text(&run.stdout).contains(" written, "));
    assert_eq!(files(dir.path()), before);
    assert!(!dir.path().join("out").exists());
}

#[test]
fn ac_cli_007_a_rejected_path_does_not_change_the_exit_code() {
    let dir = run_setup(THUMB_AND_FULL);
    let text_file = dir.path().join("notes.jpg");
    std::fs::write(&text_file, "this is not an image\n").unwrap();
    let run = run_cli(dir.path(), &[text_file.to_str().unwrap()]);
    let err = text(&run.stderr);
    // The rejected path is reported, but REQ-CLI-007's exit code counts
    // only the checks and the results.
    assert!(err.contains("notes.jpg"), "{err}");
    assert!(
        summary_line(&text(&run.stdout)).starts_with("4 written, 0 skipped, 0 failed, 0 not run"),
        "{}",
        text(&run.stdout)
    );
    assert_eq!(run.status.code(), Some(0), "{err}");
}

#[test]
fn ac_cli_007_an_unreadable_profile_is_reported_with_its_reason() {
    let dir = run_setup(THUMB_AND_FULL);
    let profiles = dir.path().join("profiles");
    std::fs::write(profiles.join("Broken.toml"), "[[output]\nname = \n").unwrap();
    let fh = dir.path().join("fh.png");
    let run = cli(&[
        "run",
        "--profile",
        "Broken",
        fh.to_str().unwrap(),
        "--profiles",
        profiles.to_str().unwrap(),
    ]);
    assert_eq!(run.status.code(), Some(1));
    let err = text(&run.stderr);
    assert!(err.contains("Broken.toml"), "{err}");
}

/// Starts `run` on 40 copies of `fh.png` with an AVIF output and returns the
/// child, a channel of its stdout lines and the folder.
#[cfg(unix)]
fn run_many() -> (
    std::process::Child,
    std::sync::mpsc::Receiver<String>,
    tempfile::TempDir,
) {
    use std::io::BufRead;
    let dir = run_setup("[[output]]\nname = \"thumb\"\nformat = \"avif\"\nfolder = \"out\"\n");
    let src = dir.path().join("src");
    std::fs::create_dir(&src).unwrap();
    for i in 0..40 {
        std::fs::copy(
            dir.path().join("fh.png"),
            src.join(format!("img{i:02}.png")),
        )
        .unwrap();
    }
    let mut child = Command::new(env!("CARGO_BIN_EXE_light-accretor-cli"))
        .args(["run", "--profile", "Web"])
        .arg(&src)
        .arg("--profiles")
        .arg(dir.path().join("profiles"))
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("the CLI runs");
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(stdout)
            .lines()
            .map_while(|l| l.ok())
        {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    (child, rx, dir)
}

/// Waits for the line of the second result, so that the run is under way.
#[cfg(unix)]
fn wait_for_second_result(rx: &std::sync::mpsc::Receiver<String>) -> Vec<String> {
    let mut seen = Vec::new();
    loop {
        let line = rx
            .recv_timeout(std::time::Duration::from_secs(120))
            .expect("the run reports its results");
        let second = line.starts_with("[2/");
        seen.push(line);
        if second {
            return seen;
        }
    }
}

#[cfg(unix)]
fn interrupt(child: &std::process::Child) {
    let status = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(status.success());
}

#[cfg(unix)]
#[test]
fn ac_cli_007_ctrl_c_cancels_the_run_with_a_summary() {
    let (mut child, rx, dir) = run_many();
    let mut lines = wait_for_second_result(&rx);
    interrupt(&child);
    let status = child.wait().unwrap();
    lines.extend(rx.iter());
    let out = lines.join("\n");
    assert_eq!(status.code(), Some(1), "{out}");
    let summary = summary_line(&out);
    assert!(!summary.ends_with(" 0 not run"), "{summary}");
    assert!(
        files(&dir.path().join("src").join("out"))
            .iter()
            .all(|n| !n.ends_with(".part")),
        "a .part file is left"
    );
}

#[cfg(unix)]
#[test]
fn ac_cli_007_a_second_ctrl_c_stops_at_once() {
    let (mut child, rx, _dir) = run_many();
    let mut lines = wait_for_second_result(&rx);
    interrupt(&child);
    // Linux doesn't queue a second SIGINT that arrives while the first is
    // still pending: the two would merge into one, which only cancels.
    std::thread::sleep(std::time::Duration::from_millis(200));
    interrupt(&child);
    let status = child.wait().unwrap();
    lines.extend(rx.iter());
    let out = lines.join("\n");
    assert_eq!(status.code(), Some(130), "{out}");
    assert!(!out.contains(" written, "), "{out}");
}
