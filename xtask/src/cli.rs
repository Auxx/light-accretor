//! The command line of `cargo xtask` (REQ-DEV-001).

use std::path::{Path, PathBuf};

/// One command of `cargo xtask`.
pub struct Command {
    pub name: &'static str,
    /// The line in `cargo xtask --help`.
    pub summary: &'static str,
    /// What `cargo xtask <name> --help` prints.
    pub usage: &'static str,
    pub run: fn(&Ctx, &[String]) -> Result<Outcome, Usage>,
}

/// What every command runs in.
pub struct Ctx {
    /// The checkout or worktree root.
    pub root: PathBuf,
}

/// How a command ended (AC-DEV-001.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Exit code 0.
    Passed,
    /// Exit code 1: a check failed or an error occurred.
    Failed,
}

/// A wrong command line (AC-DEV-001.2): exit code 2, after the usage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Usage(pub String);

/// Prints one change of AC-DEV-001.3.
pub fn print_change(file: &Path, line: usize, before: &str, after: &str) {
    println!("{}", render_change(file, line, before, after));
}

/// The text of one change of AC-DEV-001.3: `file:line`, then the line
/// before and after.
pub fn render_change(file: &Path, line: usize, before: &str, after: &str) -> String {
    let file = file.display().to_string().replace('\\', "/");
    format!("{file}:{line}:\n  - {before}\n  + {after}")
}

/// Runs the command line `args` (without the program name) against
/// `commands`, and returns the exit code (AC-DEV-001.1, AC-DEV-001.2).
pub fn dispatch(commands: &[Command], ctx: &Ctx, args: &[String]) -> u8 {
    let Some((name, rest)) = args.split_first() else {
        return usage_error(commands, "no command given");
    };
    if is_help(name) {
        println!("{}", render_help(commands));
        return 0;
    }
    let Some(command) = commands.iter().find(|c| c.name == name) else {
        return usage_error(commands, &format!("unknown command `{name}`"));
    };
    if rest.iter().any(|a| is_help(a)) {
        println!("{}", command.usage);
        return 0;
    }
    match (command.run)(ctx, rest) {
        Ok(Outcome::Passed) => 0,
        Ok(Outcome::Failed) => 1,
        Err(Usage(message)) => {
            eprintln!("error: {message}");
            eprintln!("{}", command.usage);
            2
        }
    }
}

fn is_help(arg: &str) -> bool {
    arg == "--help" || arg == "-h"
}

/// The text of `cargo xtask --help`: every command with its one-line summary
/// (AC-DEV-001.1).
pub fn render_help(commands: &[Command]) -> String {
    let width = commands.iter().map(|c| c.name.len()).max().unwrap_or(0);
    let mut out = String::from("usage: cargo xtask <command> [options]\n\ncommands:\n");
    for c in commands {
        out.push_str(&format!("  {:width$}  {}\n", c.name, c.summary));
    }
    out.push_str("\nRun `cargo xtask <command> --help` for a command's arguments.");
    out
}

/// Prints the message and the list of commands, and returns exit code 2.
fn usage_error(commands: &[Command], message: &str) -> u8 {
    eprintln!("error: {message}");
    let names: Vec<&str> = commands.iter().map(|c| c.name).collect();
    eprintln!("usage: cargo xtask <{}>", names.join(" | "));
    2
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake(name: &'static str, run: fn(&Ctx, &[String]) -> Result<Outcome, Usage>) -> Command {
        Command {
            name,
            summary: "does a thing",
            usage: "usage: cargo xtask fake",
            run,
        }
    }

    #[test]
    fn ac_dev_001_2_the_exit_code_follows_the_outcome() {
        let commands = [
            fake("ok", |_, _| Ok(Outcome::Passed)),
            fake("bad", |_, _| Ok(Outcome::Failed)),
            fake("wrong", |_, _| Err(Usage("nope".into()))),
        ];
        let ctx = Ctx {
            root: PathBuf::new(),
        };
        let code = |args: &[&str]| {
            let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
            dispatch(&commands, &ctx, &args)
        };
        assert_eq!(code(&["ok"]), 0);
        assert_eq!(code(&["bad"]), 1);
        assert_eq!(code(&["wrong"]), 2);
        assert_eq!(code(&["unknown"]), 2);
        assert_eq!(code(&[]), 2);
    }

    #[test]
    fn ac_dev_001_1_help_lists_every_command_with_its_summary() {
        let commands = [
            fake("ok", |_, _| Ok(Outcome::Passed)),
            fake("bad", |_, _| Ok(Outcome::Failed)),
        ];
        let text = render_help(&commands);
        assert!(text.contains("  ok   does a thing"), "{text}");
        assert!(text.contains("  bad  does a thing"), "{text}");
        let ctx = Ctx {
            root: PathBuf::new(),
        };
        assert_eq!(dispatch(&commands, &ctx, &["--help".to_string()]), 0);
        // `--help` after a command doesn't run it.
        assert_eq!(
            dispatch(&commands, &ctx, &["bad".to_string(), "--help".to_string()]),
            0
        );
    }

    #[test]
    fn ac_dev_001_3_a_change_names_the_file_and_line_before_and_after() {
        let text = render_change(Path::new(r"docs\plans\a.md"), 3, "old", "new");
        assert_eq!(text, "docs/plans/a.md:3:\n  - old\n  + new");
    }
}
