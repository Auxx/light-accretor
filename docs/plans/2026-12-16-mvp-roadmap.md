# MVP Roadmap

> Status: **Approved** (owner, 2026-12-16)

This roadmap splits the [MVP](../product/mvp.md) into plans, following its
[order of work](../product/mvp.md#order-of-work), and tracks them: what each
one builds, what it needs, and how far it is. Each plan is one pull request.
The MVP's [implementation status](../product/mvp.md#implementation-status)
says what works, area by area; this file says which plans are done.

Work before 2026-12-16 was done partly without plan files; those rows link
to their pull requests instead.

## Plans

**Part A, feasibility and scope.**

| Plan | Builds | Needs | Status |
| --- | --- | --- | --- |
| [libvips feasibility](2026-12-15-libvips-feasibility.md) | The report, D-1 and D-2, `spikes/libvips-check` | – | Done (#2) |
| MVP scope (no plan file) | `docs/product/mvp.md` | libvips feasibility | Done (#3) |

**Part B, PR checks (MVP step 1).**

| Plan | Builds | Needs | Status |
| --- | --- | --- | --- |
| PR checks (no plan file) | REQ-REL-001 to 005; `checks.yml` on Windows and Linux with the pinned libvips | MVP scope | Done (#4) |

**Part C, the core with the CLI (MVP step 2).**

| Plan | Builds | Needs | Status |
| --- | --- | --- | --- |
| Requirements for the core (no plan file) | REQ-FMT, REQ-HDR, REQ-SIZE, REQ-META, REQ-CLI | PR checks | Done (#5) |
| [Core, part 1](2026-12-15-core-1-formats-sizing-cli.md) | Reading and writing every format, sizing, the test CLI | Requirements for the core | Done (#6) |
| [Core, part 2a](2026-12-16-core-2a-hdr-results-tone-mapping.md) | PQ and HLG results with light levels, tone mapping | Core, part 1 | Done (#8) |
| [Core, part 2b](2026-12-16-core-2b-gain-maps.md) | Making gain map JPEGs, gain map JPEG sources | Core, part 2a | Done (#9) |
| [Core, part 3](2026-12-15-core-3-metadata.md) | Metadata presets, DPI, XMP in gain map JPEGs | Core, part 2b | Done (#10) |

**Part D, profiles and batches (MVP step 4).**

| Plan | Builds | Needs | Status |
| --- | --- | --- | --- |
| Requirements for profiles and batches (no plan file) | REQ-PROF, REQ-BATCH, REQ-CLI-006 and 007 | Core, part 3 | Done (#13) |
| [Profiles](2026-12-17-profiles.md) | The profile model and store, the CLI's `profile` | Requirements for profiles and batches | Done (#16) |
| [Batches](2026-12-17-batches.md) | Adding source images, naming, checks, running, the CLI's `run` | Profiles | In progress (tasks 5 of 5) |

**Part E, later steps (not planned yet).** Each step starts with its
requirement files, which the owner reviews before its plans are written.

| Plan | Builds | Needs | Status |
| --- | --- | --- | --- |
| Rendering prototypes (MVP step 3) | The preview on Windows and Linux; the HDR PNG prototype | MVP scope | Not planned |
| Main window and preview (MVP step 5) | REQ-PREV, REQ-UI, then their plans; whether a result may overwrite a JPEG that is in the batch (on Windows libvips keeps a JPEG it read mapped, so writing over it fails; see the Batches plan's notes) | Rendering prototypes; Batches | Not planned |
| Packages (MVP step 6) | REQ-PKG, then its plans; the release build | Main window and preview | Not planned |
| Release tool (MVP step 7) | REQ-REL-006 to 008 | Packages | Not planned |
| Exit check (MVP step 8) | The exit criteria on the four installed packages | Release tool | Not planned |

## Waves

Plans whose needs are merged can run at the same time, each on its own
branch.

1. Core, part 2a. The rendering prototypes can run beside it, beside part
   2b and beside part 3: they don't need the core.
2. Core, part 2b.
3. Core, part 3.
4. Profiles, then batches. The rendering prototypes can still run beside
   them.
5. Main window and preview, then packages, then the release tool, then the
   exit check.

## Gates

- **Requirement files:** the owner approves each before the plans that
  need it start.
- **Plans:** the owner approves each plan before it starts.
- **Core, parts 2a, 2b and 3:** the owner's browser check of the `check`
  page (MVP exit criterion 3).
- **Main window and preview:** the owner checks the preview on both
  platforms.
- **Exit check:** the owner checks the installed packages.
