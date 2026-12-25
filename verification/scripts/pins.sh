#!/usr/bin/env bash
# Are the proofs still about the commits that they were made from?
#
#   scripts/pins.sh            fail if a commit moved and the rest did not
#   scripts/pins.sh --write    record PostgreSQL's present pin and files in SOURCES
#
# Aeneas, PostgreSQL and Bison can each move under the proofs:
#
# * Aeneas, with the Charon, Rust and Lean that go with it. TOOLCHAIN has its
#   commit, and lakefile.toml, lake-manifest.json and lean-toolchain say the
#   same to Lean's tools. They have to agree.
# * PostgreSQL. SOURCES has the commit that the specification was written from
#   and the sha256 of each C file that it transcribes. pins.tsv and the vendored
#   files have to be the same, or the specification may describe a scanner that
#   is no longer PostgreSQL's, and the proofs would not notice.
# * Bison. SOURCES has the release whose `yyparse` the specification transcribes,
#   and tables.rs the one that made the tables.
#
# README.md names each commit ("The commits"), which is checked too, and says
# what to do when one changes. The Rust code has no commit here: the proofs are
# about the crates beside them, and scripts/translate.sh --check compares those.
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
root=$(cd "$here/.." && pwd)
write=
case ${1-} in
"") ;;
--write) write=1 ;;
*) echo "usage: pins.sh [--write]" >&2; exit 2 ;;
esac

failed=
bad() { echo "pins.sh: $*" >&2; failed=1; }
stop() { echo "pins.sh: see README.md, \"When a commit changes\"" >&2; exit 1; }
sha256() {
    if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1
}
# pin KEY: the second field of TOOLCHAIN's line KEY
pin() { awk -F'\t' -v key="$1" '$1 == key { print $2 }' "$here/TOOLCHAIN"; }
# manifest REPOSITORY: the commit that lake-manifest.json has for it
manifest() {
    awk -v url="/$1\"" 'index($0, "\"url\"") { on = index($0, url) }
        on && $1 == "\"rev\":" { gsub(/[",]/, "", $2); print $2; exit }' "$here/lake-manifest.json"
}
# same NAME VALUE WHERE VALUE WHERE
same() { [ "$2" = "$4" ] || bad "$1 is $2 in $3 and $4 in $5"; }

aeneas=$(pin aeneas)
charon=$(pin charon)
release=$(pin release)
[ "${release##*-}" = "${aeneas:0:7}" ] ||
    bad "TOOLCHAIN: the release $release is not one of the commit $aeneas"
same Aeneas "$aeneas" TOOLCHAIN "$(sed -n 's/^rev = "\(.*\)"$/\1/p' "$here/lakefile.toml")" lakefile.toml
same Aeneas "$aeneas" TOOLCHAIN "$(manifest aeneas.git)" lake-manifest.json
# What Aeneas itself asks for, once `lake` has fetched it.
source=$here/.lake/packages/aeneas
if [ -e "$source/charon-pin" ]; then
    same Charon "$charon" TOOLCHAIN "$(grep -v '^#' "$source/charon-pin")" "Aeneas's charon-pin"
    same Lean "$(cat "$here/lean-toolchain")" lean-toolchain \
        "$(cat "$source/backends/lean/lean-toolchain")" "Aeneas's lean-toolchain"
fi

# A file that Lean reads while it compiles is an input_file of lakefile.toml, or
# `lake build` would not see it change, and keep the proofs of the old one.
for path in $(grep -rhoE '"(\.\./)+[^"]+"' "$here"/Pg*/ --include='*.lean' | tr -d '"' | sed 's#^\(\.\./\)*##' | sort -u); do
    grep -qxF "path = \"../$path\"" "$here/lakefile.toml" ||
        bad "lakefile.toml has no input_file for ../$path, which Lean reads"
done

IFS=$'\t' read -r _ major tag commit < <(grep $'^postgres\t' "$here/SOURCES")
IFS=$'\t' read -r _ now_tag now_commit < <(grep "^$major"$'\t' "$root/pins.tsv")
bison=$(awk -F'\t' '$1 == "bison" { print $2 }' "$here/SOURCES")
same Bison "$bison" SOURCES \
    "$(sed -n 's/^pub const BISON_VERSION: &str = "\(.*\)";$/\1/p' "$root/crates/pg-grammar-tables/generated/$major/tables.rs")" tables.rs
# Every line has its four fields, and names files that exist.
while IFS=$'\t' read -r kind path hash readers; do
    [ "$kind" = file ] || continue
    [ -n "$readers" ] || bad "SOURCES: the line of $path is not file, path, sha256 and readers"
    [ -e "$root/vendor/postgres/$major/$path" ] || bad "SOURCES: $path is not vendored (vendor/postgres/FILES)"
    for reader in $readers; do
        [ -e "$here/$reader" ] || bad "SOURCES: there is no $reader"
    done
done <"$here/SOURCES"
[ -z "$failed" ] || stop
if [ -n "$write" ]; then
    while IFS= read -r line; do
        IFS=$'\t' read -r kind path hash readers <<<"$line"
        case $kind in
        postgres) printf 'postgres\t%s\t%s\t%s\n' "$major" "$now_tag" "$now_commit" ;;
        file) printf 'file\t%s\t%s\t%s\n' "$path" "$(sha256 "$root/vendor/postgres/$major/$path")" "$readers" ;;
        *) printf '%s\n' "$line" ;;
        esac
    done <"$here/SOURCES" >"$here/SOURCES.new"
    mv "$here/SOURCES.new" "$here/SOURCES"
    tag=$now_tag commit=$now_commit
    echo "SOURCES: the specification is of $tag, $commit"
fi
changed=
while IFS=$'\t' read -r kind path hash readers; do
    [ "$kind" = file ] || continue
    [ "$(sha256 "$root/vendor/postgres/$major/$path")" = "$hash" ] || {
        bad "$path is not the file of $tag that the specification was written from: compare what changed in it with $readers"
        changed=1
    }
done <"$here/SOURCES"
if [ "$commit" != "$now_commit" ] || [ "$tag" != "$now_tag" ]; then
    bad "the specification was written from $tag ($commit), and pins.tsv has $now_tag ($now_commit)"
    [ -n "$changed" ] || echo "pins.sh: no file that it transcribes changed: run scripts/pins.sh --write" >&2
fi

for want in "$aeneas" "$charon" "$(manifest mathlib4.git)" "$commit"; do
    grep -qF "$want" "$here/README.md" || bad "README.md, \"The commits\", does not name $want"
done
[ -z "$failed" ] || stop
echo "the proofs are of Aeneas ${aeneas:0:12}, PostgreSQL $tag (${commit:0:12}) and Bison $bison, as recorded"
