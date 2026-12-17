# Developer tools in xtask

> Status: **Approved** (owner, 2026-12-17)
> Roadmap: none; tooling outside the [MVP](2026-12-16-mvp-roadmap.md),
> which can run beside its next steps. Starts when the pull request with
> this plan is merged.

**Goal:** Agents and the owner run tests with a short summary, check that
new tests fail for the right reason, run them on Fedora, check document IDs
and plans, and stop the processes an agent left running, all with
`cargo xtask`. **Pull request:** "Agents run tests, check plans and stop
their stray processes with cargo xtask"

**Spec:** [REQ-DEV-001 to 007](../requirements/dev-tools.md), all of them.

**Approach:** New modules in the `xtask` crate beside `version` and `pins`,
with no new dependency except **`sysinfo`** (exact version, for REQ-DEV-007
only; the owner approves it with this plan). Cargo's test output is parsed
from its plain text format (the JSON format is unstable). Commands that
read the real repository are tested on fixtures, written to a folder under
`std::env::temp_dir()` and removed afterwards; a few tests also run on the
real files (AC-DEV-005.6). Tests are unit tests in each module, and
`xtask/tests/cli.rs` for what needs the binary (help, exit codes).

**Start (orchestrator):**

- `.cargo/config.toml`: the alias becomes
  `run --quiet --package xtask --target-dir target/xtask --`.
- `xtask/src/cli.rs` with the types of **Interfaces**, and `main.rs`
  dispatching through a table of `Command`s, `check-version` and
  `check-pins` included; empty modules `summary`, `test`, `fedora`, `ids`,
  `plan` and `procs`, each with a `command()` that returns `todo!()`.

## Interfaces

```rust
// xtask/src/cli.rs (the orchestrator's types; Task 2 writes the help)
pub struct Command {
    pub name: &'static str,
    pub summary: &'static str,          // the line in `cargo xtask --help`
    pub usage: &'static str,            // `cargo xtask <name> --help`
    pub run: fn(&Ctx, &[String]) -> Result<Outcome, Usage>,
}
pub struct Ctx { pub root: PathBuf }    // the checkout or worktree root
pub enum Outcome { Passed, Failed }     // exit 0, 1
pub struct Usage(pub String);           // exit 2, after the usage
/// Prints one change of AC-DEV-001.3.
pub fn print_change(file: &Path, line: usize, before: &str, after: &str);

// xtask/src/summary.rs (Task 1; used by Tasks 2 and 3)
pub struct Summary { /* binaries, failures, compile error, totals */ }
pub fn parse(output: &str) -> Summary;
pub fn print(summary: &Summary, log: &Path) -> Outcome;      // REQ-DEV-002
pub fn print_red(summary: &Summary, log: &Path) -> Outcome;  // REQ-DEV-003

// xtask/src/ids.rs (Task 4; used by Task 5)
pub struct Id { pub id: String, pub file: PathBuf, pub line: usize }
/// The defined IDs, in each file's order.
pub fn defined(root: &Path) -> Result<Vec<Id>, Vec<String>>;
/// The tests named after a criterion, as `Id`s of the criterion.
pub fn tests(root: &Path) -> Vec<Id>;
```

## Tasks

### Task 1: Summaries of cargo's output

- **Covers:** AC-DEV-002.1 to 002.4, AC-DEV-003.1 to 003.4
- **Files:** owns `xtask/src/summary.rs`, `xtask/tests/fixtures/cargo/`
- **Depends on:** none
- **Tests:** written first by this task
- **Checkpoint:** red
- **Model:** sonnet
- **Done when:** the tests pass on fixtures captured from this repository:
  a passing run, failing ones (assertion, `todo!()`, a panic in `src/`),
  a compile error, and 300 tests with 2 failures

Capture the fixtures with real runs (a scratch test that fails, removed
afterwards). A failure's message runs from its `panicked at` line to the
next blank line or `note:` line.

### Task 2: The test runner

- **Covers:** AC-DEV-001.1 to 001.3, AC-DEV-002.5 to 002.7; 002.1 to 002.3
  through the runner, on a scratch crate
- **Files:** owns `xtask/src/cli.rs`, `xtask/src/test.rs`,
  `xtask/tests/cli.rs`
- **Depends on:** Task 1
- **Tests:** written first by this task
- **Checkpoint:** none
- **Model:** sonnet
- **Done when:** the tests pass, and `cargo xtask test --test sizing` in the
  main checkout and in a worktree prints the summary

The environment is a pure function of the checkout's layout and the
platform, tested without running cargo. The log's name uses the local
date and time from `std::time` (no new dependency).

### Task 3: Running on Fedora

- **Covers:** AC-DEV-004.1 to 004.5
- **Files:** owns `xtask/src/fedora.rs`
- **Depends on:** Task 2
- **Tests:** written first by this task
- **Checkpoint:** none
- **Model:** sonnet
- **Done when:** the tests pass; the real run is in **Checked another way**

The WSL path, the bash script sent to WSL and the decision from both
checkouts' git state are pure functions, tested on any platform. The script
starts with `source ~/.cargo/env`.

### Task 4: Document IDs

- **Covers:** AC-DEV-005.1 to 005.6
- **Files:** owns `xtask/src/ids.rs`
- **Depends on:** none
- **Tests:** written first by this task
- **Checkpoint:** none
- **Model:** sonnet
- **Done when:** the tests pass on fixtures, and the command's findings on
  the real repository are listed in the report for the orchestrator (005.6)

The task doesn't fix the documents: the orchestrator does, or brings the
findings to the owner.

### Task 5: Plans

- **Covers:** AC-DEV-006.1 to 006.6
- **Files:** owns `xtask/src/plan.rs`
- **Depends on:** Task 4
- **Tests:** written first by this task
- **Checkpoint:** red
- **Model:** sonnet
- **Done when:** the tests pass on fixtures, and `plan check` on
  `2026-12-16-core-2b-gain-maps.md` and on this plan gives the results the
  report lists

Fixtures copy the real **Covers:** lines, short IDs and ranges included
(`AC-META-002.3, 004.2, 005.1 to 005.3`). Today's date comes from
`std::time`, as in Task 2.

### Task 6: Agent processes

- **Covers:** AC-DEV-007.1 to 007.6
- **Files:** owns `xtask/src/procs.rs`, `xtask/Cargo.toml`
- **Depends on:** none
- **Tests:** written first by this task
- **Checkpoint:** red
- **Model:** sonnet
- **Done when:** the tests pass on Windows and Fedora

First check that `sysinfo` reads another process's environment and working
folder on Windows, for a process started from Git Bash and from PowerShell.
If it doesn't, stop and report: the spec depends on it. The rule of
REQ-DEV-007 is a pure function of a process table, the calling agent's
`CLAUDE_PID`, the checkout and the command's own ancestors, tested on
made-up tables. The live tests start sleeping children of a known kind
with a made-up `CLAUDE_PID`, so that no real process can match: one with
it in the checkout, one without it, one in a nested worktree. They check
that `--kill` stops only the first, then stop the others themselves.

## Waves

| Wave | Tasks | Notes |
| --- | --- | --- |
| 1 | 1, 4, 6 | parallel: no shared files; a worktree builds only `xtask` |
| 2 | 2, 5 | parallel |
| 3 | 3 | short; can go with wave 2's session |

## Checked another way

- AC-DEV-004.1 to 004.4: one real `cargo xtask fedora --test sizing` with
  a commit not yet in the Fedora checkout, and one with an uncommitted
  change in it (004.2).
- AC-DEV-002.5 on Windows: a real `cargo xtask test --full` in the main
  checkout, after which a `cargo test` doesn't rebuild the crate.
- AC-DEV-007.1: a real `cargo xtask procs` in an agent session, and one run
  by the owner, which refuses `--kill` (007.5).

## Wrap-up

- The documents' findings of AC-DEV-005.6 fixed, or brought to the owner.
- The skill `.claude/skills/xtask/SKILL.md`: when to use each command
  instead of a script or a raw command, and how to add one. One line in
  `.claude/agents/implementer.md` (the implementer has no Skill tool):
  `cargo xtask test`, `test --red` and `procs --kill`.
- `docs/process/implementation.md` names the commands where it now names
  raw ones (the full checks, checking red, Fedora).
- Full checks on Windows and Fedora, both through the new commands.

## Notes
