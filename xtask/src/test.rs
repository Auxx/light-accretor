//! Running tests with a summary, and checking red (REQ-DEV-002, REQ-DEV-003).

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Instant;

use crate::cli::{Command, Ctx, Outcome, Usage};
use crate::summary;

/// What the command line asked for.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Args {
    /// `--test <name>`, repeatable.
    pub tests: Vec<String>,
    /// `--full`: fmt, Clippy and the whole workspace's tests.
    pub full: bool,
    /// `--red`: check every test failed for the right reason (REQ-DEV-003).
    pub red: bool,
    pub filters: Vec<String>,
}

// A plain multi-line literal: a `\` at a line's end would strip the next
// line's indentation.
const USAGE: &str = "\
usage: cargo xtask test [--test <name>]... [--red] [<filter>...]
       cargo xtask test --full

Runs `cargo test --test <name>... -- <filter>...` and prints a summary: a line
per test binary, a total, the failures and the log's path
(target/xtask/logs/<date>-<time>-test.log, in UTC). Puts libvips on cargo's PATH
and, in a worktree without third_party/libvips, uses the main checkout's.

  --test <name>  run only this integration test file; repeatable
  <filter>       run only the tests whose name contains it; several allowed
  --red          check that every test failed for the right reason
                 (an assertion or a todo!(), not a compile error or another panic)
  --full         run `cargo fmt --check`, `cargo clippy --workspace --all-targets
                 -- -D warnings` and `cargo test --workspace --no-fail-fast`, each
                 one even when an earlier one fails; takes no other argument

Exit code: 0 when everything passed, 1 when a test or a step failed.";

pub fn command() -> Command {
    Command {
        name: "test",
        summary: "Run cargo test and summarise it; --full runs fmt, Clippy and every test",
        usage: USAGE,
        run,
    }
}

fn run(ctx: &Ctx, args: &[String]) -> Result<Outcome, Usage> {
    let args = parse_args(args)?;
    let result = prepare_env(&ctx.root).and_then(|env| {
        if args.full {
            run_full(&ctx.root, &env).map_err(|e| e.to_string())
        } else {
            run_one(&ctx.root, &env, &args).map_err(|e| e.to_string())
        }
    });
    Ok(match result {
        Ok(outcome) => outcome,
        Err(message) => {
            eprintln!("error: {message}");
            Outcome::Failed
        }
    })
}

/// Reads the command line of `test`.
pub(crate) fn parse_args(args: &[String]) -> Result<Args, Usage> {
    let mut parsed = Args::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--test" => match it.next() {
                Some(name) => parsed.tests.push(name.clone()),
                None => return Err(Usage("`--test` needs a name".into())),
            },
            "--full" => parsed.full = true,
            "--red" => parsed.red = true,
            option if option.starts_with('-') => {
                return Err(Usage(format!("unknown option `{option}`")));
            }
            filter => parsed.filters.push(filter.to_string()),
        }
    }
    if parsed.full && (parsed.red || !parsed.tests.is_empty() || !parsed.filters.is_empty()) {
        return Err(Usage("`--full` takes no other argument".into()));
    }
    Ok(parsed)
}

/// The arguments after `cargo test` for these `Args`. The filters go after
/// `--`, so that several work. `--red` runs every binary even when an earlier
/// one fails (_my call_), so that every test is checked.
fn cargo_test_args(args: &Args) -> Vec<String> {
    let mut out = Vec::new();
    for name in &args.tests {
        out.push("--test".to_string());
        out.push(name.clone());
    }
    if args.red {
        out.push("--no-fail-fast".to_string());
    }
    if !args.filters.is_empty() {
        out.push("--".to_string());
        out.extend(args.filters.iter().cloned());
    }
    out
}

/// The environment variables to set for cargo so that it finds libvips, or
/// the message of AC-DEV-002.6 (AC-DEV-002.5). `common_dir` is the output
/// of `git rev-parse --git-common-dir`, `path` the current `PATH`.
fn libvips_env(
    root: &Path,
    common_dir: Option<&Path>,
    windows: bool,
    path: Option<&OsStr>,
) -> Result<Vec<(String, OsString)>, String> {
    let platform = if windows {
        "windows-x86_64"
    } else {
        "linux-x86_64"
    };
    let folder = |checkout: &Path| checkout.join("third_party/libvips").join(platform);
    let mut env = Vec::new();
    let (libvips, from_main) = if folder(root).is_dir() {
        (folder(root), false)
    } else {
        // `git rev-parse --git-common-dir` is `<main checkout>/.git`.
        let main = common_dir.and_then(Path::parent).map(folder);
        match main {
            Some(dir) if dir.is_dir() => (dir, true),
            _ => {
                let script = if windows {
                    "scripts/fetch-libvips.ps1"
                } else {
                    "scripts/build-linux-deps.sh"
                };
                return Err(format!(
                    "libvips is not in third_party/libvips/{platform} of this checkout or of the \
                     main checkout; run {script} to fetch it"
                ));
            }
        }
    };
    if from_main {
        // A changed LIBVIPS_DIR makes build.rs run again, so it is set only
        // when the checkout has no libvips of its own (AC-DEV-002.5).
        env.push(("LIBVIPS_DIR".to_string(), libvips.clone().into_os_string()));
    }
    if windows {
        let mut dirs = vec![libvips.join("bin")];
        if let Some(path) = path {
            dirs.extend(std::env::split_paths(path));
        }
        let joined = std::env::join_paths(dirs)
            .map_err(|e| format!("PATH can't take the libvips folder: {e}"))?;
        env.push(("PATH".to_string(), joined));
    }
    Ok(env)
}

/// The environment for cargo in `root`: libvips (AC-DEV-002.5, AC-DEV-002.6)
/// and no colour, so that the output can be parsed.
fn prepare_env(root: &Path) -> Result<Vec<(String, OsString)>, String> {
    let common = std::process::Command::new("git")
        .args(["rev-parse", "--git-common-dir"])
        .current_dir(root)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .map(|s| root.join(s));
    let mut env = libvips_env(
        root,
        common.as_deref(),
        cfg!(windows),
        std::env::var_os("PATH").as_deref(),
    )?;
    env.push(("CARGO_TERM_COLOR".to_string(), "never".into()));
    Ok(env)
}

/// `<date>-<time>` in UTC for the log's name. `std` has no time zone, so the
/// name is in UTC (_my call_).
fn utc_stamp(seconds: u64) -> String {
    let days = (seconds / 86_400) as i64;
    let rest = seconds % 86_400;
    // Civil date from days since 1970-01-01 (H. Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let mp = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}-{:02}{:02}{:02}",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// Creates `<root>/target/xtask/logs/<date>-<time>-test.log`.
fn create_log(root: &Path) -> std::io::Result<PathBuf> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let dir = root.join("target").join("xtask").join("logs");
    std::fs::create_dir_all(&dir)?;
    Ok(dir.join(format!("{}-test.log", utc_stamp(now))))
}

/// What one cargo run left.
struct CargoRun {
    output: String,
    success: bool,
    seconds: f64,
}

/// Runs `cargo <args>` in `dir`, with stdout and stderr in one pipe, in
/// order, as `2>&1` gives them (`summary::parse` needs that), and copies
/// everything to `log`.
fn run_cargo(
    dir: &Path,
    env: &[(String, OsString)],
    args: &[String],
    log: &mut File,
) -> std::io::Result<CargoRun> {
    let start = Instant::now();
    let (mut reader, writer) = std::io::pipe()?;
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut cmd = std::process::Command::new(cargo);
    cmd.args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(writer.try_clone()?)
        .stderr(writer);
    for (key, value) in env {
        cmd.env(key, value);
    }
    let mut child = cmd.spawn()?;
    // The command holds the pipe's writer; the reader ends only without it.
    drop(cmd);
    let mut bytes = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        log.write_all(&buf[..n])?;
        bytes.extend_from_slice(&buf[..n]);
    }
    let status = child.wait()?;
    Ok(CargoRun {
        output: String::from_utf8_lossy(&bytes).into_owned(),
        success: status.success(),
        seconds: start.elapsed().as_secs_f64(),
    })
}

/// The summary of a test run (AC-DEV-002.1 to 002.3, REQ-DEV-003).
fn summarise(run: &CargoRun, red: bool, log: &Path) -> (String, Outcome) {
    let parsed = summary::parse(&run.output);
    let (mut text, mut outcome) = if red {
        summary::render_red(&parsed, log)
    } else {
        summary::render(&parsed, log)
    };
    if !run.success && outcome == Outcome::Passed {
        // Cargo failed for a reason the summary doesn't know: say it.
        let lines: Vec<&str> = run.output.lines().collect();
        let tail = &lines[lines.len().saturating_sub(10)..];
        text = format!("cargo failed:\n{}\n{text}", tail.join("\n"));
        outcome = Outcome::Failed;
    }
    (text, outcome)
}

/// Runs `cargo test` in `dir` with `env`, logs everything to `log`, and
/// returns the summary text and the outcome (AC-DEV-002.1 to 002.3).
fn run_tests(
    dir: &Path,
    env: &[(String, OsString)],
    args: &Args,
    log: &Path,
) -> std::io::Result<(String, Outcome)> {
    if let Some(parent) = log.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = File::create(log)?;
    let mut cargo = vec!["test".to_string()];
    cargo.extend(cargo_test_args(args));
    let run = run_cargo(dir, env, &cargo, &mut file)?;
    Ok(summarise(&run, args.red, log))
}

/// `cargo xtask test [--test <name>]... [--red] [<filter>...]`.
fn run_one(root: &Path, env: &[(String, OsString)], args: &Args) -> std::io::Result<Outcome> {
    let log = create_log(root)?;
    let (text, outcome) = run_tests(root, env, args, &log)?;
    println!("{text}");
    Ok(outcome)
}

/// `cargo xtask test --full` (AC-DEV-002.7): every step runs, even when an
/// earlier one fails.
fn run_full(root: &Path, env: &[(String, OsString)]) -> std::io::Result<Outcome> {
    let log = create_log(root)?;
    let mut file = File::create(&log)?;
    let steps: [(&str, &[&str]); 3] = [
        ("fmt", &["fmt", "--check"]),
        (
            "clippy",
            &[
                "clippy",
                "--workspace",
                "--all-targets",
                "--",
                "-D",
                "warnings",
            ],
        ),
        ("test", &["test", "--workspace", "--no-fail-fast"]),
    ];
    let mut failed = false;
    for (name, args) in steps {
        writeln!(file, "==== {name}: cargo {} ====", args.join(" "))?;
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        let run = run_cargo(root, env, &args, &mut file)?;
        let (details, ok) = match name {
            "fmt" => (fmt_files(&run.output), run.success),
            "clippy" => (clippy_diagnostics(&run.output, 3), run.success),
            _ => {
                let (text, outcome) = summarise(&run, false, &log);
                let lines = text.lines().map(str::to_string).collect();
                (lines, outcome == Outcome::Passed)
            }
        };
        let word = if ok { "passed" } else { "failed" };
        println!("{name}: {word}, {:.1}s", run.seconds);
        if !ok {
            failed = true;
            for line in details {
                println!("  {line}");
            }
        }
    }
    println!("log: {}", log.display());
    Ok(if failed {
        Outcome::Failed
    } else {
        Outcome::Passed
    })
}

/// The files `cargo fmt --check` says differ (AC-DEV-002.7).
fn fmt_files(output: &str) -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    for line in output.lines() {
        let Some(rest) = line.strip_prefix("Diff in ") else {
            continue;
        };
        // `Diff in <file>:<line>:` (newer rustfmt) or `Diff in <file> at line
        // <line>:` (older).
        let file = match rest.find(" at line ") {
            Some(i) => &rest[..i],
            None => {
                let rest = rest.strip_suffix(':').unwrap_or(rest);
                match rest.rsplit_once(':') {
                    Some((file, n)) if n.chars().all(|c| c.is_ascii_digit()) => file,
                    _ => rest,
                }
            }
        };
        if !files.iter().any(|f| f == file) {
            files.push(file.to_string());
        }
    }
    files
}

/// The message of a `warning: ...` or `error[E0000]: ...` line.
fn diagnostic_message(line: &str) -> Option<&str> {
    let rest = line
        .strip_prefix("warning")
        .or_else(|| line.strip_prefix("error"))?;
    let rest = match rest.strip_prefix('[') {
        Some(code) => code.split_once(']')?.1,
        None => rest,
    };
    rest.strip_prefix(": ")
}

/// The first `n` diagnostics of Clippy's output, as `file:line:col: message`
/// (AC-DEV-002.7). A diagnostic is a `warning:` or `error:` line followed by
/// its `--> file:line:col` line, which leaves out the summary lines.
fn clippy_diagnostics(output: &str, n: usize) -> Vec<String> {
    let lines: Vec<&str> = output.lines().collect();
    lines
        .windows(2)
        .filter_map(|pair| {
            let message = diagnostic_message(pair[0])?;
            let location = pair[1].trim().strip_prefix("--> ")?;
            Some(format!("{location}: {message}"))
        })
        .take(n)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder under the temp dir that is removed afterwards.
    struct Fixture {
        dir: PathBuf,
    }

    impl Fixture {
        fn new(name: &str) -> Fixture {
            let dir =
                std::env::temp_dir().join(format!("xtask-test-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Fixture { dir }
        }

        fn write(&self, path: &str, text: &str) -> PathBuf {
            let full = self.dir.join(path);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(&full, text).unwrap();
            full
        }

        /// A checkout layout: `<name>/third_party/libvips/<platform>/`.
        fn checkout(&self, name: &str, platform: &str, with_libvips: bool) -> PathBuf {
            let root = self.dir.join(name);
            std::fs::create_dir_all(root.join(".git")).unwrap();
            if with_libvips {
                std::fs::create_dir_all(
                    root.join("third_party/libvips").join(platform).join("bin"),
                )
                .unwrap();
            }
            root
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn var<'a>(env: &'a [(String, OsString)], name: &str) -> Option<&'a OsString> {
        env.iter().find(|(k, _)| k == name).map(|(_, v)| v)
    }

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    // ---- the command line

    #[test]
    fn ac_dev_002_arguments_become_cargo_arguments() {
        let args = parse_args(&strings(&["--test", "a", "--test", "b", "f1", "f2"])).unwrap();
        assert_eq!(
            cargo_test_args(&args),
            strings(&["--test", "a", "--test", "b", "--", "f1", "f2"])
        );
        let red = parse_args(&strings(&["--red", "f1"])).unwrap();
        assert!(red.red);
        assert_eq!(
            cargo_test_args(&red),
            strings(&["--no-fail-fast", "--", "f1"])
        );
    }

    #[test]
    fn ac_dev_001_2_a_wrong_test_command_line_is_a_usage_error() {
        for bad in [
            &["--bogus"][..],
            &["--test"],
            &["--full", "--red"],
            &["--full", "filter"],
            &["--full", "--test", "a"],
        ] {
            assert!(parse_args(&strings(bad)).is_err(), "{bad:?}");
        }
        assert!(parse_args(&strings(&["--full"])).unwrap().full);
    }

    // ---- the environment

    #[test]
    fn ac_dev_002_5_on_windows_path_starts_with_the_libvips_bin_folder() {
        let f = Fixture::new("path");
        let root = f.checkout("main", "windows-x86_64", true);
        let env = libvips_env(
            &root,
            Some(&root.join(".git")),
            true,
            // No `C:\`: the test also runs on Linux, where `:` splits PATH.
            Some(OsStr::new("old")),
        )
        .unwrap();
        let path = var(&env, "PATH").expect("PATH is set");
        let first = std::env::split_paths(path).next().unwrap();
        assert_eq!(first, root.join("third_party/libvips/windows-x86_64/bin"));
        assert!(std::env::split_paths(path).any(|p| p == Path::new("old")));
    }

    #[test]
    fn ac_dev_002_5_on_linux_nothing_is_needed() {
        let f = Fixture::new("linux");
        let root = f.checkout("main", "linux-x86_64", true);
        let env = libvips_env(&root, Some(&root.join(".git")), false, None).unwrap();
        assert!(env.is_empty(), "{env:?}");
    }

    #[test]
    fn ac_dev_002_5_in_a_worktree_without_libvips_libvips_dir_is_the_main_checkouts() {
        let f = Fixture::new("worktree");
        let main = f.checkout("main", "windows-x86_64", true);
        let tree = f.checkout("tree", "windows-x86_64", false);
        let env = libvips_env(&tree, Some(&main.join(".git")), true, None).unwrap();
        let want = main.join("third_party/libvips/windows-x86_64");
        let dir = var(&env, "LIBVIPS_DIR").expect("LIBVIPS_DIR is set");
        assert_eq!(Path::new(dir), want);
        let path = var(&env, "PATH").expect("PATH is set");
        let first = std::env::split_paths(path).next().unwrap();
        assert_eq!(first, main.join("third_party/libvips/windows-x86_64/bin"));
    }

    #[test]
    fn ac_dev_002_5_in_the_main_checkout_libvips_dir_is_left_alone() {
        let f = Fixture::new("mainco");
        let main = f.checkout("main", "linux-x86_64", true);
        let env = libvips_env(&main, Some(&main.join(".git")), false, None).unwrap();
        assert!(var(&env, "LIBVIPS_DIR").is_none());
        let env = libvips_env(&main, Some(&main.join(".git")), true, None).unwrap_err();
        // Windows folder is missing here: the platform folder decides.
        assert!(env.contains("scripts/fetch-libvips.ps1"), "{env}");
    }

    #[test]
    fn ac_dev_002_6_without_libvips_anywhere_the_message_names_the_script() {
        let f = Fixture::new("nolib");
        let main = f.checkout("main", "windows-x86_64", false);
        let tree = f.checkout("tree", "windows-x86_64", false);
        let err = libvips_env(&tree, Some(&main.join(".git")), true, None).unwrap_err();
        assert!(err.contains("scripts/fetch-libvips.ps1"), "{err}");
        let err = libvips_env(&tree, Some(&main.join(".git")), false, None).unwrap_err();
        assert!(err.contains("scripts/build-linux-deps.sh"), "{err}");
        let err = libvips_env(&main, None, false, None).unwrap_err();
        assert!(err.contains("libvips"), "{err}");
    }

    // ---- the log's name

    #[test]
    fn ac_dev_002_the_log_name_is_the_utc_date_and_time() {
        assert_eq!(utc_stamp(0), "1970-01-01-000000");
        assert_eq!(utc_stamp(1_000_000_000), "2001-09-09-014640");
        assert_eq!(utc_stamp(1_782_052_205), "2026-06-21-143005");
    }

    // ---- the steps of --full

    #[test]
    fn ac_dev_002_7_a_failing_fmt_lists_the_files_that_differ() {
        let out = "Diff in /repo/src/a.rs:3:\n-old\n+new\nDiff in /repo/src/a.rs:9:\n x\n\
                   Diff in /repo/src/b.rs at line 1:\n y\n";
        assert_eq!(
            fmt_files(out),
            strings(&["/repo/src/a.rs", "/repo/src/b.rs"])
        );
    }

    #[test]
    fn ac_dev_002_7_a_failing_clippy_gives_its_first_3_diagnostics_with_locations() {
        let one = |n: u32| {
            format!("warning: problem {n}\n  --> src/f{n}.rs:{n}:5\n   |\n{n} | code\n   |\n\n")
        };
        let out = format!(
            "    Checking x v0.1.0\n{}{}{}{}warning: `x` (lib) generated 4 warnings\n\
             error: could not compile `x` (lib) due to 4 previous errors\n",
            one(1),
            one(2),
            one(3),
            one(4)
        );
        assert_eq!(
            clippy_diagnostics(&out, 3),
            strings(&[
                "src/f1.rs:1:5: problem 1",
                "src/f2.rs:2:5: problem 2",
                "src/f3.rs:3:5: problem 3"
            ])
        );
    }

    // ---- the runner on scratch crates

    fn scratch(f: &Fixture, name: &str, lib: &str) -> PathBuf {
        f.write(
            &format!("{name}/Cargo.toml"),
            "[package]\nname = \"scratch\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[workspace]\n",
        );
        f.write(&format!("{name}/src/lib.rs"), lib);
        f.dir.join(name)
    }

    fn run_scratch(f: &Fixture, name: &str, lib: &str) -> (String, Outcome, PathBuf) {
        let dir = scratch(f, name, lib);
        let env = vec![
            ("CARGO_TARGET_DIR".to_string(), f.dir.join("target").into()),
            ("CARGO_TERM_COLOR".to_string(), "never".into()),
        ];
        let log = dir.join("target/xtask/logs/run-test.log");
        let (text, outcome) = run_tests(&dir, &env, &Args::default(), &log).unwrap();
        // rustc writes Windows paths with backslashes.
        let text = text.replace('\\', "/");
        (text, outcome, log)
    }

    #[test]
    fn ac_dev_002_1_passing_tests_give_a_line_per_binary_a_total_and_the_log() {
        let f = Fixture::new("pass");
        let (text, outcome, log) = run_scratch(
            &f,
            "pass",
            "#[test]\nfn adds() {\n    assert_eq!(1 + 1, 2);\n}\n",
        );
        assert_eq!(outcome, Outcome::Passed, "{text}");
        assert!(text.contains("unittests src/lib.rs: 1 passed"), "{text}");
        assert!(text.contains("total: 1 passed"), "{text}");
        let log_text = log.display().to_string().replace('\\', "/");
        assert!(text.contains(&log_text), "{text}");
        let logged = std::fs::read_to_string(&log).unwrap();
        assert!(logged.contains("running 1 test"), "{logged}");
    }

    #[test]
    fn ac_dev_002_2_a_failing_test_gives_its_name_location_and_message() {
        let f = Fixture::new("fail");
        let (text, outcome, _) = run_scratch(
            &f,
            "fail",
            "#[test]\nfn sums() {\n    assert_eq!(1 + 1, 3, \"the sum is wrong\");\n}\n",
        );
        assert_eq!(outcome, Outcome::Failed, "{text}");
        assert!(text.contains("FAILED"), "{text}");
        assert!(text.contains("src/lib.rs:3"), "{text}");
        assert!(text.contains("sums"), "{text}");
        assert!(text.contains("the sum is wrong"), "{text}");
    }

    #[test]
    fn ac_dev_002_3_code_that_does_not_compile_gives_the_first_error_and_says_nothing_ran() {
        let f = Fixture::new("compile");
        let (text, outcome, _) = run_scratch(
            &f,
            "compile",
            "#[test]\nfn broken() {\n    let x: u32 = \"text\";\n}\n",
        );
        assert_eq!(outcome, Outcome::Failed, "{text}");
        assert!(text.contains("nothing ran"), "{text}");
        assert!(text.contains("src/lib.rs:3"), "{text}");
        assert!(text.lines().count() <= 22, "{text}");
    }
}
