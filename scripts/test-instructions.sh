#!/usr/bin/env bash
# Tests of scripts/instructions.sh, with stand-ins for valgrind and
# readelf, in about a second and without valgrind. Each way the gate must
# fail is shown to fail: a count above the threshold, a statement count or
# a Rust or Valgrind version that differs from the baseline's, and the
# outputs that would otherwise read as no instructions and pass, such as a
# callgrind pass with an empty, zero or missing summary. CI's instructions
# job runs it before it measures.
#
#   scripts/test-instructions.sh
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/bin"

# valgrind: `--version` (FAKE_VALGRIND_VERSION, 3.22.0 by default), or a
# run that writes a callgrind file per word of
# FAKE_SUMMARIES, the pass's summary (`-` for a file without one, `x` for
# no file), and prints bench's first line with FAKE_STATEMENTS statements.
cat > "$work/bin/valgrind" <<'EOF'
#!/usr/bin/env bash
if [ "$1" = --version ]; then
  echo "valgrind-${FAKE_VALGRIND_VERSION:-3.22.0}"
  exit 0
fi
if [ -n "${FAKE_VALGRIND_FAILS:-}" ]; then
  echo "valgrind: the run failed" >&2
  exit 1
fi
out=""
for arg in "$@"; do
  case $arg in --callgrind-out-file=*) out=${arg#*=} ;; esac
done
k=0
for summary in $FAKE_SUMMARIES; do
  k=$((k + 1))
  case $summary in
    x) ;;
    -) printf 'events: Ir\n' > "$out.$k" ;;
    *) printf 'events: Ir\nsummary: %s\n' "$summary" > "$out.$k" ;;
  esac
done
if [ -n "${FAKE_STATEMENTS:-}" ]; then
  echo "bench pg18: $FAKE_STATEMENTS statements that PostgreSQL accepts (341 it rejects left out), 1 rounds"
fi
EOF
# readelf: the binary's .comment section, which names the rustc that built
# it (FAKE_RUST, 1.97.0 by default; FAKE_NO_RUSTC for a section without it).
cat > "$work/bin/readelf" <<'EOF'
#!/usr/bin/env bash
echo
echo "String dump of section '.comment':"
if [ -z "${FAKE_NO_RUSTC:-}" ]; then
  echo "  [     0]  rustc version ${FAKE_RUST:-1.97.0} (2d8144b78 2026-07-07)"
fi
echo "  [    2d]  GCC: (Ubuntu 13.3.0-6ubuntu2~24.04.2) 13.3.0"
EOF
# A rustc on the PATH that did not build the binary: the version printed
# must not be its.
cat > "$work/bin/rustc" <<'EOF'
#!/usr/bin/env bash
echo "rustc 1.100.1 (0000000000 2026-01-01)"
EOF
chmod +x "$work/bin/valgrind" "$work/bin/readelf" "$work/bin/rustc"

printf '# a baseline\nrust\t1.97.0\nvalgrind\t3.22.0\nstatements\t1000\nreused\t13456.7\nfresh\t14740.0\n' \
  > "$work/base.tsv"

# The ten passes of a round, with the reused Parser's (3) and the fresh
# parse()'s (4) totals at 1,000 statements: the baseline's counts.
at_baseline="11 22 13456700 14740000 55 66 77 88 99 1010"

failures=0

# check NAME STATUS TEXT [VAR=VALUE ...]: runs the script with the
# variables set, and wants its exit status and TEXT in its output.
check() {
  local name=$1 want_status=$2 want_text=$3
  shift 3
  local status=0
  env PATH="$work/bin:$PATH" FAKE_SUMMARIES="$at_baseline" FAKE_STATEMENTS=1000 "$@" \
    bash "$here/instructions.sh" --binary "$work/no-binary" ${args[@]+"${args[@]}"} > "$work/out" 2>&1 \
    || status=$?
  if [ "$status" = "$want_status" ] && grep -qF -- "$want_text" "$work/out"; then
    echo "ok   $name"
  else
    echo "FAIL $name: exit $status, wanted $want_status and \"$want_text\"; it printed:"
    sed 's/^/       /' "$work/out"
    failures=$((failures + 1))
  fi
}

args=()
check "without a baseline, it prints the counts" 0 $'reused\t13456.7'
check "the Rust that built the binary, not the PATH's" 0 $'rust\t1.97.0'
check "the Valgrind it measured with" 0 $'valgrind\t3.22.0'
check "the fresh count" 0 $'fresh\t14740.0'

args=(--baseline "$work/base.tsv" --threshold 1)
check "the baseline's counts pass" 0 "ok   reused: 13456.7 per statement, +0.00% against 13456.7 (limit 1%)"
check "a count under the threshold passes" 0 "ok   reused: 13591.2 per statement, +1.00%" \
  FAKE_SUMMARIES="11 22 13591200 14740000"
check "the reused count over the threshold fails" 1 "FAIL reused: 13600.0 per statement, +1.06%" \
  FAKE_SUMMARIES="11 22 13600000 14740000"
check "the fresh count over the threshold fails" 1 "FAIL fresh: 15000.0 per statement, +1.76%" \
  FAKE_SUMMARIES="11 22 13456700 15000000"
check "a lower count passes" 0 "ok   fresh: 14000.0 per statement, -5.02%" \
  FAKE_SUMMARIES="11 22 13456700 14000000"
check "a statement count that differs fails" 1 "FAIL statements: 999, the baseline has 1000" \
  FAKE_STATEMENTS=999
check "a binary that another Rust built fails" 1 "FAIL rust: 1.98.0 built the binary, the baseline was measured with 1.97.0" \
  FAKE_RUST=1.98.0
check "another Rust still prints the comparison" 1 "ok   reused: 13456.7 per statement, +0.00%" \
  FAKE_RUST=1.98.0
check "another Valgrind fails" 1 "FAIL valgrind: 3.23.0, the baseline was measured with 3.22.0" \
  FAKE_VALGRIND_VERSION=3.23.0
check "a binary that names no rustc fails" 1 "names no rustc version in its .comment section" \
  FAKE_NO_RUSTC=1
check "a pass with no summary fails" 1 "callgrind pass 3 has no instruction count (summary: '')" \
  FAKE_SUMMARIES="11 22 - 14740000"
check "a summary of zero fails" 1 "callgrind pass 4 has no instruction count (summary: '0')" \
  FAKE_SUMMARIES="11 22 13456700 0"
check "a summary that is not a count fails" 1 "callgrind pass 3 has no instruction count (summary: '1e7')" \
  FAKE_SUMMARIES="11 22 1e7 14740000"
check "a missing pass fails" 1 "callgrind wrote no pass 4" \
  FAKE_SUMMARIES="11 22 13456700"
check "no statement count fails" 1 "bench printed no statement count" \
  FAKE_STATEMENTS=
check "a failed valgrind run fails" 1 "valgrind: the run failed" \
  FAKE_VALGRIND_FAILS=1

if [ "$failures" -gt 0 ]; then
  echo "$failures case(s) failed" >&2
  exit 1
fi
