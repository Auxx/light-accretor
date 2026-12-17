# Requirements

> Status: **Draft**

The requirement files in this folder are the source of truth for the
product's behaviour: where a requirement and any other document disagree, the
requirement wins. Each file belongs to one area of the
[MVP](../product/mvp.md#in-scope). Requirements are numbered `REQ-<AREA>-NNN`
and their acceptance criteria `AC-<AREA>-NNN.N`, so that plans, tests and pull
requests can cite them; a test that proves a criterion starts its name with
the criterion's ID (`ac_rel_001_3_...`). Points that the MVP marks
_(My call.)_ keep that mark here, and points decided while writing a file get
it too: they were not confirmed separately and can be revisited cheaply.

| File                       | Area                                | IDs        |
| -------------------------- | ----------------------------------- | ---------- |
| [formats.md](formats.md)   | Formats and colour                  | `REQ-FMT`  |
| [hdr.md](hdr.md)           | HDR conversions                     | `REQ-HDR`  |
| [sizing.md](sizing.md)     | Sizing                              | `REQ-SIZE` |
| [metadata.md](metadata.md) | Metadata                            | `REQ-META` |
| [profiles.md](profiles.md) | Profiles                            | `REQ-PROF` |
| [batches.md](batches.md)   | Batches and results                 | `REQ-BATCH` |
| [cli.md](cli.md)           | The CLI (a test tool, not shipped)  | `REQ-CLI`  |
| [releases.md](releases.md) | CI and releases                     | `REQ-REL`  |
| [dev-tools.md](dev-tools.md) | Developer tools (not shipped)     | `REQ-DEV`  |
