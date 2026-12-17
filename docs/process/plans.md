# Plans

> Status: **Approved** (owner, 2026-12-16; changed 2026-12-17)

A plan turns part of an approved [spec](specs.md) into a set of tasks that
smaller models can carry out, in parallel where they don't touch the same
files, and that the owner can review in one sitting. How a plan is carried
out is [implementation.md](implementation.md).

## Size

- **One plan is one pull request.** When a spec area is larger, it becomes a
  series of plans ("Core, part 2a", "part 2b"), each one mergeable on its
  own, tracked by a [roadmap](#roadmaps).
- **3–6 tasks**, plus a wrap-up. A plan that needs more is split.
- **About 150 lines.** A plan links to the spec, it doesn't repeat it.

## Where plans live

`docs/plans/YYYY-MM-DD-<slug>.md`, dated when the plan is written. Plans stay
in the repository when they are done, with their notes, as the record of how
the work went. (The plans before 2026-12-16 were written in an older format
and are kept as they are.)

## Status

A plan's status is one of:

| Status | Means | Set by |
| --- | --- | --- |
| **Not planned** | Known work without a plan file yet (only in a roadmap) | the roadmap |
| **Draft** | Written, waiting for the owner | the plan's author |
| **Approved** | The owner approved it; not started | the owner's review |
| **In progress** (tasks _n_ of _m_) | Its branch exists; _n_ tasks committed | the orchestrator, at the start and after each wave |
| **Done** (#_n_) | Its pull request is merged | the plan's own pull request |

The plan's status line and its row in the roadmap always change together, in
the same commit.

## Roadmaps

When a milestone or a spec area needs more than one plan, a **roadmap**
lists them all: [the MVP's](../plans/2026-12-16-mvp-roadmap.md) is the
example. It lives beside the plans, as
`docs/plans/YYYY-MM-DD-<name>-roadmap.md`, and has:

- **Plans**, in tables by part: each plan with a link, what it builds, what
  it needs (other plans, by name) and its status. Work that is known but not
  planned yet gets a **Not planned** row, so the roadmap shows the whole way
  to the milestone, and requirement files that must come first are rows
  too.
- **Waves:** which plans can run at the same time, because what they need
  is merged and they don't change the same code.
- **Gates:** where the owner reviews or checks before work goes on.

The roadmap is written with the first plans of the milestone and approved by
the owner like a plan. After that it changes in the pull requests that
change it: a new plan adds or fills in its row, and each plan's pull request
sets its own row to **Done**.

Pull requests merge into `master` only when they are done, so `master`'s
roadmap never shows **In progress**: that state lives on the plan's branch.
To report the status of a milestone, the orchestrator reads the roadmap on
`master` and the plan branches and open pull requests (`git branch -a`,
`gh pr list`), and reports each plan as done, in progress (with its task
count from the branch) or not started.

## Template

```markdown
# <Title>

> Status: **Draft** | **Approved** (owner, date) | **In progress** (tasks n of m) | **Done** (#n)
> Roadmap: <link>, if the plan is part of one. Starts when <dependency> is merged.

**Goal:** What works when this pull request is merged, in the glossary's
terms. **Pull request:** "<title, by the rules in CLAUDE.md>"

**Spec:** the requirements and criteria this plan covers, and those it
doesn't (with where they go instead).

**Approach:** what is reused (spike code, existing modules), and the few
technical choices a task can't make on its own.

## Interfaces

Only when a test task and a code task meet: the types and signatures both
work against, so that they can be written separately.

## Tasks

### Task 1: <what it delivers>

- **Covers:** AC-…, AC-…
- **Files:** owns `…`; reads `…`
- **Depends on:** none | Task n
- **Tests:** written first by this task | by Task n
- **Checkpoint:** none | red
- **Model:** sonnet | haiku | opus
- **Done when:** the criteria's tests pass, plus anything else (a
  measurement recorded in the notes, a limit confirmed)

Short notes for the task: what to start from, what to watch out for.

## Waves

| Wave | Tasks | Notes |
| --- | --- | --- |
| 1 | 1, 2 | parallel: no shared files |
| 2 | 3 | |

## Checked another way

What tests don't prove, and how it is checked instead: the owner's browser
check, a measurement and its threshold, a CI run.

## Wrap-up

Done by the orchestrator: full checks, the MVP implementation status, the
owner's checks, the report and (when asked) the pull request.

## Notes

Filled in during implementation: measurements, requirement changes,
surprises.
```

## Tasks

A task is one subagent's job: one focused change, with its tests, that the
orchestrator can review as one diff.

- **It covers criteria.** Every task names the acceptance criteria it makes
  pass. Work that no criterion covers (a refactoring the plan needs, a
  measurement) says what is checked instead.
- **It owns files.** A task lists the files it may change. Two tasks in the
  same wave never own the same file. Files many tasks need (`src/lib.rs`'s
  module list, `Cargo.toml`, `tests/common/mod.rs`) are owned by one task,
  or are changed by the orchestrator before the wave starts.
- **It is small.** About 1–3 files owned, a few hundred lines changed, and
  its focused tests run in a few minutes. A task that needs a design choice
  across the codebase isn't a task yet: the plan makes the choice (in
  **Approach** or **Interfaces**) or the task goes to Opus.
- **It says who writes its tests** ([implementation.md](implementation.md#tdd)):
    - **The same task** (the default): the subagent writes the tests,
      checks that they fail, then makes them pass, and the orchestrator
      checks the red failures at review. A task whose tests are the hard
      part says **Checkpoint: red**, and the subagent stops after red for
      the orchestrator to check the tests first.
    - **A separate test task** for subtle maths (tone mapping, gain maps,
      colour conversions): one task writes the tests, and the reference
      implementation they compare against, from the requirement's text; a
      later task writes the code. The plan's **Interfaces** section gives
      both the same signatures.

### Choosing the model

| Model | For |
| --- | --- |
| **haiku** | Mechanical work with an exact recipe: moving code, renaming, adding a setting like the existing ones, wiring a test into a list |
| **sonnet** | Most tasks: a module with its tests, from a spec and a starting point |
| **opus** | Tasks that need judgement across the codebase or careful maths without a reference to start from. Usually the orchestrator does these itself rather than handing them out |

The model is a suggestion: the orchestrator can choose a stronger one when
it hands the task out, and says so in the report.

## Waves

Tasks are grouped into **waves**: every task in a wave depends only on
earlier waves and owns different files, so a wave's tasks can run at the
same time. Parallel tasks each build in their own worktree, which costs a
full build of the crate ([implementation.md](implementation.md#parallel-tasks)),
so two or three tasks per wave is the practical limit, and a short task is
better run after another than beside it.

A wave is also the unit of a session: the orchestrator carries out one
wave per session and closes it with the full checks
([implementation.md](implementation.md#sessions)). A wave of one short
task can go with the next wave in the same session.

## What a plan leaves out

- **The spec itself:** it links to the requirement, it doesn't restate it.
- **Code:** at most a signature in **Interfaces**.
- **The subagent's brief:** the orchestrator writes it when it hands the
  task out, from the plan, the spec and the code as it is then
  ([implementation.md](implementation.md#the-brief)).

## Review

The owner reviews the plan, and its status (and its roadmap row) becomes
**Approved**. A plan
changes during implementation only with the owner's agreement (a new task,
a task split, a criterion moved to another plan), and the change is noted in
**Notes**.
