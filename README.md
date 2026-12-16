# Light Accretor

Light Accretor resizes and converts batches of HDR and SDR images for the
web with saved profiles, keeping HDR where the format allows and tagging
every result so that browsers show it as intended. It runs on Windows 11 and
on Linux (Wayland).

It is in development; see the [vision](docs/product/vision.md) and the
[MVP](docs/product/mvp.md).

## Development

Light Accretor is written in Rust; `rust-toolchain.toml` pins the toolchain,
which `rustup` installs on first use. It needs **libvips 8.19.0**, pinned with
its libraries in [`third_party/libvips.toml`](third_party/libvips.toml)
(REQ-REL-002). The build finds it in `third_party/libvips/`, or in the folder
that `LIBVIPS_DIR` names.

### Windows

Fetch the official libvips build (about 60 MB unpacked), then put its `bin`
folder on `PATH` for running the tests:

```powershell
pwsh scripts/fetch-libvips.ps1
$env:PATH = "$PWD\third_party\libvips\windows-x86_64\bin;$env:PATH"
cargo test --workspace
```

### Linux

Build libvips and its libraries from the pinned sources (this takes a while;
the build tools the script needs are listed at its top):

```sh
sh scripts/build-linux-deps.sh
cargo test --workspace
```

The binaries find the libraries through their rpath; no `LD_LIBRARY_PATH` is
needed.

### Checks

The PR checks ([REQ-REL-001](docs/requirements/releases.md)) run on every
pull request, on Windows and Linux:

```sh
cargo xtask check-version
cargo xtask check-pins
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Pull request titles become the commits on `master`, so they are plain
sentences for users, not _Conventional Commits_ (see `CLAUDE.md`).

### The test CLI

`light-accretor-cli` runs the core without a UI ([REQ-CLI](docs/requirements/cli.md));
it's a test tool, not part of the product:

```sh
cargo run --bin light-accretor-cli -- inspect samples
cargo run --bin light-accretor-cli -- convert samples/fh.png --out out --set format=avif --set fit=long-edge --set long-edge=1024
cargo run --bin light-accretor-cli -- check --out out/check
```

`check` writes every result of the test profile with `report.md` and
`index.html`, the page for the browser check (MVP exit criterion 3). `out/`
is ignored by git.

### Upgrading libvips

Libraries are upgraded together on both platforms, in one change to
`third_party/libvips.toml` (AC-REL-002.5):

1. Pick the new release of the
   [official Windows build](https://github.com/libvips/build-win64-mxe/releases)
   and set `url` and `sha256` in `[windows-x86_64]`.
2. Copy the versions of the libraries listed in
   `[windows-x86_64.versions]` from the archive's `versions.json`.
3. For every `[linux.<name>]` whose version changed, set `version`, `url` and
   `sha256` (download the tarball and run `sha256sum` on it).
4. Run `cargo xtask check-pins`, fetch or build libvips again
   (`pwsh scripts/fetch-libvips.ps1 -Force`, `sh scripts/build-linux-deps.sh`)
   and run the tests. The workarounds in D-1.5 may need changes; the
   conversion tests show it.

The Linux runner's cached libraries are rebuilt automatically when the pin
file or the build script changes.
