#!/usr/bin/env bash
# Checks and publishes the library crates that are on crates.io (lac-core,
# lac-container; see docs/crates-io.md).
#
#   packaging/crates-io.sh check     # consistency checks + publish dry run
#   packaging/crates-io.sh publish   # publish the versions not on crates.io yet
#
# The crates carry the application's version (`version` in
# [workspace.package]) and are published with every release that does not
# have them on crates.io yet. `check` runs in CI on every pull request (job
# `crates-io` in ci.yml) and fails when
#   - the version of a crate in [workspace.dependencies] of the root
#     Cargo.toml is not "=<workspace version>" (it has to be bumped together
#     with the workspace version, or the published lac-container would ask
#     for another release's lac-core),
#   - a crate's copy of LICENSE or LICENSE.LESSER differs from the
#     repository's (the crates are LGPL, which needs both texts),
#   - `cargo publish --dry-run` fails: a missing metadata field, a file the
#     crate needs but does not package, a path dependency without version.
#     The dry run builds every crate from its packaged sources, with the
#     other crates of this list taken from those packages too (Cargo 1.90+).
# Once a crate is on crates.io, it also runs cargo-semver-checks against
# the newest published version, as if the next release were a minor one,
# and reports a breaking API change as a warning (a GitHub annotation): it
# does not fail the PR, but such a change means the next release has to be
# a major one (docs/crates-io.md, "Versions").
#
# `publish` runs in the release workflow when a tag vX.Y.Z is pushed. It
# needs CARGO_REGISTRY_TOKEN (the release workflow gets one by trusted
# publishing). Crates whose version is already on crates.io are skipped,
# so a re-run of a half-failed release publishes the rest.
set -euo pipefail

# In dependency order: a crate comes after the crates it depends on.
CRATES=(lac-core lac-container)

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

# `version` of [workspace.package], which both crates inherit: the first
# `version = "..."` line of the root Cargo.toml, as in packaging/version.sh.
version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)"

# Fetches crate $1's entry of the crates.io sparse index to $tmp/$1.index
# (one JSON line per version; no API token, no rate limit). Returns 1 when
# the crate does not exist on crates.io yet.
fetch_index() {
    local crate="$1" status
    # Index path for names of four or more characters: ab/cd/abcd...
    status="$(curl -sS -o "$tmp/$crate.index" -w '%{http_code}' \
        "https://index.crates.io/${crate:0:2}/${crate:2:2}/$crate")"
    case "$status" in
    200) return 0 ;;
    404) return 1 ;;
    *)
        echo "error: crates.io index answered HTTP $status for $crate" >&2
        exit 1
        ;;
    esac
}

# Whether version $2 of crate $1 is on crates.io.
is_published() {
    fetch_index "$1" && grep -q "\"vers\":\"$2\"" "$tmp/$1.index"
}

check_consistency() {
    local crate file line ok=true
    for crate in "${CRATES[@]}"; do
        line="$(grep -E "^$crate = " Cargo.toml || true)"
        if [[ "$line" != *"version = \"=$version\""* ]]; then
            echo "error: [workspace.dependencies] in Cargo.toml must give $crate version \"=$version\" (the workspace version), found: $line" >&2
            ok=false
        fi
        for file in LICENSE LICENSE.LESSER; do
            if ! cmp -s "$file" "crates/$crate/$file"; then
                echo "error: crates/$crate/$file differs from $file; copy it over" >&2
                ok=false
            fi
        done
    done
    $ok
}

# Runs cargo-semver-checks for crate $1 against its newest version on
# crates.io, for a minor release, and turns a breaking change into a
# warning. CI installs the tool; locally it is skipped with a note when
# missing.
check_semver() {
    if ! cargo semver-checks --version > /dev/null 2>&1; then
        if [ -n "${CI:-}" ]; then
            echo "error: cargo-semver-checks is not installed" >&2
            return 1
        fi
        echo "note: cargo-semver-checks not installed; API compatibility of $1 not checked"
        return 0
    fi
    if ! cargo semver-checks --package "$1" --release-type minor; then
        # In GitHub Actions this line becomes a warning annotation on the run.
        echo "::warning title=Breaking API change in $1::$1 is not compatible with its newest version on crates.io; the next release has to be a major one (docs/crates-io.md)"
    fi
}

case "${1:-}" in
check)
    check_consistency
    packages=()
    for crate in "${CRATES[@]}"; do
        packages+=(-p "$crate")
    done
    cargo publish --dry-run --locked "${packages[@]}"
    for crate in "${CRATES[@]}"; do
        if fetch_index "$crate"; then
            check_semver "$crate"
        else
            echo "$crate: not on crates.io yet"
        fi
    done
    echo "OK: ${CRATES[*]} can be published"
    ;;
publish)
    check_consistency
    todo=()
    for crate in "${CRATES[@]}"; do
        if is_published "$crate" "$version"; then
            echo "$crate $version is on crates.io already, skipped"
        else
            todo+=(-p "$crate")
        fi
    done
    if [ ${#todo[@]} -eq 0 ]; then
        echo "Nothing to publish"
        exit 0
    fi
    # One call for all of them: Cargo publishes in dependency order and
    # waits until each crate is in the index before the next one needs it.
    cargo publish --locked "${todo[@]}"
    ;;
*)
    echo "usage: $0 check|publish" >&2
    exit 2
    ;;
esac
