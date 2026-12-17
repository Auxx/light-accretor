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
    let Some(command) = commands.iter().find(|c| c.name == name) else {
        return usage_error(commands, &format!("unknown command `{name}`"));
    };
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

    #[test]
    fn ac_dev_001_3_a_change_names_the_file_and_line_before_and_after() {
        let text = render_change(Path::new(r"docs\plans\a.md"), 3, "old", "new");
        assert_eq!(text, "docs/plans/a.md:3:\n  - old\n  + new");
    }
}
