# The library on crates.io

The cutting engine of losslessaudiocut is published on
[crates.io](https://crates.io) as two library crates:

| Crate | What it holds |
|-------|---------------|
| [`lac-core`](https://crates.io/crates/lac-core) | the data model: sample positions, packet index, edit list, tags, cut planning (no I/O, no dependencies besides `thiserror`) |
| [`lac-container`](https://crates.io/crates/lac-container) | the demuxers and muxers: open a file, plan a cut, write the kept ranges into a new file of the same format without re-encoding |

```toml
[dependencies]
lac-container = "0.1"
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

The two crates have versions of their own, independent of the
application's: `0.x` while their API still changes together with the
application's features, so that a changed function signature does not force
losslessaudiocut 2.0. Cargo treats `0.1.x -> 0.2.0` as a breaking change
and `0.1.0 -> 0.1.1` as compatible.

A version on crates.io can never be replaced, so the rules are:

- A PR that changes what a crate would publish (its sources, README or
  LICENSE) bumps its `version` once it has been published, in its
  `Cargo.toml` **and** in `[workspace.dependencies]` of the root
  `Cargo.toml`. One bump per release is enough: a second PR before the
  next release keeps the already-bumped, not yet published version.
- Breaking API changes need a minor bump while at `0.x` (`0.1.3 ->
  0.2.0`), additions or fixes a patch bump. `cargo-semver-checks` decides
  in CI.
- When `lac-core` is bumped, `lac-container`'s dependency on it changes
  too, and so lac-container is bumped as well.

`packaging/crates-io.sh check` checks all of this, and CI runs it on every
PR (job *crates.io dry run* in `.github/workflows/ci.yml`), together with a
build with the declared minimum Rust version (`rust-version`, 1.88).

## Publishing

Pushing a release tag `vX.Y.Z` (`docs/release.md`) runs the `crates-io`
job of `.github/workflows/release.yml` after the GitHub release is out. It
runs `packaging/crates-io.sh publish`, which publishes each crate whose
version is not on crates.io yet and skips the others; most application
releases do not change the library. Pre-release tags (`v1.2.0-rc1`)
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
