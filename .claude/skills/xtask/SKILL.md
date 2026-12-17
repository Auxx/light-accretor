---
name: xtask
description: Light Accretor's developer commands in `cargo xtask` - running tests with a short summary, checking red, the full checks, running on Fedora under WSL, checking document IDs, setting and checking a plan's status, and stopping processes an agent left running. Use before running `cargo test`, `cargo clippy` or `cargo fmt`, before putting libvips on PATH, before running anything in WSL, before editing a plan's status line or roadmap row, and before writing a script for one of these; also when adding a command to xtask.
---

# cargo xtask

The commands of REQ-DEV ([dev-tools.md](../../../docs/requirements/dev-tools.md))
replace the raw commands and throwaway scripts that sessions used to write
again and again. Use them instead: they prepare libvips, keep the output
short, and write the full output to a log under `target/xtask/logs/`. Each
prints its own help with `cargo xtask <command> --help`. Exit codes: 0
passed, 1 failed, 2 wrong command line.

## Which command

| To | Run | Instead of |
| --- | --- | --- |
| Run some tests | `cargo xtask test --test sizing ac_size_002` | `cargo test` piped through `grep`, `PATH=…/libvips/bin:$PATH` |
| Check that new tests fail for the right reason | `cargo xtask test --red --test hdr ac_hdr_003` | reading `panicked at` lines by hand |
| Run the full checks (fmt, Clippy, every test) | `cargo xtask test --full` (takes minutes: 600000 ms timeout) | three commands and their output |
| Run tests, or the full checks, on Linux | `cargo xtask fedora --full` or `cargo xtask fedora --test sizing` | `wsl -d … bash -c "cd … && git …"` |
| Check the documents' IDs | `cargo xtask doc-ids` | grepping for `AC-` |
| Set a plan's status and its roadmap row | `cargo xtask plan status <plan> in-progress --tasks 3 --write` | editing both by hand |
| See which criteria of a plan have tests | `cargo xtask plan check <plan> [--task <n>]` | grepping test names |
| Stop what you left running | `cargo xtask procs`, then `cargo xtask procs --kill` | `taskkill`, `pkill`, `Stop-Process` |

Notes:

- **Worktrees.** `cargo xtask test` in a worktree without
  `third_party/libvips` uses the main checkout's, so nothing needs setting.
- **Fedora** fast-forwards the Fedora checkout to this checkout's `HEAD`:
  commit first. Uncommitted changes on Windows aren't included (it warns).
  It refuses when the Fedora checkout has uncommitted changes or can't be
  fast-forwarded.
- **`plan status`** prints the changes and writes only with `--write`.
  Statuses: `draft`, `approved [--date <YYYY-MM-DD>]`,
  `in-progress --tasks <n>`, `done --pr <n>`. `<plan>` is a path or a file
  name in `docs/plans/`.
- **`procs --kill`** stops only the processes of this agent (its
  `CLAUDE_PID`) in this checkout, of a known kind; never the owner's, another
  agent's or a nested worktree's. Run it before reporting when a command may
  have left something running.
- `check-version` and `check-pins` are the release checks of CI
  (REQ-REL-005, AC-REL-002.2).

## Adding a command

A new command, or a new option, is a change to REQ-DEV first
([specs.md](../../../docs/process/specs.md)), then a plan task. In the code:

1. A module in `xtask/src/` with `pub fn command() -> cli::Command`: its
   `name`, the one-line `summary` for `cargo xtask --help`, the `usage` for
   `<command> --help`, and `run: fn(&Ctx, &[String]) -> Result<Outcome, Usage>`.
   Return `Err(Usage(..))` for a wrong command line (exit 2) and
   `Outcome::Failed` for a failed check (exit 1, with the message on stderr).
2. Add it to `commands()` in `xtask/src/main.rs` and to the module list.
3. Read and write only inside `ctx.root`. A command that changes files
   prints each change with `cli::print_change` and writes only with
   `--write` (AC-DEV-001.3).
4. Keep the logic in pure functions tested on fixtures (unit tests in the
   module; a fixture folder under `std::env::temp_dir()`); `xtask/tests/cli.rs`
   covers what needs the binary (help, exit codes).
5. Write `usage` as a plain multi-line string literal: a `\` at a line's end
   strips the next line's indentation.
6. No new dependency without the owner's agreement.
