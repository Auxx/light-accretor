//! Summaries of cargo's test output (REQ-DEV-002, REQ-DEV-003).
//!
//! `parse` reads the plain text of `cargo test` with stdout and stderr merged
//! (its JSON format is unstable); `render` and `render_red` turn the result
//! into the text of `cargo xtask test` and `cargo xtask test --red`.

use std::path::Path;

use crate::cli::Outcome;

/// One test binary that cargo ran.
#[derive(Debug, Clone, PartialEq)]
pub struct Binary {
    /// `scratch` for `tests/scratch.rs`, `unittests src/lib.rs` for unit tests,
    /// `Doc-tests light_accretor` for doc tests.
    pub name: String,
    pub passed: usize,
    pub failed: usize,
    pub ignored: usize,
    pub seconds: f64,
}

/// One test that ran, with its result.
#[derive(Debug, Clone, PartialEq)]
pub struct TestRun {
    pub name: String,
    pub binary: String,
    pub passed: bool,
}

/// How a test failed (REQ-DEV-003).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Todo,
    Assertion,
    Other,
}

/// A failing test.
#[derive(Debug, Clone, PartialEq)]
pub struct Failure {
    pub test: String,
    pub binary: String,
    /// From the `panicked at` line: `tests\formats.rs:1272:9`.
    pub location: String,
    /// From the line after `panicked at` to the next blank or `note:` line.
    pub message: Vec<String>,
}

impl Failure {
    /// AC-DEV-003: todo, assertion or other.
    pub fn kind(&self) -> Kind {
        let first = self.message.first().map_or("", String::as_str);
        let path = self.location.replace('\\', "/");
        if first.starts_with("not yet implemented") {
            Kind::Todo
        } else if first.starts_with("assertion")
            || path.starts_with("tests/")
            || path.contains("/tests/")
        {
            Kind::Assertion
        } else {
            Kind::Other
        }
    }
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Kind::Todo => "todo",
            Kind::Assertion => "assertion",
            Kind::Other => "other",
        }
    }
}

/// The first error of a build that failed.
#[derive(Debug, Clone, PartialEq)]
pub struct CompileError {
    /// `src/foo.rs:3:5`, from the ` --> ` line.
    pub location: String,
    /// The error's lines, from `error[E0425]: ...` to its last snippet line.
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Summary {
    /// Binaries that ran at least one test.
    pub binaries: Vec<Binary>,
    pub tests: Vec<TestRun>,
    pub failures: Vec<Failure>,
    pub compile_error: Option<CompileError>,
}

/// Reads the output of `cargo test`.
pub fn parse(output: &str) -> Summary {
    let mut summary = Summary::default();
    let lines: Vec<&str> = output.lines().collect();
    let mut binary = String::new();
    // The test whose `---- name stdout ----` section waits for its panic.
    let mut awaiting: Option<String> = None;
    for (i, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if let Some(name) = binary_name(trimmed) {
            binary = name;
        } else if let Some(rest) = trimmed.strip_prefix("test result:") {
            if let Some(b) = parse_result(&binary, rest) {
                summary.binaries.push(b);
            }
        } else if let Some(rest) = trimmed.strip_prefix("test ") {
            if let Some((name, status)) = rest.split_once(" ... ") {
                let passed = match status {
                    "ok" => Some(true),
                    "FAILED" => Some(false),
                    _ => None, // ignored
                };
                if let Some(passed) = passed {
                    summary.tests.push(TestRun {
                        name: name.to_string(),
                        binary: binary.clone(),
                        passed,
                    });
                }
            }
        } else if let Some(name) = trimmed
            .strip_prefix("---- ")
            .and_then(|r| r.strip_suffix(" stdout ----"))
        {
            awaiting = Some(name.to_string());
        } else if let Some(test) = awaiting.take_if(|_| is_panic_line(trimmed)) {
            let location = trimmed
                .split_once("panicked at ")
                .map_or("", |(_, l)| l)
                .trim_end_matches(':')
                .to_string();
            let message = lines[i + 1..]
                .iter()
                .take_while(|l| !l.trim().is_empty() && !l.starts_with("note:"))
                .map(|l| l.to_string())
                .collect();
            summary.failures.push(Failure {
                test,
                binary: binary.clone(),
                location,
                message,
            });
        }
    }
    summary.compile_error = parse_compile_error(&lines);
    summary
}

/// The name of the binary in a `Running ...` or `Doc-tests ...` line.
fn binary_name(line: &str) -> Option<String> {
    if line.starts_with("Doc-tests ") {
        return Some(line.to_string());
    }
    let what = line.strip_prefix("Running ")?;
    let what = what.split(" (").next()?.replace('\\', "/");
    if what.starts_with("unittests ") {
        return Some(what);
    }
    let path = what.strip_suffix(".rs")?;
    let path = path.strip_prefix("tests/").unwrap_or(path);
    let path = path.strip_suffix("/main").unwrap_or(path);
    Some(path.to_string())
}

fn is_panic_line(line: &str) -> bool {
    line.starts_with("thread '") && line.contains("panicked at ")
}

/// Reads what follows `test result:` of one binary. Binaries that ran no
/// test give `None`.
fn parse_result(binary: &str, rest: &str) -> Option<Binary> {
    let count = |word: &str| -> usize {
        rest.split(';')
            .find_map(|part| {
                part.trim()
                    .strip_suffix(word)?
                    .trim_end()
                    .rsplit(' ')
                    .next()?
                    .parse()
                    .ok()
            })
            .unwrap_or(0)
    };
    let seconds = rest
        .split_once("finished in ")
        .and_then(|(_, s)| s.trim().trim_end_matches('s').parse().ok())
        .unwrap_or(0.0);
    let (passed, failed) = (count("passed"), count("failed"));
    (passed + failed > 0).then(|| Binary {
        name: binary.to_string(),
        passed,
        failed,
        ignored: count("ignored"),
        seconds,
    })
}

/// The first error of a build that failed, up to 20 lines (AC-DEV-002.3).
fn parse_compile_error(lines: &[&str]) -> Option<CompileError> {
    const COULD_NOT_COMPILE: &str = "error: could not compile";
    if !lines.iter().any(|l| l.starts_with(COULD_NOT_COMPILE)) {
        return None;
    }
    let start = lines
        .iter()
        .position(|l| {
            l.starts_with("error[")
                || (l.starts_with("error")
                    && !l.starts_with(COULD_NOT_COMPILE)
                    && !l.starts_with("error: test failed"))
        })
        .or_else(|| lines.iter().position(|l| l.starts_with(COULD_NOT_COMPILE)))?;
    let block: Vec<String> = lines[start..]
        .iter()
        .take_while(|l| !l.trim().is_empty())
        .take(20)
        .map(|l| l.to_string())
        .collect();
    let location = block
        .iter()
        .find_map(|l| l.trim().strip_prefix("--> "))
        .unwrap_or("")
        .to_string();
    Some(CompileError {
        location,
        lines: block,
    })
}

/// The lines of AC-DEV-002.3 and AC-DEV-003.3.
fn compile_error_lines(error: &CompileError, log: &Path) -> Vec<String> {
    let mut out = vec!["nothing ran: the code does not compile".to_string()];
    let first = error.lines.first().map_or("", String::as_str);
    if error.location.is_empty() {
        out.push(first.to_string());
    } else {
        out.push(format!("{}: {first}", error.location));
    }
    out.extend(
        error.lines[1.min(error.lines.len())..]
            .iter()
            .filter(|l| !l.trim().starts_with("--> "))
            .cloned(),
    );
    out.push(format!("log: {}", log.display()));
    out
}

/// The summary of REQ-DEV-002 and its exit code.
pub fn render(summary: &Summary, log: &Path) -> (String, Outcome) {
    if let Some(error) = &summary.compile_error {
        return (compile_error_lines(error, log).join("\n"), Outcome::Failed);
    }
    let mut out = Vec::new();
    for b in &summary.binaries {
        let failed = if b.failed > 0 {
            format!("{} failed, ", b.failed)
        } else {
            String::new()
        };
        out.push(format!(
            "{}: {} passed, {failed}{} ignored, {:.2}s",
            b.name, b.passed, b.ignored, b.seconds
        ));
    }
    let sum = |f: fn(&Binary) -> usize| summary.binaries.iter().map(f).sum::<usize>();
    let seconds: f64 = summary.binaries.iter().map(|b| b.seconds).sum();
    out.push(format!(
        "total: {} passed, {} failed, {} ignored, {seconds:.2}s",
        sum(|b| b.passed),
        sum(|b| b.failed),
        sum(|b| b.ignored)
    ));
    for f in &summary.failures {
        out.push(format!("FAILED {}: {}", f.location, f.test));
        out.extend(f.message.iter().take(5).map(|l| format!("  {l}")));
    }
    out.push(format!("log: {}", log.display()));
    let failed = !summary.failures.is_empty() || summary.binaries.iter().any(|b| b.failed > 0);
    (
        out.join("\n"),
        if failed {
            Outcome::Failed
        } else {
            Outcome::Passed
        },
    )
}

/// The report of REQ-DEV-003 and its exit code.
pub fn render_red(summary: &Summary, log: &Path) -> (String, Outcome) {
    if let Some(error) = &summary.compile_error {
        return (compile_error_lines(error, log).join("\n"), Outcome::Failed);
    }
    if summary.tests.is_empty() {
        return (
            format!("no test matched the filters\nlog: {}", log.display()),
            Outcome::Failed,
        );
    }
    let mut out = Vec::new();
    let mut right = true;
    for t in &summary.tests {
        let failure = summary
            .failures
            .iter()
            .find(|f| f.test == t.name && f.binary == t.binary);
        if t.passed {
            right = false;
            out.push(format!("{}: did not fail", t.name));
            continue;
        }
        let Some(f) = failure else {
            right = false;
            out.push(format!("{}: other", t.name));
            continue;
        };
        let kind = f.kind();
        right &= kind != Kind::Other;
        let first: String = f
            .message
            .first()
            .map_or("", String::as_str)
            .chars()
            .take(100)
            .collect();
        out.push(format!(
            "{}: {} {}: {first}",
            t.name,
            kind.label(),
            f.location
        ));
    }
    out.push(format!("log: {}", log.display()));
    (
        out.join("\n"),
        if right {
            Outcome::Passed
        } else {
            Outcome::Failed
        },
    )
}

/// Prints `render` (REQ-DEV-002).
pub fn print(summary: &Summary, log: &Path) -> Outcome {
    let (text, outcome) = render(summary, log);
    println!("{text}");
    outcome
}

/// Prints `render_red` (REQ-DEV-003).
pub fn print_red(summary: &Summary, log: &Path) -> Outcome {
    let (text, outcome) = render_red(summary, log);
    println!("{text}");
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASS: &str = include_str!("../tests/fixtures/cargo/pass.txt");
    const ASSERTION: &str = include_str!("../tests/fixtures/cargo/fail-assertion.txt");
    const TODO: &str = include_str!("../tests/fixtures/cargo/fail-todo.txt");
    const SRC_PANIC: &str = include_str!("../tests/fixtures/cargo/fail-src-panic.txt");
    const OTHER: &str = include_str!("../tests/fixtures/cargo/fail-other.txt");
    const FIRST_STOPS: &str = include_str!("../tests/fixtures/cargo/fail-first-binary-stops.txt");
    const NO_FAIL_FAST: &str = include_str!("../tests/fixtures/cargo/fail-no-fail-fast.txt");
    const COMPILE: &str = include_str!("../tests/fixtures/cargo/compile-error.txt");
    const BIG: &str = include_str!("../tests/fixtures/cargo/300-tests-2-failures.txt");
    const NO_MATCH: &str = include_str!("../tests/fixtures/cargo/no-tests-matched.txt");

    fn log() -> &'static Path {
        Path::new("target/xtask/logs/2026-12-17-120000-test.log")
    }

    fn text(output: &str) -> (String, Outcome) {
        render(&parse(output), log())
    }

    fn red(output: &str) -> (String, Outcome) {
        render_red(&parse(output), log())
    }

    // REQ-DEV-002

    #[test]
    fn ac_dev_002_1_a_passing_run_has_a_line_per_binary_that_ran_tests() {
        let (out, _) = text(PASS);
        let scratch = out.lines().find(|l| l.contains("scratch")).unwrap();
        assert!(
            scratch.contains("2 passed") && scratch.contains("1 ignored"),
            "{scratch}"
        );
        assert!(scratch.contains("0.00s"), "{scratch}");
        let sizing = out.lines().find(|l| l.contains("sizing")).unwrap();
        assert!(
            sizing.contains("18 passed") && sizing.contains("4.04s"),
            "{sizing}"
        );
    }

    #[test]
    fn ac_dev_002_1_binaries_without_tests_are_left_out() {
        let (out, _) = text(BIG);
        assert!(!out.contains("light-accretor-cli"), "{out}");
        assert!(!out.contains("Doc-tests"), "{out}");
        assert!(out.contains("unittests src/lib.rs") || out.contains("unittests src\\lib.rs"));
    }

    #[test]
    fn ac_dev_002_1_a_passing_run_has_a_total_line_and_the_log_and_exits_0() {
        let (out, outcome) = text(PASS);
        assert!(
            out.lines()
                .any(|l| l.contains("total") && l.contains("20 passed")),
            "{out}"
        );
        assert!(out.contains("2026-12-17-120000-test.log"), "{out}");
        assert_eq!(outcome, Outcome::Passed);
    }

    #[test]
    fn ac_dev_002_2_a_failure_has_its_name_location_and_message() {
        let (out, outcome) = text(ASSERTION);
        assert!(out.contains("scratch_assertion"), "{out}");
        assert!(out.contains("scratch.rs:15:5"), "{out}");
        assert!(out.contains("assertion `left == right` failed: scratch sum is wrong"));
        assert_eq!(outcome, Outcome::Failed);
    }

    #[test]
    fn ac_dev_002_2_the_message_stops_at_5_lines() {
        let (out, _) = text(ASSERTION);
        assert!(out.contains("line five"), "{out}");
        assert!(!out.contains("line six"), "{out}");
    }

    #[test]
    fn ac_dev_002_2_a_panic_in_src_gives_its_location() {
        let (out, outcome) = text(SRC_PANIC);
        assert!(out.contains("scratch_src_panic"), "{out}");
        assert!(out.contains("sizing.rs:266:9"), "{out}");
        assert!(out.contains("scratch boom in src"), "{out}");
        assert_eq!(outcome, Outcome::Failed);
    }

    #[test]
    fn ac_dev_002_2_a_todo_gives_its_message() {
        let (out, _) = text(TODO);
        assert!(
            out.contains("scratch_todo") && out.contains("not yet implemented"),
            "{out}"
        );
    }

    #[test]
    fn ac_dev_002_2_the_message_does_not_run_into_the_note() {
        let s = parse(SRC_PANIC);
        assert_eq!(s.failures.len(), 1);
        assert_eq!(
            s.failures[0].message,
            ["scratch boom in src", "second line"]
        );
        assert_eq!(s.failures[0].location, "src\\sizing.rs:266:9");
        assert_eq!(s.failures[0].test, "scratch_src_panic");
    }

    #[test]
    fn ac_dev_002_2_linux_paths_and_thread_ids_parse() {
        let output = "     Running tests/formats.rs (target/debug/deps/formats-abc)\n\
            \nrunning 1 test\ntest a_test ... FAILED\n\nfailures:\n\n\
            ---- a_test stdout ----\n\n\
            thread 'a_test' (20964) panicked at tests/formats.rs:12:9:\n\
            it broke\n\nnote: run with `RUST_BACKTRACE=1`\n\n\nfailures:\n    a_test\n\n\
            test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n";
        let s = parse(output);
        assert_eq!(s.failures[0].location, "tests/formats.rs:12:9");
        assert_eq!(s.failures[0].message, ["it broke"]);
        assert_eq!(s.failures[0].binary, "formats");
    }

    #[test]
    fn ac_dev_002_2_a_run_that_stopped_at_the_first_failing_binary_is_summarised() {
        let (out, outcome) = text(FIRST_STOPS);
        assert!(
            out.contains("scratch_assertion") && out.contains("scratch_src_panic"),
            "{out}"
        );
        // The sizing binary never ran (the panic in src\sizing.rs is a failure).
        assert!(
            !out.contains("sizing:") && !out.contains("18 passed"),
            "{out}"
        );
        assert_eq!(outcome, Outcome::Failed);
    }

    #[test]
    fn ac_dev_002_2_every_binary_of_a_no_fail_fast_run_is_summarised() {
        let s = parse(NO_FAIL_FAST);
        let names: Vec<&str> = s.binaries.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, ["scratch", "sizing"]);
        assert_eq!(s.failures.len(), 4);
    }

    #[test]
    fn ac_dev_002_3_a_compile_error_gives_the_first_error_and_says_nothing_ran() {
        let (out, outcome) = text(COMPILE);
        assert!(out.contains("error[E0425]"), "{out}");
        assert!(out.contains("scratch.rs:3:9"), "{out}");
        assert!(out.contains("undefined_name"), "{out}");
        assert!(!out.contains("E0308"), "{out}");
        assert!(out.to_lowercase().contains("nothing ran"), "{out}");
        assert_eq!(outcome, Outcome::Failed);
    }

    #[test]
    fn ac_dev_002_3_a_compile_error_has_at_most_20_lines() {
        let mut output = String::from(
            "   Compiling x v0.1.0\nerror[E0425]: cannot find value `a`\n --> src/foo.rs:3:5\n  |\n",
        );
        for i in 0..60 {
            output.push_str(&format!("{i} |     line {i}\n"));
        }
        output.push_str("\nerror: could not compile `x` (lib) due to 1 previous error\n");
        let s = parse(&output);
        let error = s.compile_error.unwrap();
        assert_eq!(error.location, "src/foo.rs:3:5");
        assert_eq!(error.lines.len(), 20);
    }

    #[test]
    fn ac_dev_002_4_300_tests_with_2_failures_fit_in_30_lines() {
        let (out, outcome) = text(BIG);
        assert!(out.lines().count() <= 30, "{out}");
        assert!(
            out.contains("scratch_assertion") && out.contains("scratch_todo"),
            "{out}"
        );
        assert!(out.contains("290 passed"), "{out}");
        assert_eq!(outcome, Outcome::Failed);
    }

    #[test]
    fn ac_dev_002_4_test_modules_called_results_are_not_totals() {
        let s = parse(BIG);
        let hdr = s.binaries.iter().find(|b| b.name == "hdr").unwrap();
        assert_eq!((hdr.passed, hdr.failed), (56, 0));
    }

    // REQ-DEV-003

    #[test]
    fn ac_dev_003_1_the_kinds_follow_the_panic() {
        assert_eq!(parse(TODO).failures[0].kind(), Kind::Todo);
        assert_eq!(parse(ASSERTION).failures[0].kind(), Kind::Assertion);
        // A panic in a file under `tests/` is an assertion, whatever it says.
        assert_eq!(parse(OTHER).failures[0].kind(), Kind::Assertion);
        assert_eq!(parse(SRC_PANIC).failures[0].kind(), Kind::Other);
    }

    #[test]
    fn ac_dev_003_1_every_test_that_ran_has_a_line_with_its_kind_and_location() {
        let (out, _) = red(NO_FAIL_FAST);
        let todo = out.lines().find(|l| l.contains("scratch_todo")).unwrap();
        assert!(
            todo.contains("todo") && todo.contains("scratch.rs:"),
            "{todo}"
        );
        assert!(todo.contains("not yet implemented"), "{todo}");
        let src = out
            .lines()
            .find(|l| l.contains("scratch_src_panic"))
            .unwrap();
        assert!(
            src.contains("other") && src.contains("sizing.rs:266:9"),
            "{src}"
        );
        let assertion = out
            .lines()
            .find(|l| l.contains("scratch_assertion"))
            .unwrap();
        assert!(assertion.contains("assertion"), "{assertion}");
        // Only the first line of the message.
        assert!(!out.contains("line two"), "{out}");
    }

    #[test]
    fn ac_dev_003_1_a_test_that_passed_did_not_fail() {
        let (out, _) = red(PASS);
        let line = out.lines().find(|l| l.contains("scratch_ok2")).unwrap();
        assert!(line.contains("did not fail"), "{line}");
    }

    #[test]
    fn ac_dev_003_1_the_first_line_of_the_message_is_cut_at_100_characters() {
        let long = "x".repeat(150);
        let output = format!(
            "     Running tests/a.rs (t)\n\nrunning 1 test\ntest t1 ... FAILED\n\nfailures:\n\n---- t1 stdout ----\n\nthread 't1' (1) panicked at tests/a.rs:1:1:\nassertion failed: {long}\n\nfailures:\n    t1\n\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n"
        );
        let (out, _) = red(&output);
        let line = out.lines().find(|l| l.contains("t1")).unwrap();
        assert!(line.contains(&"x".repeat(60)), "{line}");
        assert!(!line.contains(&"x".repeat(100)), "{line}");
    }

    #[test]
    fn ac_dev_003_2_todo_and_assertion_failures_exit_0() {
        assert_eq!(red(TODO).1, Outcome::Passed);
        assert_eq!(red(ASSERTION).1, Outcome::Passed);
        assert_eq!(red(OTHER).1, Outcome::Passed);
    }

    #[test]
    fn ac_dev_003_2_a_test_that_passed_exits_1() {
        assert_eq!(red(PASS).1, Outcome::Failed);
        assert_eq!(red(NO_FAIL_FAST).1, Outcome::Failed);
    }

    #[test]
    fn ac_dev_003_2_a_failure_of_kind_other_exits_1() {
        assert_eq!(red(SRC_PANIC).1, Outcome::Failed);
    }

    #[test]
    fn ac_dev_003_3_a_compile_error_prints_the_error_and_exits_1() {
        let (out, outcome) = red(COMPILE);
        assert!(
            out.contains("error[E0425]") && out.contains("scratch.rs:3:9"),
            "{out}"
        );
        assert!(out.to_lowercase().contains("nothing ran"), "{out}");
        assert_eq!(outcome, Outcome::Failed);
    }

    #[test]
    fn ac_dev_003_4_no_matching_test_is_said_and_exits_1() {
        let (out, outcome) = red(NO_MATCH);
        assert!(out.to_lowercase().contains("no test"), "{out}");
        assert_eq!(outcome, Outcome::Failed);
    }
}
