//! Running the tests in the Fedora checkout under WSL (REQ-DEV-004).

use std::path::Path;

use crate::cli::{Command, Ctx, Outcome, Usage};

pub fn command() -> Command {
    Command {
        name: "fedora",
        summary: "Run `cargo xtask test` in the Fedora checkout under WSL",
        usage: "usage: cargo xtask fedora [--test <name>]... [<filter>...]\n\
                \n\
                Runs `cargo xtask test` with the same arguments in the Fedora checkout under\n\
                WSL, after fast-forwarding it to this checkout's HEAD. Windows only.\n\
                \n\
                LA_FEDORA_DISTRO    the WSL distribution (default FedoraLinux-45)\n\
                LA_FEDORA_CHECKOUT  the checkout in it (default ~/dev/light-accretor)",
        run,
    }
}

const DEFAULT_DISTRO: &str = "FedoraLinux-45";
const DEFAULT_CHECKOUT: &str = "~/dev/light-accretor";

/// The exit codes of the script, besides the test run's own (AC-DEV-004.2):
/// the Fedora checkout has uncommitted changes.
const EXIT_DIRTY: i32 = 3;
/// The Fedora checkout's branch can't be fast-forwarded.
const EXIT_DIVERGED: i32 = 4;
/// Anything else that stops the script before the test run (no checkout,
/// fetch failed, the fetched commit isn't the Windows `HEAD`).
const EXIT_SETUP: i32 = 5;

fn run(ctx: &Ctx, args: &[String]) -> Result<Outcome, Usage> {
    check_platform(cfg!(windows))?;
    // A wrong command line is exit 2 here, before going to WSL.
    crate::test::parse_args(args)?;
    let distro = std::env::var("LA_FEDORA_DISTRO").unwrap_or_else(|_| DEFAULT_DISTRO.into());
    let checkout = std::env::var("LA_FEDORA_CHECKOUT").unwrap_or_else(|_| DEFAULT_CHECKOUT.into());
    Ok(match go(ctx, &distro, &checkout, args) {
        Ok(outcome) => outcome,
        Err(message) => {
            eprintln!("error: {message}");
            Outcome::Failed
        }
    })
}

fn go(ctx: &Ctx, distro: &str, checkout: &str, args: &[String]) -> Result<Outcome, String> {
    let repo = wsl_path(&ctx.root).ok_or_else(|| {
        format!(
            "{} has no drive letter, so WSL can't reach it",
            ctx.root.display()
        )
    })?;
    let branch = git(&ctx.root, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    if branch == "HEAD" {
        return Err("this checkout has a detached HEAD; switch to a branch first".into());
    }
    let head = git(&ctx.root, &["rev-parse", "HEAD"])?;
    let porcelain = git(&ctx.root, &["status", "--porcelain"])?;
    if let Some(warning) = windows_warning(&porcelain) {
        eprintln!("warning: {warning}");
    }
    let script = script(checkout, &repo, &branch, &head, args);
    let status = std::process::Command::new("wsl")
        .args(["-d", distro, "--exec", "bash", "-c", &script])
        .status()
        .map_err(|e| format!("can't run wsl: {e}"))?;
    Ok(outcome_of(status.code()))
}

/// The trimmed stdout of `git <args>` in `root`.
fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .map_err(|e| format!("can't run git: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// The path of a Windows checkout in WSL: `C:\dev\x` is `/mnt/c/dev/x`
/// (AC-DEV-004.1). `None` when it has no drive letter.
fn wsl_path(path: &Path) -> Option<String> {
    let text = path.to_str()?;
    let text = text.strip_prefix(r"\\?\").unwrap_or(text);
    let mut chars = text.chars();
    let drive = chars.next().filter(char::is_ascii_alphabetic)?;
    let rest = chars.as_str().strip_prefix(':')?;
    let rest = rest.replace('\\', "/");
    if !rest.is_empty() && !rest.starts_with('/') {
        return None;
    }
    let rest = rest.trim_end_matches('/');
    Some(format!("/mnt/{}{rest}", drive.to_ascii_lowercase()))
}

/// `arg` as one bash word, in single quotes.
fn quote(arg: &str) -> String {
    format!("'{}'", arg.replace('\'', r"'\''"))
}

/// A path as a bash word; a leading `~` stays outside the quotes so that bash
/// expands it.
fn quote_path(path: &str) -> String {
    if path == "~" {
        path.to_string()
    } else if let Some(rest) = path.strip_prefix("~/") {
        format!("~/{}", quote(rest))
    } else {
        quote(path)
    }
}

/// The bash script that runs in WSL (AC-DEV-004.1, AC-DEV-004.2,
/// AC-DEV-004.4). Nothing in the Fedora checkout changes before both
/// checks of AC-DEV-004.2 have passed. It exits with `EXIT_DIRTY`,
/// `EXIT_DIVERGED` or `EXIT_SETUP` when it stops, and otherwise with the
/// exit code of `cargo xtask test`.
fn script(
    checkout: &str,
    windows_repo_wsl: &str,
    branch: &str,
    head: &str,
    test_args: &[String],
) -> String {
    let branch_q = quote(branch);
    let args: String = test_args.iter().map(|a| format!(" {}", quote(a))).collect();
    format!(
        "source ~/.cargo/env\n\
         cd {checkout} || exit {EXIT_SETUP}\n\
         if [ -n \"$(git status --porcelain)\" ]; then\n\
         \x20 echo 'error: the Fedora checkout has uncommitted changes; left as it is' >&2\n\
         \x20 exit {EXIT_DIRTY}\n\
         fi\n\
         git fetch {repo} {branch_q} || exit {EXIT_SETUP}\n\
         if [ \"$(git rev-parse FETCH_HEAD)\" != {head_q} ]; then\n\
         \x20 echo 'error: the fetched commit is not the Windows checkout HEAD' >&2\n\
         \x20 exit {EXIT_SETUP}\n\
         fi\n\
         if git show-ref --verify --quiet \"refs/heads/\"{branch_q}; then\n\
         \x20 if ! git merge-base --is-ancestor {branch_q} FETCH_HEAD; then\n\
         \x20   echo \"error: the Fedora branch can't be fast-forwarded to the Windows checkout HEAD; left as it is\" >&2\n\
         \x20   exit {EXIT_DIVERGED}\n\
         \x20 fi\n\
         \x20 git switch {branch_q} || exit {EXIT_SETUP}\n\
         else\n\
         \x20 git switch -c {branch_q} FETCH_HEAD || exit {EXIT_SETUP}\n\
         fi\n\
         git merge --ff-only FETCH_HEAD || exit {EXIT_DIVERGED}\n\
         git log -1 --oneline\n\
         exec cargo xtask test{args}\n",
        checkout = quote_path(checkout),
        repo = quote(windows_repo_wsl),
        head_q = quote(head),
    )
}

/// The warning of AC-DEV-004.3, when `git status --porcelain` of the Windows
/// checkout isn't empty.
fn windows_warning(porcelain: &str) -> Option<String> {
    if porcelain.trim().is_empty() {
        None
    } else {
        Some("this checkout has uncommitted changes; they aren't included in the Fedora run".into())
    }
}

/// The outcome for the script's exit code (AC-DEV-004.2, AC-DEV-004.4): 0 is
/// a pass, anything else (the test run's 1, the script's own codes, or a
/// process killed by a signal) fails.
fn outcome_of(code: Option<i32>) -> Outcome {
    if code == Some(0) {
        Outcome::Passed
    } else {
        Outcome::Failed
    }
}

/// AC-DEV-004.5: the command runs only on Windows.
fn check_platform(windows: bool) -> Result<(), Usage> {
    if windows {
        Ok(())
    } else {
        Err(Usage(
            "`fedora` runs only on Windows; on Linux run `cargo xtask test`".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pos(text: &str, needle: &str) -> usize {
        text.find(needle)
            .unwrap_or_else(|| panic!("`{needle}` not in the script:\n{text}"))
    }

    fn sample() -> String {
        script(
            "~/dev/light-accretor",
            "/mnt/c/dev/light-accretor",
            "my-branch",
            "0123456789abcdef0123456789abcdef01234567",
            &[
                "--test".to_string(),
                "sizing".to_string(),
                "a b".to_string(),
            ],
        )
    }

    #[test]
    fn ac_dev_004_1_the_wsl_path_of_a_windows_checkout() {
        let p = |s: &str| wsl_path(Path::new(s));
        assert_eq!(
            p(r"C:\dev\light-accretor").as_deref(),
            Some("/mnt/c/dev/light-accretor")
        );
        assert_eq!(p(r"\\?\D:\Work\a b").as_deref(), Some("/mnt/d/Work/a b"));
        assert_eq!(p(r"C:\").as_deref(), Some("/mnt/c"));
        assert_eq!(p("/home/me/repo"), None);
        assert_eq!(p(r"\\server\share\repo"), None);
    }

    #[test]
    fn ac_dev_004_1_arguments_are_quoted_for_bash() {
        assert_eq!(quote("plain"), "'plain'");
        assert_eq!(quote("a b"), "'a b'");
        assert_eq!(quote("it's"), r"'it'\''s'");
        assert_eq!(quote("$HOME `x`"), "'$HOME `x`'");
    }

    #[test]
    fn ac_dev_004_1_the_script_fetches_switches_fast_forwards_and_prints_the_commit() {
        let s = sample();
        let order = [
            "source ~/.cargo/env",
            "cd ~/'dev/light-accretor'",
            "git status --porcelain",
            "git fetch '/mnt/c/dev/light-accretor' 'my-branch'",
            "git merge-base --is-ancestor",
            "git switch",
            "git merge --ff-only FETCH_HEAD",
            "git log -1 --oneline",
            "exec cargo xtask test '--test' 'sizing' 'a b'",
        ];
        let mut last = 0;
        for needle in order {
            let at = pos(&s, needle);
            assert!(at >= last, "`{needle}` is out of order in:\n{s}");
            last = at;
        }
        assert!(
            s.contains("0123456789abcdef0123456789abcdef01234567"),
            "{s}"
        );
    }

    #[test]
    fn ac_dev_004_2_both_checks_come_before_any_change() {
        let s = sample();
        let dirty = pos(&s, "git status --porcelain");
        let ancestry = pos(&s, "git merge-base --is-ancestor");
        for change in ["git switch", "git merge --ff-only"] {
            let at = pos(&s, change);
            assert!(dirty < at && ancestry < at, "`{change}` too early in:\n{s}");
        }
        assert!(s.contains("exit 3"), "{s}");
        assert!(s.contains("exit 4"), "{s}");
        assert!(s.contains("uncommitted changes"), "{s}");
        assert!(s.contains("can't be fast-forwarded"), "{s}");
    }

    #[test]
    fn ac_dev_004_3_uncommitted_changes_in_windows_warn() {
        assert_eq!(windows_warning(""), None);
        assert_eq!(windows_warning("\n"), None);
        let w = windows_warning(" M src/a.rs\n").expect("a warning");
        assert!(w.contains("uncommitted changes"), "{w}");
        assert!(w.contains("aren't included"), "{w}");
    }

    #[test]
    fn ac_dev_004_4_the_exit_code_of_the_test_run_is_returned() {
        assert_eq!(outcome_of(Some(0)), Outcome::Passed);
        assert_eq!(outcome_of(Some(1)), Outcome::Failed);
        assert_eq!(outcome_of(Some(3)), Outcome::Failed);
        assert_eq!(outcome_of(Some(4)), Outcome::Failed);
        assert_eq!(outcome_of(None), Outcome::Failed);
    }

    #[test]
    fn ac_dev_004_5_linux_is_refused_with_a_usage_error() {
        assert_eq!(check_platform(true), Ok(()));
        let Err(Usage(message)) = check_platform(false) else {
            panic!("expected a usage error");
        };
        assert!(message.contains("runs only on Windows"), "{message}");
    }
}
