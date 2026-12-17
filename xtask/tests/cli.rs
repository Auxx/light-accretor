//! The command line of `cargo xtask`, through the binary (REQ-DEV-001).

use std::process::{Command, Output};

/// The commands of `cargo xtask` (the names in `main.rs`).
const COMMANDS: &[&str] = &[
    "test",
    "fedora",
    "doc-ids",
    "plan",
    "procs",
    "check-version",
    "check-pins",
];

fn xtask(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(args)
        .output()
        .expect("runs xtask")
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn ac_dev_001_1_help_lists_every_command_with_a_summary() {
    let out = xtask(&["--help"]);
    assert_eq!(out.status.code(), Some(0));
    let text = stdout(&out);
    for name in COMMANDS {
        let line = text
            .lines()
            .find(|l| {
                l.trim_start().starts_with(name) && l.trim_start()[name.len()..].starts_with(' ')
            })
            .unwrap_or_else(|| panic!("no line for `{name}` in:\n{text}"));
        let summary = line.trim_start()[name.len()..].trim();
        assert!(!summary.is_empty(), "`{name}` has no summary in:\n{text}");
    }
}

#[test]
fn ac_dev_001_1_help_after_a_command_prints_its_usage() {
    for name in COMMANDS {
        let out = xtask(&[name, "--help"]);
        assert_eq!(out.status.code(), Some(0), "{name}: {}", stderr(&out));
        let text = stdout(&out);
        assert!(
            text.starts_with(&format!("usage: cargo xtask {name}")),
            "{name}: {text}"
        );
    }
}

#[test]
fn ac_dev_001_2_a_wrong_command_line_exits_with_2_after_the_usage() {
    for args in [
        &[][..],
        &["no-such-command"],
        &["test", "--no-such-option"],
        &["test", "--full", "--red"],
        &["check-version", "extra"],
    ] {
        let out = xtask(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(
            stderr(&out).contains("usage:"),
            "{args:?}: {}",
            stderr(&out)
        );
    }
}
