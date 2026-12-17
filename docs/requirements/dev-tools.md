# Developer tools

> Status: **Approved** (owner, 2026-12-17)

This file covers the commands of `cargo xtask` that the agents (and the
owner) use while building Light Accretor: running tests with a short
summary, checking that new tests fail for the right reason, running them on
Fedora, checking the IDs in the documents, keeping a plan's status in step
with its roadmap, and stopping the processes an agent left running. They
replace throwaway scripts and long command lines that were written again in
every session (the investigation of 2026-12-17: 317 commands only to put
libvips on `PATH`, 198 to filter `cargo test` output, 71 runs on Fedora).
The release commands of `cargo xtask` are in [releases.md](releases.md)
(REQ-REL-002, REQ-REL-005). None of this ships.

The commands are written in Rust in the `xtask` crate, like the release
commands, so that they need nothing beyond the Rust toolchain and run the
same on Windows and Linux. _(My call.)_

## REQ-DEV-001: Commands

`cargo xtask --help` lists the commands, each with one line on what it
does; `cargo xtask <command> --help` explains its arguments and options.
Every path a command reads or writes is inside the repository (or the
worktree it runs in). Output is plain text, one finding per line, with
`file:line` where there is one.

The `cargo xtask` alias builds the crate in its own target folder
(`target/xtask`), so that it doesn't wait for a `cargo test` that is
building the product crate in `target/`. _(My call.)_

**Acceptance criteria**

- **AC-DEV-001.1** `cargo xtask --help` prints every command with a
  one-line summary and exits with 0; `--help` after each command prints its
  arguments and options and exits with 0.
- **AC-DEV-001.2** Every command exits with 0 when it succeeds, 1 when a
  check fails or an error occurs (the message on stderr says which), and 2
  when the command line is wrong, after printing the usage.
- **AC-DEV-001.3** A command that changes files prints each change (the
  file, and the line before and after) and changes nothing unless it is
  given `--write`.

## REQ-DEV-002: Running tests

`cargo xtask test [--test <name>]... [<filter>...]` runs `cargo test` with
those arguments, and `cargo xtask test --full` runs the full checks of
AC-REL-001.2 that cargo runs: `cargo fmt --check`,
`cargo clippy --workspace --all-targets -- -D warnings` and
`cargo test --workspace --no-fail-fast`, in that order, each one even when
an earlier one fails.

The command prepares libvips for cargo:

- On Windows it puts `third_party/libvips/windows-x86_64/bin` at the start
  of cargo's `PATH`. On Linux the binaries find libvips through their rpath
  (D-1.3), so nothing is needed.
- In a git worktree without `third_party/libvips`, it uses the main
  checkout's folder (found through `git rev-parse --git-common-dir`) and
  sets `LIBVIPS_DIR` to it. In the main checkout it doesn't set
  `LIBVIPS_DIR`, because a change to it makes `build.rs` run again and the
  crate build from scratch.

The whole output goes to a log file, `target/xtask/logs/<date>-<time>-test.log`;
the command prints a summary.

**Acceptance criteria**

- **AC-DEV-002.1** When every test passes, the summary has one line per
  test binary that ran tests (its name, passed, ignored, seconds), a total
  line, and the log's path; the exit code is 0.
- **AC-DEV-002.2** For each failing test, the summary gives its name, the
  location from its `panicked at` line and the first 5 lines of the panic
  message; the exit code is 1.
- **AC-DEV-002.3** When the code doesn't compile, the summary gives the
  first error with its location and at most 20 lines, says that nothing
  ran, and the exit code is 1.
- **AC-DEV-002.4** For a run of 300 tests of which 2 fail, the summary is
  at most 30 lines.
- **AC-DEV-002.5** On Windows, cargo's `PATH` starts with the libvips `bin`
  folder; in a worktree without libvips, `LIBVIPS_DIR` is the main
  checkout's folder; in the main checkout, `LIBVIPS_DIR` is left as the
  command found it.
- **AC-DEV-002.6** When neither the checkout nor the main checkout has the
  libvips folder, the command says so, names the script that fetches it
  (`scripts/fetch-libvips.ps1` or `scripts/build-linux-deps.sh`), and exits
  with 1 without running cargo.
- **AC-DEV-002.7** `--full` prints one line per step (passed or failed,
  seconds). A failing `fmt` lists the files that differ, a failing Clippy
  its first 3 diagnostics with their locations, and a failing test step the
  failures of AC-DEV-002.2. The exit code is 1 if any step failed.

## REQ-DEV-003: Checking red

`cargo xtask test --red [--test <name>]... [<filter>...]` runs the tests
like REQ-DEV-002 and checks that every test that ran failed for the right
reason ([implementation.md](../process/implementation.md#tdd)). A failure
is:

- **todo:** the panic message is `not yet implemented` (a stub's `todo!()`);
- **assertion:** the message starts with `assertion`, or the panic is in a
  file under `tests/`;
- **other:** anything else.

**Acceptance criteria**

- **AC-DEV-003.1** The command prints one line per test that ran: its
  name, its kind (todo, assertion, other, or "did not fail"), the panic's
  location and the message's first line, cut at 100 characters.
- **AC-DEV-003.2** It exits with 0 when at least one test ran and every one
  failed as todo or assertion, and with 1 when a test passed or failed as
  other.
- **AC-DEV-003.3** When the code doesn't compile, it prints the error as in
  AC-DEV-002.3 and exits with 1.
- **AC-DEV-003.4** When no test matches the filters, it says so and exits
  with 1.

## REQ-DEV-004: Running on Fedora

`cargo xtask fedora <test arguments>` runs `cargo xtask test` with the same
arguments in the Fedora checkout under WSL, so that a change is checked on
Linux before CI. It runs only on Windows. The distribution and the
checkout come from `LA_FEDORA_DISTRO` (default `FedoraLinux-45`) and
`LA_FEDORA_CHECKOUT` (default `~/dev/light-accretor`). The commands run in
bash without a login shell (`wsl -d <distro> --exec bash -c`), because the
login shell may be another one (fish) that can't parse them.

**Acceptance criteria**

- **AC-DEV-004.1** The Fedora checkout fetches the current branch from the
  Windows checkout, by its path in WSL (`C:\dev\light-accretor` is
  `/mnt/c/dev/light-accretor`), switches to the branch and fast-forwards
  it to the Windows checkout's `HEAD`. The command prints the commit.
- **AC-DEV-004.2** When the Fedora checkout has uncommitted changes, or its
  branch can't be fast-forwarded, the command says which and exits with 1
  without changing it.
- **AC-DEV-004.3** When the Windows checkout has uncommitted changes, the
  command warns that they aren't included.
- **AC-DEV-004.4** The command prints the summary of `cargo xtask test` in
  Fedora and exits with its exit code.
- **AC-DEV-004.5** On Linux the command says it runs only on Windows and
  exits with 2.

## REQ-DEV-005: Document IDs

`cargo xtask doc-ids` checks the IDs the documents define and the places
that cite them.

- **Defined:** `REQ-<AREA>-NNN` by a `## REQ-…:` heading in
  `docs/requirements/`; `AC-<AREA>-NNN.N` by a list item starting with
  `**AC-…**` there; `D-x.y` by a list item starting with `**D-x.y**` in
  `docs/architecture/decisions.md`; `NF-x.y` and `A-x.y` the same way in
  their files when they exist; `LV-N` by a `## LV-N:` heading in
  `docs/prototype/libvips-issues.md`.
- **Cited:** the same IDs anywhere in `docs/`, `CLAUDE.md`, `.claude/`,
  `src/`, `tests/` and `xtask/`, and test functions named
  `ac_<area>_<nnn>_<n>_…`, which cite `AC-<AREA>-NNN.N`. `spikes/` and
  `target/` are not read.

The PR checks run it on every pull request (AC-REL-001.9).

**Acceptance criteria**

- **AC-DEV-005.1** An ID defined twice is an error that names both places.
- **AC-DEV-005.2** A citation of an ID that isn't defined is an error at
  its place.
- **AC-DEV-005.3** A criterion `AC-<AREA>-NNN.N` defined outside the
  section of `REQ-<AREA>-NNN` is an error.
- **AC-DEV-005.4** A test named after a criterion that isn't defined is an
  error at the test.
- **AC-DEV-005.5** The command prints each error as `file:line: message`
  and their count, and exits with 1 if there is one.
- **AC-DEV-005.6** On the repository as this file's plan leaves it, the
  command finds no error.

## REQ-DEV-006: Plans

`cargo xtask plan` keeps a [plan](../process/plans.md) in step with its
roadmap and its tests.

- `plan status <plan> <status>` sets the status: `draft`,
  `approved [--date <date>]` (default today), `in-progress --tasks <n>` (_m_
  is the number of `### Task` headings), or `done --pr <n>`.
- `plan check <plan> [--task <n>]` reads the criteria in each task's
  **Covers:** line. A full ID (`AC-META-005.1`) sets the area; a short one
  after it (`006.2`) is in the same area; `<a> to <b>` is every criterion
  defined from _a_ to _b_ in the requirement file's order. Other words are
  ignored.

**Acceptance criteria**

- **AC-DEV-006.1** `plan status` changes the plan's `> Status:` line and
  the plan's row in every roadmap in `docs/plans/` that links to it, to the
  same status, and keeps the rest of the line and the row.
- **AC-DEV-006.2** When the plan has no status line, or a roadmap that
  links to it has no row with a status cell for it, `plan status` says so,
  changes nothing and exits with 1.
- **AC-DEV-006.3** `plan check` prints, for each criterion the tasks cover,
  the tests named after it (`file:line`), "checked another way" when the
  plan's **Checked another way** section names it, or "no test".
- **AC-DEV-006.4** A covered criterion that isn't defined, a short ID before
  any full one, and a range whose ends are in different requirements or in
  the wrong order are errors.
- **AC-DEV-006.5** `plan check` reports when the plan's status and its
  roadmap row differ.
- **AC-DEV-006.6** `plan check` exits with 1 if it found an error or a
  criterion with no test.

## REQ-DEV-007: Agent processes

`cargo xtask procs [--kill]` lists, and with `--kill` stops, the processes
that the calling agent left running in this checkout: a stray `cargo`, a
test binary, a `python` that never exited. It must never stop a process
the operator started, even one with the same name.

A process **belongs to the calling agent** when all of these hold:

- **The agent started it.** Its environment has `CLAUDE_PID` equal to the
  `CLAUDE_PID` in the command's own environment (Claude Code sets it in
  every shell it starts, and children inherit it, even after their parent
  exits). The command refuses `--kill` when it has no `CLAUDE_PID` itself,
  that is when the operator runs it.
- **In this checkout.** Its working folder is inside the checkout or
  worktree the command runs in, and not inside a worktree nested in it
  (`.claude/worktrees/`), where a parallel task may be working.
- **A known kind.** Its executable is `cargo`, `rustc`, `clippy-driver`,
  `rustfmt`, `python`, `python3`, `py`, `exiftool`, or an executable under
  the checkout's `target/`. Shells are never stopped.
- **Not the command itself**, nor any of its ancestors.

A process whose environment or working folder can't be read doesn't
belong to the agent.

**Acceptance criteria**

- **AC-DEV-007.1** Without `--kill`, the command prints the processes that
  belong to the calling agent (process ID, name, minutes running, working
  folder, command line cut at 100 characters), and the number of the other
  processes with a known name, by reason (another agent, another checkout,
  no agent, unreadable). It stops nothing.
- **AC-DEV-007.2** With `--kill`, it stops the processes that belong to the
  calling agent, prints each one, and checks that each has exited.
- **AC-DEV-007.3** A process with a known name started without `CLAUDE_PID`
  in its environment, or with another value, is not stopped, even when its
  working folder is the checkout.
- **AC-DEV-007.4** A process the agent started in a nested worktree, or in
  another folder, is not stopped.
- **AC-DEV-007.5** With `--kill` and no `CLAUDE_PID` in its own
  environment, the command stops nothing, says why and exits with 1.
- **AC-DEV-007.6** The command never stops itself, its parent shell or
  cargo running it.

## Open questions

- None blocking. Whether `sysinfo` reads another process's environment and
  working folder on Windows is checked by the first task of the plan
  (REQ-DEV-007 depends on it).
