#!/usr/bin/env bash
# Fetch the PostgreSQL files listed in vendor/postgres/FILES at the pinned commit
# from pins.tsv, into vendor/postgres/<feature>/, and write SHA256SUMS.
#
#   scripts/vendor-pg.sh [pg18]
#
# The files are inputs to the generators in xtask/ and the reference text for
# hand ports. Never edit a vendored file; change the pin and re-run this script.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
feature="${1:-pg18}"
line="$(grep -P "^${feature}\t" "$root/pins.tsv" || true)"
[ -n "$line" ] || { echo "no pin for '$feature' in pins.tsv" >&2; exit 1; }
tag="$(cut -f2 <<<"$line")"; commit="$(cut -f3 <<<"$line")"
dest="$root/vendor/postgres/$feature"
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
grep -v '^\s*#' "$root/vendor/postgres/FILES" | sed '/^\s*$/d' | while read -r f; do
  mkdir -p "$tmp/$(dirname "$f")"
  curl -fsSL --retry 3 -o "$tmp/$f" "https://raw.githubusercontent.com/postgres/postgres/$commit/$f"
done
rm -rf "$dest"; mkdir -p "$dest"; cp -R "$tmp/." "$dest/"
( cd "$dest" && find . -type f ! -name SHA256SUMS ! -name PIN | sed 's|^\./||' | LC_ALL=C sort | xargs sha256sum > SHA256SUMS )
printf '%s\t%s\t%s\n' "$feature" "$tag" "$commit" > "$dest/PIN"
echo "vendored $(wc -l < "$dest/SHA256SUMS") files of $tag ($commit) into vendor/postgres/$feature"
