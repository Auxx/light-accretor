# Implementation

> Status: **Approved** (owner, 2026-12-16; changed 2026-12-17)

How an approved [plan](plans.md) becomes a pull request. The main session
(the **orchestrator**, the most capable model) hands the plan's tasks to
subagents (**implementers**, usually smaller models), reviews what they
return, puts it together and reports to the owner.

## Rules

1. **Spec first.** Every change implements an approved spec through an
   approved plan ([specs.md](specs.md)). The exceptions are the owner's
   explicit requests: a prototype, or a change the owner asks for directly.
2. **Tests first**, always, by the steps in [TDD](#tdd).
3. **The spec wins.** When the spec is wrong or unclear, the work on that
   point stops and goes to the owner ([specs.md](specs.md#changing-the-spec)).
   Neither the orchestrator nor an implementer works around it.
4. **The plan is the scope.** Anything beyond it (a new task, a new
   dependency, a criterion moved to another plan) needs the owner's
   agreement and is recorded in the plan's notes.

## TDD

Every task goes **red, then green**:

1. **Red.** The implementer writes the tests for the task's criteria, and
   just enough code for them to compile: new functions and types as stubs
   whose bodies are `todo!()`. Each test is named after its criterion
   (`ac_hdr_003_1_...`, see [requirements](../requirements/README.md)), in
   the test file the plan names.
2. **Check red.** The new tests fail **for the right reason**: on an
   assertion or on a stub's `todo!()`, not on a compile error, a missing
   sample or a panic somewhere unrelated. The implementer runs them with
   `cargo xtask test --red` (REQ-DEV-003), which prints each test's kind of
   failure and its `panicked at` line, and keeps that output for its report. The orchestrator reads the tests against the
   criteria (is every criterion proved, and would the test fail if the
   behaviour were wrong?) and the failure lines against the tests.
   - **With a checkpoint**, the implementer stops here and reports, and
     the orchestrator answers before green. A task gets a checkpoint when
     it is a separate test task, or when the brief asks for one because
     its tests are the hard part (subtle maths, a limit that is easy to get
     wrong). The orchestrator runs the red tests itself only when the
     failure lines look wrong.
   - **Without a checkpoint** (the default), the implementer goes straight
     on to green, and the green report carries the red failure lines. The
     orchestrator checks them at review. A test that failed for the wrong
     reason, or would not have failed at all, sends the task back.
3. **Green.** The implementer writes the code until the new tests pass and
   the old ones still do.
4. **Refactor**, keeping everything green.

Further rules:

- **Tests don't change after red** without a reason. If an implementer
  changes a test after it failed, its report says what and why, and the
  orchestrator decides whether the change is right.
- **Already green.** A test for behaviour that already exists (built by an
  earlier plan) can pass at once. The report lists it as **already green**,
  and the orchestrator checks that it would fail if the behaviour broke, for
  example by changing an expected value for a moment.
- **Separate test tasks.** When the plan gives the tests to their own task
  (subtle maths), that task writes the tests and a reference implementation
  from the requirement's text, not from the code it will check; the code
  task then starts at step 3.
- **Not testable.** Work that no test can prove (a browser check on an HDR
  display, a measurement, CI, packaging) is checked as the plan's
  **Checked another way** says. A refactoring needs no new tests: the
  existing ones pass before and after.
- **Bugs** start with a test that fails because of the bug.

## The loop

### Sessions

The orchestrator's context only grows, and every turn reads all of it
again, so a long session costs far more per step than a short one. A
session therefore carries out **one wave** (several short waves when they
fit), and the next wave starts in a fresh session. The state between
sessions lives in the repository, not in the conversation:

- the branch, with one commit per accepted task;
- the plan: its **In progress** (tasks _n_ of _m_) and its notes, where
  each session records the waves it finished and what the next one needs
  (decisions made, a changed interface, a test changed after red, a
  measurement).

A session starts by reading only what its wave needs: the plan, the
criteria and requirement paragraphs of the wave's tasks, and the code
those tasks touch. It doesn't reread this guideline's neighbours
([plans.md](plans.md), [specs.md](specs.md)), earlier plans or the whole
requirements file.

Commands print only what the orchestrator acts on: the `test result`
lines and the failures, the last line of Clippy, `git diff --stat`. The
commands of `cargo xtask` (REQ-DEV, the `xtask` skill) print that much
already: `test` and `test --full` a summary, with the whole output in a log
under `target/xtask/logs/`. Another long output goes to a file in the scratchpad, and the orchestrator reads
the part it needs. A command that can take more than two minutes (the full
suite, Clippy for the workspace, a release `check`) runs in the foreground
with the shell tool's longest timeout (600000 ms). Otherwise the tool
moves it to the background after two minutes, and the wait for it costs
turns.

### 1. Start

The first session of a plan:

- Make the branch from `master`, named after the plan's slug. Its first
  commit sets the plan's status, and its roadmap row, to **In progress**
  (tasks 0 of _m_) ([plans.md](plans.md#status)), with
  `cargo xtask plan status <plan> in-progress --tasks 0 --write`.
- Run the full checks once (`cargo xtask test --full`), so that failures
  that were already there aren't blamed on the plan.
- Make the shared changes the plan gives to no task (module lists,
  `Cargo.toml`), and commit them.

A later session checks out the branch, reads the plan's notes, and starts
the first wave they don't record as finished.

### 2. For each wave

1. **Brief** each task ([The brief](#the-brief)) and hand it to an
   `implementer` subagent with the plan's model. Tasks in a wave run at the
   same time, each in its own worktree ([Parallel tasks](#parallel-tasks));
   a wave of one task runs on the branch itself.
2. **Red checkpoint**, only for the tasks that have one ([TDD](#tdd)): the
   implementer stops after red and reports, and the orchestrator reads the
   tests and the failure lines. Then it tells the same implementer (with
   `SendMessage`, which keeps its context) to go on, or what to fix in the
   tests first.
3. **Review** the finished task ([Review](#review)).
4. **Accept, return or take over:**
    - **Accept:** commit the task on the branch, with a message by the
      rules in `CLAUDE.md`.
    - **Return** it to the same implementer with specific findings (file,
      line, what is wrong, which criterion). At most two rounds.
    - **Take over:** after two rounds, or when the fix is quicker to make
      than to explain, the orchestrator finishes the task itself, or hands
      it again to a stronger model. The report says so.
5. **Close the wave**, once all its tasks are accepted:
    - Run the full checks once (`cargo xtask test --full`: `cargo fmt
      --check`, Clippy for the workspace, `cargo test --workspace`).
      Implementers don't run them; a failure here goes back to the task
      that caused it.
    - In one commit: count the wave's tasks in the plan's and the
      roadmap's **In progress** (tasks _n_ of _m_, with
      `cargo xtask plan status`), and write the plan's
      notes for the next session, the wave's end included.
    - Tell the owner the wave is done, and that the next one starts in a
      fresh session.

### 3. Wrap-up

The wrap-up is a session of its own when the last wave's session is
already long.

- The full checks on Windows (`cargo xtask test --full`); on Fedora (WSL)
  too when the plan says so (`cargo xtask fedora --full`, after a commit:
  it runs at the branch's `HEAD`).
- `cargo xtask plan check <plan>`: every criterion has a test or is
  checked another way; `cargo xtask doc-ids` finds no error.
- The plan's **Checked another way**: measurements recorded in its notes;
  the owner's checks listed in the report.
- The MVP's implementation status, the plan's notes, and
  its status and roadmap row set to **Done** with the pull request's number
  (`cargo xtask plan status <plan> done --pr <n> --write`), in the same
  pull request. If the work changed what later plans need
  (a criterion moved, a new dependency between plans), the roadmap says so
  too.
- The [report](#report). The pull request only when the owner asks.

## The brief

An implementer starts with no context, so the brief carries everything the
task needs. The plan's task is its contract; the brief adds what the
orchestrator knows:

- **Task:** the plan's task, word for word, with the plan's path.
- **Criteria:** the full text of each criterion it covers, and the
  requirement's paragraphs they depend on (copied, not only linked).
- **Read first:** the files and functions to start from (the spike's code,
  the module it extends, an existing test to copy the style of), with line
  numbers where it helps.
- **Interfaces:** the signatures from the plan, and the existing types to
  use.
- **Boundaries:** the files it may change; what it must not do (change the
  spec, the plan or other files, add a dependency).
- **Commands:** how to run its focused tests
  (`cargo xtask test --test hdr ac_hdr_003`, and `--red` for the red
  check) and its test file. Not the full suite: that runs once
  per wave ([The loop](#2-for-each-wave)).
- **Checkpoint:** whether to stop after red and report ([TDD](#tdd)).
  Without one, the implementer goes on to green and reports once.

## Review

The orchestrator reviews each task's diff, not the implementer's
transcript. It reads the diff in parts rather than all at once:
`git diff --stat` first, then the task's tests in full, then the code the
criteria point at. A part it has no question about stays unread. It
checks:

- Every criterion of the task has a test, and the test proves it (it checks
  the result the criterion names, with its limit).
- The code does what the requirement says, in its terms, not only what the
  tests check.
- The task stayed in its files and its scope; nothing was added "for later".
- The red failure lines show that each new test failed for the right
  reason ([TDD](#tdd)).
- Tests changed after red are explained.
- The task's test file passes when the orchestrator runs it. The full
  suite runs when the wave closes.
- The code matches the core's style: errors through `Error`, the glossary's
  words in names and messages, no `unwrap` outside tests, comments that cite
  the requirement or decision they implement.

## Parallel tasks

A task that runs beside others gets its own worktree. The Agent tool's
`isolation: "worktree"` makes it from `master`, not from the plan's branch,
so the orchestrator makes it instead
(`git worktree add .claude/worktrees/task-<n> -b <branch>-task-<n> <branch>`)
and names the folder in the brief. In this repository that means:

- **libvips:** the worktree has no `third_party/libvips/`.
  `cargo xtask test` uses the main checkout's, so the brief needs no
  environment for it.
- **Build time:** each worktree has its own `target/` and builds the crate
  and its dependencies from scratch, which takes minutes. Sharing a target
  folder doesn't help, because cargo builds one at a time in it.
- **Bringing it back:** implementers don't commit. The orchestrator takes
  the worktree's diff and applies it to the branch, then commits it as the
  task.

When the tasks of a wave are short, running them one after another on the
branch is faster than in worktrees.

## When not to hand a task out

The orchestrator does a task itself when explaining it would take longer
than doing it (a few lines, a rename across two files), when it needs
judgement the plan didn't settle, or when it is the wrap-up. Handing out
is for tasks that are self-contained and large enough to pay for a
subagent's cold start.

## Stop and ask the owner

- The spec is wrong, unclear or can't be met.
- The plan needs another task, a split, or a criterion moved out.
- A new dependency, or a change to CI or the pinned libvips.
- A test can't be made to fail for the right reason, or can't be made to
  pass without changing it.
- A decision the plan left open that the owner should make. (Small ones
  are made, marked _(My call.)_ and listed in the report.)

## Report

At the end, the orchestrator gives the owner:

- **What works now**, in the glossary's terms.
- **Criteria:** each one the plan covers, as passing, already green,
  deferred (and where to) or checked another way.
- **Deviations:** changes to the spec or the plan, tests changed after red,
  tasks taken over, models changed, _my calls_.
- **Measurements:** test times, and the numbers the plan asked for.
- **For the owner:** the checks only the owner can make, and open
  questions.

When the owner asks for the pull request, its title is the plan's, its
description is the report, and its checklist is the plan's tasks.
