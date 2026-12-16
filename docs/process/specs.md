# Specs

> Status: **Approved** (owner, 2026-12-16)

Light Accretor is built **spec first** (spec-driven development): no code is
written without a spec that says what it must do, unless the owner asks for
it (see [Prototypes](#prototypes)). This file says what a spec is, how one is
written from a rough idea, and when it is ready to plan.
[plans.md](plans.md) and [implementation.md](implementation.md) take it from
there.

## What counts as the spec

| Document | Holds | IDs |
| --- | --- | --- |
| [Requirements](../requirements/README.md) | Behaviour, with acceptance criteria. The source of truth: where it and anything else disagree, it wins | `REQ-<AREA>-NNN`, `AC-<AREA>-NNN.N` |
| [Decisions](../architecture/decisions.md) | Product and technical decisions not yet written up as requirements | `D-x.y` |
| Non-functional requirements, architecture (when they exist) | Quality attributes; how the parts fit | `NF-x.y`, `A-x.y` |
| [MVP](../product/mvp.md) | What is in the first release, limited or deferred | – |

"Code" here means anything that ships or checks what ships: `src/`,
`tests/`, `xtask/`, `build.rs`, CI and scripts. Documentation needs no spec.

## From a rough idea to a spec

1. **Discuss.** The owner brings a rough idea. Claude asks what is unclear,
   names the options with a recommendation, and says what it doesn't know.
   Facts that can't be settled by reading (what a library really does, how
   fast something is) become **[verify]** items, and a
   [prototype](#prototypes) answers them before the spec is finished.
2. **Write.** Claude adds to or extends the area's requirement file, in the
   file's existing form: a description, then **Acceptance criteria**, then
   **Open questions**. Points Claude decided without the owner's explicit
   confirmation are marked _(My call.)_. A decision that isn't behaviour
   goes to `decisions.md`. If the scope changes, the MVP changes in the same
   pull request.
3. **Review.** The owner reads it, and the file's status becomes
   **Approved** (owner, date). Nothing is planned from a **Draft**.

### Acceptance criteria

Each criterion is what a test (or a named check) proves, so it must be:

- **Observable:** it talks about inputs and results (a sample, a setting, a
  file written, an error), not about how the code is built.
- **Measurable:** it gives the number, the limit or the exact text, and
  names the sample (`S3`) or reference (`ramp`) it uses.
- **One thing:** one behaviour per criterion, so that one test proves it.
- **Checkable:** a test can prove it, or it names how else it is checked:
  the owner's check (the browser page on an HDR display), a measurement
  with its threshold, or a CI run.

A limit that hasn't been measured yet says so, and the plan's first
measurement confirms it or changes the requirement (as core part 1 did).

## Ready to plan

A spec is ready to plan when:

- its requirement file is **Approved**;
- no open question blocks the work (non-blocking ones can stay, marked as
  such);
- every **[verify]** item it depends on is settled, and the decisions are
  recorded.

## Changing the spec

- **During implementation**, if a requirement turns out to be wrong,
  ambiguous or impossible, the work on that point stops. Claude brings it to
  the owner with a proposed change; the requirement (or decision) is
  changed first, with the owner's approval, and then the code follows. The
  code never quietly drifts from the spec. A change that only adjusts a
  measured limit within what the requirement already allows ("confirm the
  limit with the first measurement") is recorded in the plan's notes and
  marked _(My call.)_.
- **A bug** is a result that differs from an existing criterion. It needs
  no new spec: the fix starts with a test that fails because of it
  ([implementation.md](implementation.md#tdd)). If no criterion covers the
  behaviour, the spec has a gap: the criterion is added first, which is a
  small change to the requirement file, not a whole round.
- **New behaviour** goes through the whole process above, however small.

## Prototypes

The owner can ask for code without a spec, to learn something fast. That is a
**prototype** (or spike), and it has its own lane:

- It lives in `spikes/<name>/`, as its own crate outside the workspace (like
  `spikes/libvips-check`). The core never depends on it or imports it.
- It needs no tests first, no review and no plan, although a short plan helps
  when it answers several questions.
- It ends with its findings written down: a report in
  `docs/prototype/<name>-report.md`, decisions in `decisions.md`, settled
  **[verify]** items, and problems found in upstream libraries in
  `docs/prototype/libvips-issues.md` (or a file like it).
- Its code reaches the core only through a spec and a plan, which can say
  "start from the spike's `tonemap.rs`". The code is then moved in, given
  tests first, and brought up to the core's standard.

Only the owner starts a prototype. Claude can propose one when a spec depends
on facts nobody has checked.
