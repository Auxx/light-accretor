//! REQ-CLI: the CLI (docs/requirements/cli.md). Tests are named after the
//! acceptance criteria they prove.
//!
//! Waiting for later parts:
//! - AC-CLI-001.3 (no package contains the CLI): the packages (REQ-PKG).
//! - AC-CLI-002.1's DPI and metadata of `fh-print.jpg` (REQ-META); the
//!   settings it reads are checked here.
//! - AC-CLI-003.1's exit code 0 and the PNG of `android.jpg`: gain map JPEG
//!   sources (REQ-HDR).
//! - AC-CLI-004's peak of a gain map JPEG (part 2b).
//! - AC-CLI-005.1's rows for the gain map conversions and metadata.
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
    // SDR sources, HDR outputs: every format but JPEG, by default.
    let rows = rows_of("SDR sources, HDR outputs");
    assert_eq!(ids(&rows), ["S10", "S14"]);
    assert_eq!(rows.len(), 2 * 4);
    assert!(rows.iter().all(|r| r.output.hdr.is_none()));
    assert!(rows.iter().all(|r| r.output.format != Format::Jpeg));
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
    assert_eq!(results.len(), 4);
    assert_eq!(failures(&results), Vec::<String>::new());
}
