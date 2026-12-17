# CI and releases

> Status: **Approved** (owner, 2026-12-15)

This file covers how changes are checked and how a release is cut and built:
the PR checks, where the runners get libvips and its codec libraries, the
version check, the release build, and the release tool's two steps (prepare
and tag). It is MVP area 10,
[CI and releases](../product/mvp.md#10-ci-and-releases-req-rel), and follows
Kinoteka's REQ-REL. _(My call, from the MVP.)_ The packages that the release
build produces are specified by [REQ-PKG](packages.md) (MVP area 9, not
written yet). Points marked _(My call.)_ come from the MVP with that mark or
were decided while writing this file.

Throughout, nothing is committed or pushed to `master` directly: every change,
the version bump included, goes through a pull request, and `master` is
protected (a repository setting; no criterion here checks it). The only thing
CI writes to the repository is a release tag. _(My call, following
Kinoteka.)_

The criteria are met in the MVP's [order of work](../product/mvp.md#order-of-work):
REQ-REL-001 to REQ-REL-005 in step 1 (the conversion tests of AC-REL-001.4
join in step 2), REQ-REL-006 with the packages in step 6, and REQ-REL-007 and
REQ-REL-008 in step 7.

## REQ-REL-001: PR checks

GitHub Actions runs the PR checks on every pull request and on every push to
`master`, on a Windows runner and on a Linux runner (Ubuntu 24.04). The checks
are `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
`cargo test --workspace` and the version check (REQ-REL-005), plus the pin
check (REQ-REL-002) and any check that another requirement adds to them. Before
them, on a pull request, a title check fails if the title is in the
_Conventional Commits_ style, since titles become the commits on `master` that
the changelog is made from. _(My call, following Kinoteka.)_

Everything but the title check, the **code checks**, runs only when a change
can affect it. A pull request whose changed files are all documentation
(files under `docs/`, and Markdown files, `*.md`, anywhere in the repository)
skips the code checks; any other changed file runs them, the workflows,
scripts, pins, samples and Cargo files included. A push to `master` always
runs them. Every pull request and every push to `master` also runs the
document ID check (REQ-DEV-005), on the Linux runner only, since it doesn't
depend on the platform. (Owner decision, 2026-12-17.)

The Rust toolchain is pinned in `rust-toolchain.toml` (with `rustfmt` and
`clippy`), so that the runners and developers format and lint with the same
version. The spikes are separate Cargo packages outside the workspace and are
not checked. _(My call.)_

**Acceptance criteria**

- **AC-REL-001.1** Opening or updating a pull request that changes a file
  other than documentation, and pushing to `master`, each start the code
  checks on both a Windows and a Linux runner.
- **AC-REL-001.2** On each runner the code checks run `cargo fmt --check`,
  `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo test --workspace`, the version check and the pin check, and fail if
  any one of them fails.
- **AC-REL-001.3** `cargo test` on each runner includes the **libvips smoke
  test**, which loads the libvips that the runner provides (REQ-REL-003,
  REQ-REL-004) and checks that:
  - its version is the pinned one (8.19.0);
  - a small image saved in each supported format, SDR and HDR where the
    format allows, loads back with its size and colour encoding, lossy JPEG
    XL included (LV-23);
  - a small HDR image saved as a gain map JPEG loads back with its gain map.

  It is not skipped on either runner. The product crate links libvips
  for it from step 1, before the core exists: the `build.rs` of D-1.3, with
  rs-vips 0.8.0 as a test dependency until the core uses it. (Owner
  decision, 2026-12-15.)
- **AC-REL-001.4** From step 2 of the order of work, `cargo test` on each
  runner also includes the core's conversion tests on the
  [samples](../../samples/README.md), built on the spike's reference images
  and ΔE ITP comparison (MVP exit criterion 2). None of them is skipped on
  either runner.
- **AC-REL-001.5** Both runners use the Rust toolchain that
  `rust-toolchain.toml` pins.
- **AC-REL-001.6** The PR checks pass on `master`.
- **AC-REL-001.7** On a pull request, the title check runs first; if the title
  starts with a lowercase type, an optional scope in brackets, an optional `!`
  and `: ` (such as `fix:` or `feat(ui):`), it fails and the other checks do
  not run. A push to `master` has no title check.
- **AC-REL-001.8** A pull request that changes only documentation (files
  under `docs/` and `*.md` files) runs the title check and the document ID
  check; the code checks are reported as skipped, not failed. A file renamed
  out of documentation, or into it from elsewhere, counts as a change to a
  file other than documentation.
- **AC-REL-001.9** Every pull request and every push to `master` runs
  `cargo xtask doc-ids` (REQ-DEV-005) on the Linux runner, after the title
  check on a pull request, and fails if it finds an error. It needs no
  libvips.

## REQ-REL-002: Pinned libvips

The libvips that the runners and the packages use is pinned in one file in the
repository, `third_party/libvips.toml`, so that an upgrade is one reviewed
change and the two platforms are upgraded together. It has a section for the
official Windows build and one entry per Linux source, each with its version,
URL and SHA-256. The downloaded and built files stay out of the repository
(`third_party/libvips/` remains ignored). _(My call: one file for both
platforms, unlike Kinoteka's two.)_

**Windows:** the official build of D-1.2,
`vips-dev-x64-all-8.19.0.zip` from `libvips/build-win64-mxe`. The pin file
also records the versions of the libraries that must match Linux, as the
archive's `versions.json` lists them.

**Linux:** libvips 8.19.0 and the libraries that decode and encode the
supported formats, handle colour and read metadata, built from source
(D-1.2): mozjpeg, libpng, libwebp, libjxl with highway and brotli, libheif
with aom, libultrahdr, lcms2, libexif and libimagequant, at the Windows
build's versions, so that both platforms encode with the same libraries.
glib, expat and zlib come from the runner's distribution, since they don't
change pixels or files. (Owner decision, 2026-12-15.) libvips is built with
the format set of the spike's Linux build, with everything built in (no
modules).

**Acceptance criteria**

- **AC-REL-002.1** Every libvips source that a runner or a package downloads
  (the Windows archive and each Linux source) is pinned in
  `third_party/libvips.toml` by version, URL and SHA-256, and the download
  fails, installing and building nothing, if its SHA-256 does not match.
- **AC-REL-002.2** Every Linux library is pinned at the version the Windows
  build has. The **pin check** (`cargo xtask check-pins`) fails when a
  version differs, when a library is pinned for one platform only, or when a
  source has no URL or SHA-256, and the PR checks run it (AC-REL-001.2).
  _(My call.)_
- **AC-REL-002.3** Fetching the Windows build fails when the archive's
  `versions.json` disagrees with the versions the pin file records for it.
  _(My call.)_
- **AC-REL-002.4** The Linux libheif is built with AV1 (aom) only, without
  HEVC (D-1.2).
- **AC-REL-002.5** Upgrading libvips or one of its libraries is one change to
  the pin file (and, for the Flatpak, to its manifest, as REQ-PKG says); the
  README says how to do it. The AppImage and the Flatpak build the Linux
  libraries from these pins (REQ-PKG).

## REQ-REL-003: libvips on the Linux runner

One script, `scripts/build-linux-deps.sh <prefix>`, downloads each Linux
source in `third_party/libvips.toml`, checks it and builds it into the prefix,
in the order of the file. `--list-packages` prints the Ubuntu 24.04 packages
it needs; the script installs nothing itself, and its comments list the Fedora
counterparts for developers. Run without a prefix, it builds into
`third_party/libvips/linux-x86_64`. (It replaces the spike's
`build-libvips-linux.sh`, which built against the distribution's codec
libraries.)
The core's `build.rs` finds libvips through `pkg-config` in the prefix that
`LIBVIPS_DIR` names, with that folder as the default (D-1.3), and links with
an rpath to it, so that a development build runs without `LD_LIBRARY_PATH`.
_(My call.)_

Building the prefix takes long (aom and libjxl above all), so the Linux runner
keeps it in the GitHub Actions cache, keyed on the runner image, the pin file
and the build script, at the same path in every run (the libraries carry it
as their rpath). A pull request can restore what a run on `master` saved;
when the cache has nothing for the key (after a pin change, or after GitHub
evicts it), the run builds the prefix and saves it. _(My call, following
Kinoteka.)_

**Acceptance criteria**

- **AC-REL-003.1** On a cache hit, the Linux runner downloads and builds no
  library source; it restores the prefix and goes on to the checks.
- **AC-REL-003.2** On a cache miss, the runner builds the prefix with
  `scripts/build-linux-deps.sh`, using only the packages that
  `--list-packages` prints, and saves it under the key; the next run with
  the same pins and script restores it.
- **AC-REL-003.3** Changing the pin file or the build script changes the
  cache key, so the next run builds a new prefix; the Rust cache is keyed on
  them too, so the build links against the new prefix.
- **AC-REL-003.4** The PR checks check that the test binaries load libvips
  and the pinned libraries from the prefix, not from the system, with
  `LD_LIBRARY_PATH` unset (`scripts/check-linux-libs.sh`).
- **AC-REL-003.5** The script builds the same prefix on a developer's Fedora
  (with the packages its comments list), and `scripts/spike.sh` still finds
  it.

## REQ-REL-004: libvips on the Windows runner

`scripts/fetch-libvips.ps1` reads the Windows pin from
`third_party/libvips.toml`, downloads the archive, checks it and unpacks it
into `third_party/libvips/windows-x86_64` (or the folder `LIBVIPS_DIR`
names), keeping its JPEG XL module folder (`bin/vips-modules-8.19/`, D-1.2).
The core's `build.rs` links `libvips.lib`, `libglib-2.0` and `libgobject-2.0`
from it (D-1.3), and the tests run with its `bin` folder on `PATH`. The
download is not cached: it's a single archive from GitHub. _(My call.)_

**Acceptance criteria**

- **AC-REL-004.1** The Windows runner runs `scripts/fetch-libvips.ps1` before
  the checks and builds and tests against the archive it unpacked, not any
  other libvips.
- **AC-REL-004.2** The libvips smoke test's JPEG XL round trip passes on the
  Windows runner, which proves that the JPEG XL module loads.
- **AC-REL-004.3** A developer gets the same libvips by running the script
  with no arguments (`pwsh scripts/fetch-libvips.ps1`); it does nothing when
  the pinned version is already unpacked.

## REQ-REL-005: Version check

The version check is a command of the release tool,
`cargo xtask check-version`, that compares the version in every file listed in
the tool as carrying one. The PR checks and the release build run it. Until
REQ-PKG adds the package files, the list is `Cargo.toml` and `Cargo.lock`.
_(My call, following Kinoteka.)_

**Acceptance criteria**

- **AC-REL-005.1** The version check succeeds when every file listed in the
  tool carries the same version as `Cargo.toml`, in that file's form (the
  `light-accretor` package in `Cargo.lock`; later `X.Y.Z.0` in the MSIX
  manifest and the newest release entry in the AppStream metainfo).
- **AC-REL-005.2** The version check fails when any listed file disagrees
  with `Cargo.toml` or carries no version.
- **AC-REL-005.3** The list the check reads is the same list the release tool
  writes in AC-REL-007.4, so a file added to it is both bumped and checked.
- **AC-REL-005.4** The version check runs in the PR checks (AC-REL-001.2) and
  in the release build (AC-REL-006.1).

## REQ-REL-006: Release build

GitHub Actions runs the release build when a tag matching `v*` is pushed. It
first checks the tag against the version, then builds the four packages of
REQ-PKG (NSIS installer, MSIX, AppImage, Flatpak) and publishes a GitHub
release for the tag with the four packages attached, plus any file REQ-PKG
puts next to a package. The packages get libvips from the same pins and
scripts as the runners (REQ-REL-002 to REQ-REL-004). The release notes are
GitHub's notes generated from the pull request titles merged since the
previous release. _(My call: a published, non-draft release, as in
Kinoteka.)_

**Acceptance criteria**

- **AC-REL-006.1** If the tag is not exactly `v` followed by the version in
  `Cargo.toml`, or the version check or the pin check fails, the release
  build stops before building any package and creates no release.
- **AC-REL-006.2** When the checks pass, the release build builds the NSIS
  installer, the MSIX package, the AppImage and the Flatpak bundle, as
  REQ-PKG specifies them.
- **AC-REL-006.3** The release build creates a published (not draft) GitHub
  release named after the tag, with all four packages attached and release
  notes generated from the merged pull requests' titles. _(My call for the
  notes.)_
- **AC-REL-006.4** If any package fails to build, no release is created.
  _(My call: the MVP's release always has all four packages attached.)_
- **AC-REL-006.5** The release build can be started by hand for any branch;
  it then builds the four packages and keeps them as workflow artifacts,
  without creating a tag or a release. _(My call.)_

## REQ-REL-007: Preparing a release

The release tool's first step is run by the owner, with one argument:
`major`, `minor` or `patch`, as `cargo xtask release <part>`. It works on
Windows and on Linux. It bumps the version in every file that carries one and
opens the release pull request; it never commits or pushes to `master`.
_(My call, following Kinoteka.)_

**Acceptance criteria**

- **AC-REL-007.1** The tool fetches from `origin` and refuses, changing
  nothing, unless the current branch is `master`, the working tree is clean
  (no staged, unstaged or untracked changes), and local `master` is identical
  to `origin/master`.
- **AC-REL-007.2** The tool refuses an argument other than `major`, `minor`
  or `patch`, changing nothing.
- **AC-REL-007.3** The new version is the next SemVer version of the one in
  `Cargo.toml` for the given part: `major` turns `1.4.2` into `2.0.0`,
  `minor` into `1.5.0`, `patch` into `1.4.3`.
- **AC-REL-007.4** The tool writes the new version to every file listed in
  the tool as carrying a version: `Cargo.toml`, `Cargo.lock`, and the files
  REQ-PKG adds (at least the MSIX manifest, as `X.Y.Z.0`, and the AppStream
  metainfo, as a new release entry). Then it runs the version check, and
  stops without committing if the check fails.
- **AC-REL-007.5** The tool commits the change as "Release vX.Y.Z" on a new
  branch `release/vX.Y.Z`, pushes that branch and opens a pull request from
  it to `master` with `gh`, with the same title.
- **AC-REL-007.6** The tool pushes no commit to `master` and creates no tag.
- **AC-REL-007.7** The README describes how to cut a release with the tool.
- **AC-REL-007.8** The tool runs on Windows and on Linux.

## REQ-REL-008: Tagging a release

The release tool's second step runs in GitHub Actions on its own. When a
release pull request is merged, a workflow creates the release tag on the
merge commit and starts the release build. Because a tag pushed with the
default `GITHUB_TOKEN` doesn't start other workflows, the workflow calls the
release build directly, as a reusable workflow. A `v*` tag pushed by hand
also starts the release build. _(My call, following Kinoteka.)_

**Acceptance criteria**

- **AC-REL-008.1** When a push to `master` changes the version in
  `Cargo.toml` to `X.Y.Z` and no tag `vX.Y.Z` exists, the workflow creates
  the annotated tag `vX.Y.Z` ("Light Accretor X.Y.Z") on that commit and the
  release build runs for it.
- **AC-REL-008.2** When the tag `vX.Y.Z` already exists, or the push does not
  change the version in `Cargo.toml`, the workflow creates no tag and starts
  no release build.
- **AC-REL-008.3** The workflow writes nothing to the repository except the
  tag: no commit, no branch.
- **AC-REL-008.4** Pushing a `v*` tag by hand starts the release build.
- **AC-REL-008.5** Running the release tool on an up-to-date `master` and
  merging the release pull request it opens produces a GitHub release with
  all four packages attached, with no other manual step (MVP exit
  criterion 5).

## Open questions

None at the moment.
