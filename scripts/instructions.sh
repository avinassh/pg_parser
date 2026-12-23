#!/usr/bin/env bash
# Instructions per statement of the reused Parser and of the fresh
# parse(), counted by callgrind on the release `pg-difftest bench` binary,
# as decision D84 does by hand (AGENT.md, "Commands", the callgrind block).
#
#   scripts/instructions.sh [--binary PATH] [--baseline FILE] [--threshold PCT]
#
# Prints a TSV of the Rust and Valgrind versions, the statement count and
# the two counts per statement. With --baseline, it also compares each
# count with the one in FILE and fails when it is more than PCT percent
# above it (the default is 2), or when the statement count differs (the
# baseline is then stale). The counts are not the time gate (decision D84):
# they show what a change does to one engine, with no load noise.
#
# Pass k of callgrind is the k-th run of an engine in `bench`: the ten
# engines in the report's order, so the reused Parser is pass 3 and the
# fresh parse() is pass 4 (`Engine` in crates/pg-difftest/src/bench.rs).
set -euo pipefail

binary=target/release/pg-difftest
baseline=""
threshold=2

while [ $# -gt 0 ]; do
  case $1 in
    --binary) binary=$2; shift 2 ;;
    --baseline) baseline=$2; shift 2 ;;
    --threshold) threshold=$2; shift 2 ;;
    *) echo "usage: $0 [--binary PATH] [--baseline FILE] [--threshold PCT]" >&2; exit 2 ;;
  esac
done

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# One round, collecting only inside each engine's run (about two minutes).
if ! valgrind --tool=callgrind --collect-atstart=no \
    --toggle-collect='<pg_difftest::bench::Engine>::run' \
    --dump-after='<pg_difftest::bench::Engine>::run' \
    --callgrind-out-file="$work/cg" \
    "$binary" bench --rounds 1 --warmup 0 > "$work/bench.txt" 2> "$work/valgrind.err"; then
  cat "$work/valgrind.err" >&2
  exit 1
fi

statements=$(sed -n 's/^bench [^:]*: \([0-9]*\) statements .*/\1/p' "$work/bench.txt" | head -n 1)
if [ -z "$statements" ]; then
  echo "instructions: bench printed no statement count" >&2
  exit 1
fi

# Both passes must exist: a missing one must fail here, not divide by nothing.
for pass in 3 4; do
  if [ ! -f "$work/cg.$pass" ]; then
    echo "instructions: callgrind wrote no pass $pass" >&2
    exit 1
  fi
done

# The summary of a pass is its total instruction count. It must be a
# positive integer: an empty or missing summary would divide as 0, a count
# no baseline is ever below, and the check would pass on nothing.
pass_total() {
  local total
  total=$(awk '/^summary:/ { print $2; exit }' "$work/cg.$1")
  case $total in
    '' | *[!0-9]* | 0)
      echo "instructions: callgrind pass $1 has no instruction count (summary: '$total')" >&2
      return 1
      ;;
  esac
  printf '%s\n' "$total"
}

reused_total=$(pass_total 3)
fresh_total=$(pass_total 4)
reused=$(awk -v t="$reused_total" -v n="$statements" 'BEGIN { printf "%.1f", t / n }')
fresh=$(awk -v t="$fresh_total" -v n="$statements" 'BEGIN { printf "%.1f", t / n }')
rust=$(rustc --version | awk '{ print $2 }')
valgrind_version=$(valgrind --version | sed 's/^valgrind-//')

printf 'rust\t%s\n' "$rust"
printf 'valgrind\t%s\n' "$valgrind_version"
printf 'statements\t%s\n' "$statements"
printf 'reused\t%s\n' "$reused"
printf 'fresh\t%s\n' "$fresh"

if [ -n "$baseline" ]; then
  base_statements=$(awk -F'\t' '$1 == "statements" { print $2 }' "$baseline")
  base_reused=$(awk -F'\t' '$1 == "reused" { print $2 }' "$baseline")
  base_fresh=$(awk -F'\t' '$1 == "fresh" { print $2 }' "$baseline")
  base_rust=$(awk -F'\t' '$1 == "rust" { print $2 }' "$baseline")
  base_valgrind=$(awk -F'\t' '$1 == "valgrind" { print $2 }' "$baseline")
  if [ "$rust" != "$base_rust" ] || [ "$valgrind_version" != "$base_valgrind" ]; then
    echo "note: $baseline was measured with rust $base_rust and valgrind $base_valgrind" >&2
  fi
  failed=0
  if [ "$statements" != "$base_statements" ]; then
    echo "FAIL statements: $statements, the baseline has $base_statements (update the baseline)" >&2
    failed=1
  fi
  for pair in "reused:$reused:$base_reused" "fresh:$fresh:$base_fresh"; do
    IFS=: read -r name now base <<< "$pair"
    if awk -v now="$now" -v base="$base" -v th="$threshold" \
        'BEGIN { exit !(now > base * (1 + th / 100)) }'; then
      echo "FAIL $name: $now per statement, $(awk -v now="$now" -v base="$base" 'BEGIN { printf "%+.2f", (now / base - 1) * 100 }')% against $base (limit $threshold%)" >&2
      failed=1
    else
      echo "ok   $name: $now per statement, $(awk -v now="$now" -v base="$base" 'BEGIN { printf "%+.2f", (now / base - 1) * 100 }')% against $base (limit $threshold%)" >&2
    fi
  done
  exit "$failed"
fi
