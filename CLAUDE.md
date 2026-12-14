## Always-relevant context

@docs/product/glossary.md

## Knowledge base (read when relevant)

- Product vision: `docs/product/vision.md` - describes the product's purpose,
  goals, and long-term direction.
- MVP: `docs/product/mvp.md` - the scope of the first release (which points and
  acceptance criteria of each requirement are in it, limited or deferred) and
  its implementation status.
- Requirements: `docs/requirements/` - might have multiple files per area, IDs
  REQ-<AREA>-NNN, acceptance criteria AC-<AREA>-NNN.N. These are the source of
  truth for behavior.
- Architecture decisions: `docs/architecture/decisions.md` - product and
  technical decisions not yet written up as requirements (IDs D-x.y).
- Non-functional requirements: `docs/architecture/non-functional.md` - scale,
  performance, storage, security and other quality attributes (IDs NF-x.y).
- Architecture: `docs/architecture/overview.md` - entry point to the
  architecture documents (IDs A-x.y, each document owns one range).

## Commit messages and pull request titles

Pull requests are squash-merged, so their titles become the commits on
`master`. The changelog is generated from those commits. Write every commit
message and pull request title as a plain sentence for users, not in the
_Conventional Commits_ style:

- No type or scope prefixes such as `feat:`, `fix(packaging):`, `docs:` or
  `ci:`.
- Start with a capital letter, use no full stop at the end, and say what
  changed from the user's point of view, in the glossary's terms.
- Good: `Full screen covers the whole screen again`,
  `File → Open URL… plays http(s) links`.
- Bad: `fix: full screen covers the whole screen again`,
  `feat(ui): open URL dialog`.

Rules marked _(My call.)_ were decided without explicit confirmation and can be
revisited cheaply.