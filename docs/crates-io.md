# The library on crates.io

The cutting engine of losslessaudiocut is published on
[crates.io](https://crates.io) as two library crates:

| Crate | What it holds |
|-------|---------------|
| [`lac-core`](https://crates.io/crates/lac-core) | the data model: sample positions, packet index, edit list, tags, cut planning (no I/O, no dependencies besides `thiserror`) |
| [`lac-container`](https://crates.io/crates/lac-container) | the demuxers and muxers: open a file, plan a cut, write the kept ranges into a new file of the same format without re-encoding |

```toml
[dependencies]
lac-container = "1.2"
```

Both are pure Rust and need no system library, so they build anywhere
Rust does, including docs.rs. Their READMEs (the crates' pages on
crates.io) have a runnable example each, which `cargo test` runs as a
doctest.

## Why only these two

The other crates are marked `publish = false`:

- `lac-decode` links FFmpeg's libraries and needs their development files
  and libclang; on crates.io it would mostly fail to build (also on
  docs.rs).
- `lac-gui` needs wxWidgets (built from source), GTK on Linux, FFmpeg and
  ALSA. It is distributed as packages (`docs/release.md`, `docs/snap.md`).
- `lac-app`, `lac-peaks`, `lac-analysis` and `lac-playback` are the
  application's use cases, waveform, detection and playback; `lac-app`
  depends on `lac-decode`. They could follow if someone asks for them.
- `lac-cli` (the `lac` command) depends on `lac-app` and therefore on
  FFmpeg; `cargo install` would need the same development files. The
  command line tool is available without them through
  `pip install losslessaudiocut` (`docs/python.md`) and the release
  packages. Publishing it on crates.io is possible later (it would need
  `lac-decode`, `lac-app`, `lac-peaks`, `lac-analysis` and `lac-playback`
  published too).
- `lac-python` is the Python package, published on PyPI.

## Versions

The two crates carry the application's version (decided by Gunter,
2026-11-30): losslessaudiocut 1.3.0 publishes `lac-core` 1.3.0 and
`lac-container` 1.3.0, and `lac-container` depends on exactly the
`lac-core` of its release (`=1.3.0`). One version number everywhere, and
nothing to bump in ordinary PRs.

Cargo reads versions as semver: `^1.2` accepts 1.3.0 but not 2.0.0. So:

- A release whose library API is not compatible with the previous one
  (a removed or changed public function, type or field) has to be a
  **major** release of losslessaudiocut. CI runs `cargo-semver-checks`
  against the newest version on crates.io on every PR and adds a warning
  ("Breaking API change in lac-core") to the run when a change breaks the
  API. It does not fail the PR; whoever prepares the next release checks
  the warnings of the merged PRs (or runs `cargo semver-checks -p lac-core
  --release-type minor` and the same for lac-container) and picks the
  version. Where it is easy, prefer additions over changes, e.g. a new
  function next to the old one, or `#[non_exhaustive]` on new public enums
  and structs.
- The release PR sets `version` in `[workspace.package]` **and** the
  `=X.Y.Z` of `lac-core` and `lac-container` in `[workspace.dependencies]`
  of the root `Cargo.toml`.
- Releases without library changes publish the unchanged crates under the
  new number too, so that `lac-core` and `lac-container` 1.3.0 always
  belong to losslessaudiocut 1.3.0.

`packaging/crates-io.sh check` checks all of this, and CI runs it on every
PR (job *crates.io dry run* in `.github/workflows/ci.yml`), together with a
build with the declared minimum Rust version (`rust-version`, 1.88).

## Publishing

Pushing a release tag `vX.Y.Z` (`docs/release.md`) runs the `crates-io`
job of `.github/workflows/release.yml` after the GitHub release is out. It
runs `packaging/crates-io.sh publish`, which publishes each crate whose
version is not on crates.io yet and skips the others (when a release is
re-run). Pre-release tags (`v1.2.0-rc1`)
publish nothing.

The job authenticates with crates.io's
[trusted publishing](https://crates.io/docs/trusted-publishing): no
token is stored in the repository. Trusted publishing can only be set up
for a crate that exists, so the first version is published by hand.

### One-time setup (maintainer)

1. Log in to crates.io with the GitHub account, verify the e-mail address
   (Account Settings), and create an API token with the scopes
   `publish-new` and `publish-update` (Account Settings, API Tokens). Give
   it a short expiry: it is only needed for this step.
2. From a clean checkout of `main`:
   ```sh
   cargo login            # paste the token
   packaging/crates-io.sh check
   packaging/crates-io.sh publish
   ```
   This publishes `lac-core` and then `lac-container`.
3. For each of the two crates on crates.io: Settings, Trusted Publishing,
   Add: repository owner `gunterkoenigsmann`, repository
   `losslessaudiocut`, workflow `release.yml`, environment `crates-io`.
4. In the GitHub repository: Settings, Environments, New environment
   `crates-io` (optionally restricted to tags `v*`).
5. Revoke the token of step 1 (`cargo logout` removes it locally).

From then on every release tag publishes new crate versions by itself.
