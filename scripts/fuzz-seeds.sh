#!/usr/bin/env bash
# Writes the fuzz targets' seeds, fuzz/seeds/<target>/, again (TODO.md
# item 25, decision D109), from the repository root:
#
#   bash scripts/fuzz-seeds.sh
#
# 1. Builds pg-difftest with the oracle in release for PostgreSQL 18 and
#    19, the workers of the diff and walk targets, and the fuzz targets
#    for both.
# 2. `pg-difftest fuzz-seeds` writes, for each major, the golden inputs,
#    the regression corpus and the eight sets of sentences as inputs of
#    the lex target (raw/lex) and of the parse and diff targets
#    (raw/parse), into one directory, each input once.
# 3. For lex, parse and diff: `cargo fuzz cmin` keeps the inputs that
#    give the PostgreSQL 18 build its coverage, then a merge with the 19
#    build adds those that give 19 more. lex and then parse run beside
#    diff, each writing its log to the work directory.
# 4. The walk target reads choices, not text, so its seeds are the
#    minimized corpus of one run of its own from nothing, of
#    WALK_SECONDS (600 by default), in PostgreSQL 18 (decision D93).
#    The cost target has no seeds of its own: it starts from diff's
#    (decision D97).
# 5. Replaces fuzz/seeds/{lex,parse,diff,walk} and prints their sizes.
#
# It needs what the targets and the oracle need (AGENT.md,
# "Environment"): the nightly below, cargo-fuzz, Bison 3.8.2 and the
# oracle's PostgreSQL builds, which the first build makes. The work
# directory, target/fuzz-seeds or SEEDS_WORK, takes about 5 GB, most of
# it the 1.1 million files of step 2. On 4 CPUs the whole run takes
# about two hours, most of it the minimizations of parse and diff, each
# over 565,000 inputs once for each major: 2,143 s and about 2,400 s for
# parse, 2,485 s and 3,173 s for diff, side by side.
set -euo pipefail

cd "$(dirname "$0")/.."
nightly="nightly-2026-12-20"
work=${SEEDS_WORK:-target/fuzz-seeds}
walk_seconds=${WALK_SECONDS:-600}
case "$work" in /*) ;; *) work=$PWD/$work ;; esac

step() { printf '\n== %s (%s)\n' "$1" "$(date -u +%H:%M:%S)"; }

rm -rf "$work"
mkdir -p "$work"
pg19=(--no-default-features --features pg19 --target-dir "$work/fuzz-pg19")

step "builds"
cargo build --release -p pg-difftest --features oracle
cp target/release/pg-difftest "$work/pg-difftest-pg18"
cargo build --release -p pg-difftest --no-default-features --features pg19,oracle
cp target/release/pg-difftest "$work/pg-difftest-pg19"
cargo "+$nightly" fuzz build
cargo "+$nightly" fuzz build "${pg19[@]}"

step "inputs"
"$work/pg-difftest-pg18" fuzz-seeds --out "$work/raw"
"$work/pg-difftest-pg19" fuzz-seeds --out "$work/raw"

# minimize TARGET RAW: RAW's inputs, minimized for 18 then merged for 19,
# in $work/TARGET. The copy is of links: cmin replaces the directory it
# is given and leaves the files of RAW as they are. It returns each
# failure itself, since `set -e` does not stop a function called in an
# `&&` or `||` list, as both calls below are.
minimize() {
    local target=$1 raw=$2
    step "$target"
    cp -al "$raw" "$work/$target" || return
    PG_DIFFTEST_WORKER=$work/pg-difftest-pg18 \
        cargo "+$nightly" fuzz cmin "$target" "$work/$target" || return
    PG_DIFFTEST_WORKER=$work/pg-difftest-pg19 \
        cargo "+$nightly" fuzz run "$target" "${pg19[@]}" "$work/$target" "$raw" -- -merge=1 || return
    step "$target done"
}

step "lex and parse beside diff: $work/lex-parse.log, $work/diff.log"
(minimize lex "$work/raw/lex" && minimize parse "$work/raw/parse") > "$work/lex-parse.log" 2>&1 &
lex_parse=$!
status=0
minimize diff "$work/raw/parse" > "$work/diff.log" 2>&1 || status=$?
wait "$lex_parse" || status=$?
if [ "$status" -ne 0 ]; then
    echo "a minimization failed: see $work/lex-parse.log and $work/diff.log" >&2
    exit "$status"
fi

step "walk, $walk_seconds s"
mkdir -p "$work/walk"
PG_DIFFTEST_WORKER=$work/pg-difftest-pg18 \
    cargo "+$nightly" fuzz run walk "$work/walk" -- "-max_total_time=$walk_seconds"
PG_DIFFTEST_WORKER=$work/pg-difftest-pg18 \
    cargo "+$nightly" fuzz cmin walk "$work/walk"

step "fuzz/seeds"
for target in lex parse diff walk; do
    rm -rf "fuzz/seeds/$target"
    mkdir -p fuzz/seeds
    cp -r "$work/$target" "fuzz/seeds/$target"
    printf '%-6s %6d files %9d bytes\n' "$target" \
        "$(find "fuzz/seeds/$target" -type f | wc -l)" \
        "$(find "fuzz/seeds/$target" -type f -exec cat {} + | wc -c)"
done
du -sh fuzz/seeds
