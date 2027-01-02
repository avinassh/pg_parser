#!/usr/bin/env bash
# cargo as cargo-mutants calls it, through $CARGO, in a run of
# scripts/mutants.sh (TODO.md item 13, decision D131). Each `cargo test`
# that cargo-mutants runs becomes the steps below, the test command of
# the run; every other cargo command goes through to cargo as it is.
# cargo-mutants lets a run choose only the packages, the features and the
# arguments of one `cargo test`, and the command is five.
#
# The build phase (`cargo test --no-run`) builds each step's tests. The
# test phase runs the steps in turn and fails at the first that fails, so
# a mutant that a quick step catches costs that step alone. Each step runs:
#
#   - under its own time limit, about five times its time on an
#     unmutated tree on 4 CPUs. A step that runs past its limit is ended,
#     with the message "mutants-cargo: step N ran past its limit", and
#     the mutant counts as caught: it made the step hang, which no test
#     that passes does. cargo-mutants' own limit, above the sum of the
#     steps', stays for a build that hangs;
#   - with at most 3 GB of address space (ulimit -v), so that a mutant
#     that loops as it allocates fails its step within seconds, not after
#     taking the memory of the other jobs. The steps need under 1 GB;
#   - with PG_PARSER_STOP_AT_FIRST_FAILURE set, which makes
#     tests/parse_oracle.rs end at its first difference from PostgreSQL:
#     one is all that cargo-mutants needs, and the test's other inputs
#     would cost most of its 20 s.
#
# The steps, quickest first (times on an unmutated tree, 4 CPUs, a debug
# build):
#
#   1. pg-lexer's tests, about 0.5 s;
#   2. pg-parser's quick test files, about 4 s: golden, driver,
#      runtime_oracle, alloc, action_hashes, turso_scan, turso_compat,
#      turso_slices, driver_vs_yacc;
#   3. tests/parse_oracle.rs, every comparison with PostgreSQL's
#      raw_parser there, about 20 s;
#   4. pg-parser's unit tests, about 8 s;
#   5. tests/spec_depth.rs, the stack's depth limits and the deep trees,
#      about 11 s.
#
# MUTANTS_MAJOR (18 or 19, by default 18) picks the build's major;
# REAL_CARGO is the cargo to call, by default `cargo` on the PATH.
set -u

real=${REAL_CARGO:-cargo}
if [ "${1:-}" != test ]; then
  exec "$real" "$@"
fi
shift

case ${MUTANTS_MAJOR:-18} in
18) lexer=() parser=(--features oracle) ;;
19) lexer=(--no-default-features --features pg19)
  # shellcheck disable=SC2054 # one value of --features, two features
  parser=(--no-default-features --features pg19,oracle) ;;
*)
  echo "mutants-cargo: MUTANTS_MAJOR must be 18 or 19" >&2
  exit 2
  ;;
esac

norun=0
for a in "$@"; do
  if [ "$a" = --no-run ]; then norun=1; fi
done

# A step: its time limit in seconds, then the arguments of its `cargo
# test`.
steps=(
  "20 -p pg-lexer ${lexer[*]}"
  "30 -p pg-parser ${parser[*]} --test golden --test driver --test runtime_oracle --test alloc --test action_hashes --test turso_scan --test turso_compat --test turso_slices --test driver_vs_yacc"
  "100 -p pg-parser ${parser[*]} --test parse_oracle"
  "40 -p pg-parser ${parser[*]} --lib"
  "60 -p pg-parser ${parser[*]} --test spec_depth"
)

n=0
for step in "${steps[@]}"; do
  n=$((n + 1))
  read -ra words <<< "$step"
  limit=${words[0]}
  args=("${words[@]:1}")
  if [ "$norun" = 1 ]; then
    echo "mutants-cargo: step $n: cargo test --no-run ${args[*]}" >&2
    "$real" test --no-run "${args[@]}" || exit $?
    continue
  fi
  echo "mutants-cargo: step $n: cargo test ${args[*]} (limit ${limit} s)" >&2
  status=0
  (
    ulimit -v 3000000
    export PG_PARSER_STOP_AT_FIRST_FAILURE=1
    exec timeout -k 10 "$limit" "$real" test "${args[@]}"
  ) || status=$?
  if [ "$status" = 124 ] || [ "$status" = 137 ]; then
    echo "mutants-cargo: step $n ran past its limit of ${limit} s" >&2
    exit 1
  fi
  if [ "$status" != 0 ]; then
    exit "$status"
  fi
done
