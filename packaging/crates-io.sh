#!/usr/bin/env bash
# Checks and publishes the library crates that are on crates.io (lac-core,
# lac-container; see docs/crates-io.md).
#
#   packaging/crates-io.sh check     # consistency checks + publish dry run
#   packaging/crates-io.sh publish   # publish the versions not on crates.io yet
#
# The crates have versions of their own (0.x), independent of the
# application's. `check` runs in CI on every pull request (job `crates-io`
# in ci.yml) and fails when
#   - the version of a crate in [workspace.dependencies] of the root
#     Cargo.toml is not the crate's own version (a published lac-container
#     would then accept a lac-core older than the one it was built with),
#   - a crate's copy of LICENSE differs from the repository's,
#   - `cargo publish --dry-run` fails: a missing metadata field, a file the
#     crate needs but does not package, a path dependency without version.
#     The dry run builds every crate from its packaged sources, with the
#     other crates of this list taken from those packages too (Cargo 1.90+),
#   - a crate's version is on crates.io already but what it would publish
#     now differs from it: the PR changes the crate and has to bump its
#     version (published versions can never be replaced, so the release
#     would otherwise silently leave the change out),
#   - cargo-semver-checks finds the bump too small for the API change
#     (e.g. a removed public function with only 0.1.0 -> 0.1.1).
# The last two only apply once a crate has a version on crates.io.
#
# `publish` runs in the release workflow when a tag vX.Y.Z is pushed. It
# needs CARGO_REGISTRY_TOKEN (the release workflow gets one by trusted
# publishing). Crates whose version is already on crates.io are skipped:
# most releases of the application do not change the library, and a
# re-run of a half-failed release publishes the rest.
set -euo pipefail

# In dependency order: a crate comes after the crates it depends on.
CRATES=(lac-core lac-container)

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

# The `version` of crate $1: the first `version = "..."` line of its
# manifest, which is the one in [package].
crate_version() {
    sed -n 's/^version = "\(.*\)"$/\1/p' "crates/$1/Cargo.toml" | head -n 1
}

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
    local crate version line ok=true
    for crate in "${CRATES[@]}"; do
        version="$(crate_version "$crate")"
        line="$(grep -E "^$crate = " Cargo.toml || true)"
        if [[ "$line" != *"version = \"$version\""* ]]; then
            echo "error: [workspace.dependencies] in Cargo.toml must give $crate version \"$version\" (its own version), found: $line" >&2
            ok=false
        fi
        if ! cmp -s LICENSE "crates/$crate/LICENSE"; then
            echo "error: crates/$crate/LICENSE differs from LICENSE; copy it over" >&2
            ok=false
        fi
    done
    $ok
}

# Fails when crate $1's current version is on crates.io but differs from
# what `cargo publish --dry-run` just packaged (target/package/<crate>-<ver>).
# Compares the sources, README and LICENSE; the generated Cargo.toml is left
# out because its normalized form changes with the Cargo version, and the
# version-control info and lock file always differ.
check_unchanged() {
    local crate="$1" version="$2"
    curl -sSfL -o "$tmp/$crate.crate" \
        "https://static.crates.io/crates/$crate/$crate-$version.crate"
    mkdir -p "$tmp/published"
    tar -xzf "$tmp/$crate.crate" -C "$tmp/published"
    if ! diff -r -q \
        -x .cargo_vcs_info.json -x Cargo.toml -x Cargo.toml.orig -x Cargo.lock \
        "$tmp/published/$crate-$version" "target/package/$crate-$version"; then
        echo "error: $crate $version is on crates.io already, and this change alters what it would publish." >&2
        echo "       Bump \`version\` in crates/$crate/Cargo.toml and in [workspace.dependencies] (docs/crates-io.md)." >&2
        return 1
    fi
}

# Runs cargo-semver-checks for crate $1 against its newest version on
# crates.io: the version bump must be big enough for the API change. CI
# installs the tool; locally it is skipped with a note when missing.
check_semver() {
    if ! cargo semver-checks --version > /dev/null 2>&1; then
        if [ -n "${CI:-}" ]; then
            echo "error: cargo-semver-checks is not installed" >&2
            return 1
        fi
        echo "note: cargo-semver-checks not installed; API compatibility of $1 not checked"
        return 0
    fi
    cargo semver-checks --package "$1"
}

case "${1:-}" in
check)
    check_consistency
    packages=()
    for crate in "${CRATES[@]}"; do
        packages+=(-p "$crate")
    done
    # Fresh, so that check_unchanged never sees files of an earlier run.
    rm -rf target/package
    cargo publish --dry-run --locked "${packages[@]}"
    ok=true
    for crate in "${CRATES[@]}"; do
        version="$(crate_version "$crate")"
        if ! fetch_index "$crate"; then
            echo "$crate: not on crates.io yet"
            continue
        fi
        if grep -q "\"vers\":\"$version\"" "$tmp/$crate.index"; then
            check_unchanged "$crate" "$version" || ok=false
        fi
        check_semver "$crate" || ok=false
    done
    $ok
    echo "OK: ${CRATES[*]} can be published"
    ;;
publish)
    check_consistency
    todo=()
    for crate in "${CRATES[@]}"; do
        version="$(crate_version "$crate")"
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
