#!/usr/bin/env bash
# Install what scripts/translate.sh needs: the release of Aeneas that
# TOOLCHAIN names, which has `charon` and `aeneas`, and the Rust nightly that
# this `charon` is built against.
#
#   scripts/setup.sh
#
# The release (160 MB, 590 MB unpacked) goes to the cache that the oracle uses,
# ${TURSO_PG_PARSER_CACHE:-$HOME/.cache/turso-pg-parser}/aeneas/<release>,
# where translate.sh finds it. rustup installs the nightly (1.5 GB).
#
# Checking the proofs needs neither of them, only Lean: `lake build`, with
# `lake` from elan, which installs the version that lean-toolchain names.
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
pin() { awk -F'\t' -v key="$1" '$1 == key { print $2 }' "$here/TOOLCHAIN"; }
release=$(pin release)
rust=$(pin rust)
root=${TURSO_PG_PARSER_CACHE:-$HOME/.cache/turso-pg-parser}/aeneas
dest=$root/$release

log() { echo "setup.sh: $*" >&2; }
die() { log "error: $*"; exit 1; }

case "$(uname -s) $(uname -m)" in
"Linux x86_64") asset=aeneas-linux-x86_64.tar.gz ;;
"Linux aarch64") asset=aeneas-linux-aarch64.tar.gz ;;
"Darwin arm64") asset=aeneas-macos-aarch64.tar.gz ;;
*) die "Aeneas has no release for $(uname -s) $(uname -m): build it at the commit in lakefile.toml, and put charon and aeneas on the PATH" ;;
esac
want=$(awk -F'\t' -v asset="$asset" '$1 == "sha256" && $2 == asset { print $3 }' "$here/TOOLCHAIN")
[ -n "$want" ] || die "TOOLCHAIN has no sha256 for $asset"

if [ -e "$dest/.done" ]; then
    log "$dest is there"
else
    mkdir -p "$root"
    work=$(mktemp -d "$root/.setup.XXXXXX")
    trap 'rm -rf "$work"' EXIT
    log "fetching $asset of $release"
    curl --fail --location --silent --show-error --output "$work/$asset" \
        "https://github.com/AeneasVerif/aeneas/releases/download/$release/$asset"
    if command -v sha256sum >/dev/null; then
        got=$(sha256sum "$work/$asset" | cut -d' ' -f1)
    else
        got=$(shasum -a 256 "$work/$asset" | cut -d' ' -f1)
    fi
    [ "$got" = "$want" ] || die "$asset has sha256 $got, and TOOLCHAIN has $want"
    mkdir "$work/unpacked"
    tar -xzf "$work/$asset" -C "$work/unpacked"
    [ -x "$work/unpacked/charon" ] && [ -x "$work/unpacked/aeneas" ] ||
        die "$asset does not have charon and aeneas at its top"
    touch "$work/unpacked/.done"
    rm -rf "$dest"
    mv "$work/unpacked" "$dest"
fi

log "installing Rust $rust, which charon runs"
rustup toolchain install "$rust" --profile minimal \
    --component rustc-dev --component llvm-tools --component rust-src --component miri >&2

"$dest/charon" version >/dev/null || die "$dest/charon does not run"
"$dest/aeneas" -version >/dev/null || die "$dest/aeneas does not run"
log "done: scripts/translate.sh uses $dest"
command -v lake >/dev/null ||
    log "Lean is not on the PATH: install elan (https://lean-lang.org/install), then run lake exe cache get and lake build"
echo "$dest"
