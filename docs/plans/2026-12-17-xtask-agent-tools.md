# Developer tools in xtask

> Status: **In progress** (tasks 6 of 6)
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

### Wave 1 (2026-12-17): Tasks 1, 4 and 6 done

- **Start.** The alias builds in `target/xtask`. `cli.rs` has the types of
  **Interfaces** and `dispatch` (no command or an unknown one: exit 2 with
  the list of names). `main.rs` dispatches through `commands()`, with
  `check-version` and `check-pins` in it. _(My call.)_ Each module's
  `command()` returns a real `Command` with a stub `run`, not `todo!()`, so
  that `check-version` (CI) keeps working. `summary` has no `command()`.
  `#![allow(dead_code)]` is set crate-wide in `main.rs` until the wrap-up.
- **Baseline.** Before the plan, `ac_fmt_008_6_lower_effort_is_larger_and_faster`
  failed once on a timing assertion under a parallel load; it passed when
  wave 1 closed. It is flaky, and not this plan's.
- **Worktrees.** The Agent tool's `isolation: "worktree"` made its worktrees
  from `master`, not from this branch. The orchestrator made them instead
  (`git worktree add .claude/worktrees/task-<n> -b xtask-task-<n> xtask-agent-tools`)
  and told each implementer its folder.
- **Task 1** (`summary.rs`). `parse` → `Summary` with `binaries`,
  `failures` (`Failure { binary, test, location, message, … }` and
  `kind()`), `compile_error` and the totals. `render`/`render_red` return
  `(String, Outcome)`; `print`/`print_red` write them to stdout. A binary's
  name is the test target's (`sizing`, `hdr`) or `unittests src/lib.rs`.
  Binaries with no test that ran are left out. A compile error is
  recognised by `error: could not compile`. A failure without a panic
  counts as `other`. Ten fixtures from Windows in
  `xtask/tests/fixtures/cargo/`; the 300-test one has 292 tests. One test
  changed after red: it asserted that the summary doesn't contain "sizing",
  which the failing panic's location `src\sizing.rs` contains; it now
  asserts that no `sizing:` line appears (accepted).
- **Task 4** (`ids.rs`). `check(root) -> Vec<String>`, as well as `defined` and
  `tests`. Fixture texts write `~` for `-` and `^` for a space (`fx()`), so
  that made-up IDs aren't citations when the real repository is checked;
  Task 5's fixtures can do the same. _(My call.)_ `.claude/worktrees/` is
  not read. `A-x.y` is defined in any `docs/architecture/*.md` except
  `decisions.md` and `non-functional.md`. 005.6: no finding on the
  repository.
- **Task 6** (`procs.rs`). `sysinfo = "=0.40.5"` (2026-11-30; default
  features off, `system`); it reads another process's environment and
  working folder on Windows, for children of Git Bash and of PowerShell.
  An empty environment counts as unreadable; zombies count as exited. The
  live tests start the test binary again as a sleeper
  (`XTASK_PROCS_TEST_SLEEPER=1`, `procs::tests::sleeper_entry`). Checked by
  hand on Windows, with a real `python` sleeper started from an agent's shell
  and another without `CLAUDE_PID`: listed, and `--kill` stopped only the
  first; `--kill` without `CLAUDE_PID` is refused with exit 1.
- **Checks.** `cargo fmt --check`, Clippy for the workspace and `cargo test
  --workspace` pass on Windows; `cargo test -p xtask` (57 tests) and its
  Clippy pass on Fedora.
- **Next: wave 2** (Tasks 2 and 5), in a fresh session. Task 2 uses
  `summary::render`/`render_red` and fills the help of `cli.rs`
  (`print_change` is still `todo!()`); Task 5 uses `ids::defined` and
  `ids::tests`.

### Wave 2 (2026-12-17): Tasks 2 and 5 done

- **Start.** The orchestrator wrote `cli::print_change` and
  `render_change` (`file:line:`, then `  - before` and `  + after`), because
  Task 5 needed them and Task 2 owned `cli.rs`. Worktrees were made from
  the branch by hand, as in wave 1.
- **Task 2** (`test.rs`, `cli.rs`, `tests/cli.rs`). `dispatch` handles
  `--help`/`-h` (`render_help`). `test.rs`: `parse_args`,
  `cargo_test_args` (filters go after `--`), the pure
  `libvips_env(root, common_dir, windows, PATH)`, `run_cargo` (one
  `std::io::pipe()` for stdout and stderr, teed to the log) and
  `run_tests`, which the scratch-crate tests call without libvips.
  `fmt_files` and `clippy_diagnostics` parse the `--full` steps. Task 2
  also wrote `fedora::command()`'s summary and usage. _(My calls.)_ The log's
  name is in UTC (`std` has no time zone). `--red` adds `--no-fail-fast`.
  `--full` writes one log with `==== step ====` headers. A failing test step
  prints `render`'s text, with its own `log:` line. When cargo fails with no
  failure in the summary, the output starts with `cargo failed:` and its
  last 10 lines. Tests changed after red: the help padding, the path
  separators in two tests, and the scratch binary's name
  (`unittests src/lib.rs`). All were wrong fixtures, and the changes were
  accepted. `cargo xtask test --test sizing` prints the summary in the main
  checkout and in a worktree.
- **Task 5** (`plan.rs`). `plan status` and `plan check`, as REQ-DEV-006
  says. _(My calls, accepted at red.)_ A roadmap is `docs/plans/*-roadmap.md`.
  Its row is a table row with a link to the plan, and its status cell is the
  cell under `Status`; an Approved cell has no date. A plan is named by path
  or by its bare file name. A short ID has 3 digits before the dot. A
  Covers entry is its bullet line plus the indented lines after it, and its
  errors are reported at its first line. `check` prints the criteria, then
  the errors, then `N criteria, M with no test, K errors`. `plan status`
  leaves out lines that wouldn't change. One test changed after red: a
  fixture's `#9` equalled the roadmap's, and it became `#12` (accepted). On
  core 2b, `plan check` finds 18 criteria, all with tests. On this plan it
  finds 37 criteria, and only AC-DEV-004.5 has no test (Task 3).
- **Checks.** `cargo xtask test --full` passes (fmt, Clippy, the workspace
  tests in 220 s). This plan's status was set with `cargo xtask plan status`.
- **Next: wave 3** (Task 3, `fedora.rs`), then the wrap-up. Task 3 can run
  its tests on Windows through `cargo xtask test`, and calls `cargo xtask
  test` in Fedora; `fedora::command()`'s strings are already filled.

### Wave 3 (2026-12-17): Task 3 done

- **Task 3** (`fedora.rs`). The pure functions `wsl_path`, `quote`,
  `script`, `windows_warning`, `outcome_of` and `check_platform`. The run
  is one `wsl -d <distro> --exec bash -c <script>` call. The script refuses
  a dirty Fedora checkout, and refuses a branch that isn't an ancestor of
  the fetched commit, before it switches or merges. `test::parse_args` is
  now `pub(crate)`, so a wrong command line is exit 2 on Windows too.
  _(My calls.)_ The script's exit codes are 3 (Fedora checkout dirty), 4
  (can't fast-forward) and 5 (`cd` or fetch failed, or `FETCH_HEAD` isn't
  the Windows `HEAD`). Otherwise the code is `cargo xtask test`'s own,
  through `exec`. A missing branch is created from `FETCH_HEAD`. The
  Windows path is `ctx.root`'s, so a worktree is fetched from. No test
  changed after red.
- **A real run** of `cargo xtask fedora --test sizing` fast-forwarded the
  Fedora checkout from c04e87b to 81db61d, warned about the uncommitted
  changes on Windows (004.3), printed the commit and the summary (18
  passed), and exited with 0. That covers 004.1, 004.3 and 004.4; 004.2
  (a dirty Fedora checkout) is still to be checked for real.
- **Checks.** `cargo xtask test --full` passes (tests in 215 s);
  `plan check` on this plan finds 37 criteria, every one with a test or
  checked another way; `doc-ids` finds no error.
- **Next: the wrap-up**, in a fresh session. The real 004.2 run, 002.5's
  `--full` without a rebuild afterwards, 007.1 run by the owner, the skill,
  the line in `implementer.md`, `implementation.md`'s commands, the full
  checks on Fedora through `cargo xtask fedora --full`, and removing
  `#![allow(dead_code)]` from `main.rs`.

### Wrap-up (2026-12-17)

- **Dead code.** `#![allow(dead_code)]` is gone from `main.rs`. It hid
  `summary::print` and `print_red`, which nothing calls (`test.rs` uses
  `render`/`render_red`); they were removed, so **Interfaces** is out of
  date on that point.
- **Help.** `cargo xtask test --help` lost its indentation: the usage text
  ended its lines with `\`, which strips the next line's leading spaces. It
  is now a plain multi-line literal, and the skill says so for new commands.
- **A test changed on Fedora.** `ac_dev_002_5_on_windows_path_starts_with_the_libvips_bin_folder`
  failed under Linux: its old `PATH` entry `C:\old` contains `:`, Linux's
  separator. The code is right (it runs only on Windows); the entry is now
  `old`, and the test still fails if the old `PATH` is dropped.
- **Documents.** The skill `.claude/skills/xtask/SKILL.md`; the
  implementer runs `cargo xtask test`, `test --red` and `procs --kill`;
  `implementation.md` names the xtask commands for the full checks, red,
  plan status, Fedora and the wrap-up, and says that worktrees need no
  libvips environment. _(My call.)_ It also says that the orchestrator makes
  the worktrees from the plan's branch, as waves 1 and 2 did, because the
  Agent tool's `isolation: "worktree"` makes them from `master`.
- **Checked another way.** 004.2: with a change to a tracked file in the
  Fedora checkout, `cargo xtask fedora --test sizing` printed "the Fedora
  checkout has uncommitted changes; left as it is", exited with 1 and left
  `HEAD` where it was (the change was undone afterwards); the
  fast-forward refusal is covered by the script's tests only. 002.5: after
  `cargo xtask test --full` in the main checkout, `cargo test --workspace
  --no-run` rebuilt nothing (0.15 s). 007.1: the agent's run is in wave 1;
  the owner's run, which must refuse `--kill`, is still to do.
- **Checks.** `cargo xtask test --full` passes on Windows (tests in 219 s)
  and `cargo xtask fedora --full` on Fedora (191 s). `doc-ids` finds no
  error (005.6); `plan check` on this plan: 37 criteria, 0 with no test.
- **Left:** the owner's `cargo xtask procs` and `procs --kill` (007.1,
  007.5), then the pull request; its number goes into the status with
  `cargo xtask plan status 2026-12-17-xtask-agent-tools.md done --pr <n> --write`.
