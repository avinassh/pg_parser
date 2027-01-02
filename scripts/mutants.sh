#!/usr/bin/env bash
# Mutation testing of our lexer, filter, driver, dispatch of actions and
# runtime with cargo-mutants, for one PostgreSQL major, against the
# major's record of the mutants that survive (TODO.md item 13, decision
# D131). By hand: nothing in CI runs it.
#
#   scripts/mutants.sh [--write] [--no-run] [--jobs N] [--file FILE]... [18|19] [-- ARGS]
#
# cargo-mutants changes one place of the code at a time (a mutant), builds
# the tests and runs them, and a mutant that every test passes on survives.
# The mutants are those of the five areas that
# docs/research/mutation_testing.md counts: every file directly under
# crates/pg-lexer/src/ (the lexer and the filter), pg-parser's driver.rs,
# actions/mod.rs, actions/support.rs and actions/hand/, and
# runtime/. Not the generated actions, nor the generated keywords.
#
# The test command is scripts/mutants-cargo.sh's five steps, which
# cargo-mutants runs as $CARGO in place of each `cargo test`: pg-lexer's
# tests, pg-parser's quick tests, tests/parse_oracle.rs, pg-parser's unit
# tests and tests/spec_depth.rs. The wrapper says how each step runs. The
# build is a debug build without debug info, which builds faster and takes
# about a third of the disk.
#
# Then scripts/mutants.py reads cargo-mutants' outcomes and compares the
# mutants that survive, missed or timed out, with the record
# crates/pg-difftest/baselines/pg<major>-mutants.tsv, which gives each a
# reason, written by hand, that no input catches it. It fails on a mutant
# that survives and that the record does not list, on a listed one that no
# longer survives or no longer exists, on an entry without a reason, and
# on a pin or a cargo-mutants other than the record's. A mutant that some
# input can catch gets the input instead of a reason: in
# crates/pg-difftest/inputs/recognizer.txt, which parse_oracle.rs reads,
# or in a unit test.
#
#   --write   rewrite the record with the mutants that survive, keeping
#             each one's reason (new ones get `-`);
#   --no-run  compare the last run's outcomes, without running anything;
#   --jobs N  run N mutants at once (cargo-mutants' -j), by default the
#             number of CPUs;
#   --file FILE
#             run the mutants of FILE alone, a path or a glob as
#             cargo-mutants' --file takes it, in place of the five areas;
#             several may be given;
#   -- ARGS   further arguments for cargo-mutants, such as -F REGEX, which
#             picks mutants by name (but never drops one that deletes a
#             field from a struct expression: cargo-mutants 27.1.0 filters
#             those by file alone), or --shard K/N.
#
# A run with --file or further arguments is partial: the comparison checks
# the mutants that it ran and leaves the record's others alone, and
# --write keeps them. It writes target/mutants/pg<major>-partial/, so that
# the last full run's output stays.
#
# It writes target/mutants/pg<major>/mutants.out/, cargo-mutants' output
# (outcomes.json, a list per outcome, a log and a diff per mutant), and
# target/mutants/pg<major>/report.md, the survivors by file and function
# with the counts by area. Each job builds in a copy of the tree under
# $TMPDIR, about 2.3 GB each.
#
# Needs cargo-mutants 27.1.0 (cargo install cargo-mutants --version 27.1.0
# --locked), which the script checks, coreutils' timeout, python3, and
# what the oracle's build needs (AGENT.md, "Environment"). A full run for
# one major takes about 80 minutes on 4 CPUs (decision D131 has the times).
set -euo pipefail

MUTANTS_VERSION=27.1.0

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

write=0
run=1
jobs=$(nproc)
major=18
extra=()
only=()
while [ $# -gt 0 ]; do
  case $1 in
  --write) write=1 ;;
  --file)
    only+=(--file "$2")
    shift
    ;;
  --no-run) run=0 ;;
  --jobs)
    jobs=$2
    shift
    ;;
  18 | 19) major=$1 ;;
  --)
    shift
    extra=("$@")
    break
    ;;
  *)
    echo "usage: scripts/mutants.sh [--write] [--no-run] [--jobs N] [--file FILE]... [18|19] [-- ARGS]" >&2
    exit 2
    ;;
  esac
  shift
done

out=target/mutants/pg$major
record=crates/pg-difftest/baselines/pg$major-mutants.tsv
# The five areas' files.
files=(
  --file 'crates/pg-lexer/src/*.rs'
  --file crates/pg-parser/src/driver.rs
  --file crates/pg-parser/src/actions/mod.rs
  --file crates/pg-parser/src/actions/support.rs
  --file 'crates/pg-parser/src/actions/hand/*.rs'
  --file 'crates/pg-parser/src/runtime/*.rs'
)
run_files=("${files[@]}")
partial=()
if [ ${#only[@]} -gt 0 ]; then run_files=("${only[@]}"); fi
if [ ${#extra[@]} -gt 0 ] || [ ${#only[@]} -gt 0 ]; then
  partial=(--partial)
  out=$out-partial
fi

if [ "$run" = 1 ]; then
  have=$(cargo-mutants mutants --version 2>/dev/null | awk '{print $2}') || true
  if [ "$have" != "$MUTANTS_VERSION" ]; then
    echo "mutants.sh: needs cargo-mutants $MUTANTS_VERSION, found '${have:-none}':" >&2
    echo "  cargo install cargo-mutants --version $MUTANTS_VERSION --locked" >&2
    exit 1
  fi
  mkdir -p "$out"
  rm -rf "$out/mutants.out" "$out/mutants.out.old"
  # Every mutant of the five areas with its place, in the tree that the
  # run copies: it names the mutants that a partial run leaves out, and
  # builds nothing.
  cargo-mutants mutants --list --json -p pg-lexer -p pg-parser "${files[@]}" > "$out/listing.json"
  # The wrapper runs from a copy, so that an edit to it during a run of
  # hours changes nothing in that run.
  cp scripts/mutants-cargo.sh "$out/cargo.sh"
  start=$(date +%s)
  status=0
  env CARGO="$root/$out/cargo.sh" REAL_CARGO="$(command -v cargo)" \
    MUTANTS_MAJOR="$major" CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 \
    cargo-mutants mutants -p pg-lexer -p pg-parser "${run_files[@]}" \
    --timeout 300 --build-timeout 900 --no-shuffle \
    -j "$jobs" -o "$out" "${extra[@]}" || status=$?
  # cargo-mutants exits 2 when a mutant survives and 3 when one times out;
  # the comparison with the record decides. Another status is its own
  # failure, such as a baseline whose tests fail (4).
  case $status in
  0 | 2 | 3) ;;
  *)
    echo "mutants.sh: cargo-mutants failed ($status); see $out/mutants.out/" >&2
    exit 1
    ;;
  esac
  echo "mutants.sh: PostgreSQL $major in $(($(date +%s) - start)) s"
fi

write_arg=()
if [ "$write" = 1 ]; then write_arg=(--write); fi
pin=$(awk -v m="pg$major" '$1 == m { print $2 "\t" $3 }' pins.tsv)
python3 scripts/mutants.py --outcomes "$out/mutants.out" --record "$record" \
  --listing "$out/listing.json" --pin "$pin" --version "$MUTANTS_VERSION" \
  --report "$out/report.md" \
  "${partial[@]}" "${write_arg[@]}"
