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

| File                       | Area            | IDs       |
| -------------------------- | --------------- | --------- |
| [releases.md](releases.md) | CI and releases | `REQ-REL` |
