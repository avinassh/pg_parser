#!/usr/bin/env bash
# The code of our crates that `pg-difftest check` runs: lines, regions and
# branches, from cargo-llvm-cov, for one PostgreSQL major or both (TODO.md
# item 12, our crates; decisions D108 and D130). CI's `rust-coverage` job
# runs it on main.
#
#   scripts/coverage-rust.sh [--write] [18] [19]   (both majors when none is given)
#
# It fails unless the branches of the lexer, the driver, the actions and
# the runtime that `check` does not take both ways are those that the
# major's record lists, crates/pg-difftest/baselines/<major>-rust-coverage.tsv,
# each with a reason, written by hand, why no input takes it: a branch
# that some input takes gets that input in inputs/recognizer.txt instead.
# --write rewrites the record and keeps the reasons of the branches that
# stay (scripts/coverage-rust.py says how it matches them).
#
# For each major it writes, in target/coverage-rust/:
#
#   <major>.lcov      llvm-cov's lcov export, for every file of our crates
#                     that pg-difftest links;
#   <major>.json      llvm-cov's JSON export;
#   <major>.show.txt  llvm-cov's annotated source, each line with its count
#                     and each condition with the times it went each way;
#   <major>.txt       llvm-cov's summary, a line per file, then the total;
#   <major>.md        scripts/coverage-rust.py's report, from the JSON and
#                     the annotated source: the totals per crate, the files
#                     of the lexer, the driver, the actions and the runtime,
#                     and the branches of those files that did not go both
#                     ways, by file and function;
#   <major>.check.txt what `check` printed.
#
# What it runs: `pg-difftest check` with no flags, every default set, in a
# release build of pg-difftest with the oracle, under `cargo llvm-cov run
# --branch`. Branch coverage is unstable, so the build uses the pinned
# nightly. The release profile's fat LTO is turned off
# (CARGO_PROFILE_RELEASE_LTO=off): with it, llvm-cov cannot match the
# counters of about 300 functions to their code, warns that they "have
# mismatched data", and counts them as never run. Without LTO, a run over
# the golden inputs counts the same functions as a debug build, and the
# same lines but for the debug build's assertions. Each major
# builds in a target directory of its own,
# target/coverage-rust/build-<major>/, so that the other's build is kept.
# cargo-llvm-cov gives each process its own profile, and a process that
# dies of a signal writes none. The oracle's pool runs pg-difftest's
# workers, which run only PostgreSQL's side; our parser runs in the parent.
# So a worker that dies, such as the one that the `exprLocation` statement
# crashes, loses no count of the parser's crates.
#
# Needs:
#   - the pinned nightly with LLVM's tools:
#       rustup toolchain install nightly-2026-12-20 --profile minimal \
#         --component llvm-tools-preview
#   - cargo-llvm-cov 0.9.4: cargo install cargo-llvm-cov --version 0.9.4 --locked
#   - python3, and binutils' c++filt, which demangles the functions' names;
#   - what the oracle's build needs (AGENT.md, "Environment").
#
# Takes about three minutes a major on 4 CPUs, once the oracle is built:
# under a minute to build our crates, which each run builds again
# (below), two for `check`, which runs about four times as long as
# without coverage, and seconds for the reports. Each major's build and
# profiles take about 115 MB of disk.
set -euo pipefail

NIGHTLY=nightly-2026-12-20
LLVM_COV_VERSION=0.9.4

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
out=$root/target/coverage-rust

write=()
majors=()
for arg in "$@"; do
  case $arg in
    --write) write=(--write) ;;
    *) majors+=("$arg") ;;
  esac
done
if [ ${#majors[@]} -eq 0 ]; then
  majors=(18 19)
fi
for major in "${majors[@]}"; do
  case $major in
    18 | 19) ;;
    *) echo "coverage-rust.sh: no major $major; give 18 or 19" >&2; exit 2 ;;
  esac
done

have=$(cargo llvm-cov --version 2>/dev/null || true)
if [ "$have" != "cargo-llvm-cov $LLVM_COV_VERSION" ]; then
  echo "coverage-rust.sh: needs cargo-llvm-cov $LLVM_COV_VERSION, found '${have:-none}':" >&2
  echo "  cargo install cargo-llvm-cov --version $LLVM_COV_VERSION --locked" >&2
  exit 2
fi
if ! rustup component list --installed --toolchain "$NIGHTLY" 2>/dev/null | grep -q '^llvm-tools'; then
  echo "coverage-rust.sh: needs $NIGHTLY with llvm-tools-preview:" >&2
  echo "  rustup toolchain install $NIGHTLY --profile minimal --component llvm-tools-preview" >&2
  exit 2
fi
for tool in python3 c++filt; do
  if ! command -v "$tool" > /dev/null; then
    echo "coverage-rust.sh: needs $tool" >&2
    exit 2
  fi
done

mkdir -p "$out"
failed=0
for major in "${majors[@]}"; do
  if [ "$major" = 18 ]; then
    features=(--features oracle)
  else
    features=(--no-default-features --features "pg$major,oracle")
  fi
  export CARGO_TARGET_DIR=$out/build-$major
  export CARGO_PROFILE_RELEASE_LTO=off
  llvm_cov=(cargo "+$NIGHTLY" llvm-cov)
  start=$(date +%s)
  echo "coverage-rust.sh: PostgreSQL $major: check under coverage" >&2
  # An earlier run leaves its profiles, which the reports would merge
  # with this one's, and its build. The reports read every executable of
  # pg-difftest in the target directory, and a build of another tree,
  # whose pg-difftest had other dependencies, is a second executable
  # beside this one's: its crates would be counted, never run, and the
  # functions the two share would "have mismatched data". So the run
  # starts from the workspace's artifacts and profiles removed, and
  # builds our crates again.
  "${llvm_cov[@]}" clean --workspace
  status=0
  "${llvm_cov[@]}" run --release --branch -p pg-difftest "${features[@]}" --no-report \
    -- check > "$out/$major.check.txt" || status=$?
  tail -n 1 "$out/$major.check.txt" >&2
  if [ "$status" != 0 ]; then
    echo "coverage-rust.sh: PostgreSQL $major: check failed ($status); the reports cover what it ran" >&2
    failed=1
  fi
  "${llvm_cov[@]}" report --release --branch --lcov --output-path "$out/$major.lcov"
  "${llvm_cov[@]}" report --release --branch --json --output-path "$out/$major.json"
  "${llvm_cov[@]}" report --release --branch --text --output-path "$out/$major.show.txt"
  "${llvm_cov[@]}" report --release --branch > "$out/$major.txt"
  python3 "$root/scripts/coverage-rust.py" "$out/$major.json" "$out/$major.show.txt" \
    "$root" "$major" --record "$root/crates/pg-difftest/baselines/pg$major-rust-coverage.tsv" \
    --toolchain "$NIGHTLY" --llvm-cov "$LLVM_COV_VERSION" ${write[@]+"${write[@]}"} \
    > "$out/$major.md" || failed=1
  echo "coverage-rust.sh: PostgreSQL $major in $(( $(date +%s) - start )) s: $out/$major.*" >&2
done
exit $failed
