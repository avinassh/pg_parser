#!/usr/bin/env bash
# Tests of scripts/upstream-check.sh, offline, with a stand-in for gh that
# answers from fixture files and logs each call, in a few seconds. They
# pin what reviews found wrong in it: tags are ordered as PostgreSQL
# releases them, betas and RCs before the .0; a failed API call fails the
# run and closes nothing; the script closes only the issues it opens; a
# list of commits stops under GitHub's limit for an issue's body; the majors
# come from pins.tsv; ci.yml's report of a failed run on main waits for
# every other job of ci.yml; and every job of ci.yml, and each of its
# apt-get steps, has a timeout-minutes, but a job that calls a reusable
# workflow, which GitHub does not let have one (decision D125). The
# upstream workflow's test job runs it (.github/workflows/upstream.yml).
#
#   scripts/test-upstream-check.sh
#
# It needs bash, jq and the usual tools, as the script does.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/bin"

# gh: answers from the files in $FAKE_GH, and logs each call to its `log`.
# A call whose arguments contain FAKE_GH_FAIL fails as the API can.
cat > "$work/bin/gh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
printf '%s\n' "$*" >> "$FAKE_GH/log"
if [ -n "${FAKE_GH_FAIL:-}" ] && [[ "$*" == *"$FAKE_GH_FAIL"* ]]; then
  echo "HTTP 502: Bad Gateway" >&2
  exit 1
fi
case "$1 ${2:-}" in
  "issue list") cat "$FAKE_GH/open"; exit 0 ;;
  "issue create") echo "https://github.com/test/repo/issues/99"; exit 0 ;;
  "issue edit" | "issue close") exit 0 ;;
esac
[ "$1" = api ] || { echo "fake gh: unexpected: $*" >&2; exit 2; }
path="" branch="" file=""
for arg in "$@"; do
  case $arg in
    repos/*) path=$arg ;;
    sha=*) branch=${arg#sha=} ;;
    path=*) file=${arg#path=} ;;
  esac
done
# What gh prints after the script's --jq, where the script passes one.
case $path in
  */tags) cat "$FAKE_GH/tags" ;;
  */branches) cat "$FAKE_GH/branches" ;;
  */compare/*) echo MERGEBASE ;;
  */commits/*) echo 2026-11-01T00:00:00Z ;;
  */commits)
    listing="$FAKE_GH/commits/$branch/${file//\//_}"
    if [ -f "$listing" ]; then cat "$listing"; else echo '[]'; fi
    ;;
  *) echo "fake gh: unexpected: $*" >&2; exit 2 ;;
esac
EOF
chmod +x "$work/bin/gh"

pin18=$(printf 'a%.0s' {1..40})
pin19=$(printf 'b%.0s' {1..40})

# A checkout of its own, so that the pins and FILES are the fixture's.
setup() {
  rm -rf "$work/repo" "$work/gh"
  mkdir -p "$work/repo/scripts" "$work/repo/vendor/postgres" "$work/gh/commits"
  cp "$here/upstream-check.sh" "$work/repo/scripts/"
  printf 'pg18\tREL_18_7\t%s\npg19\t%s\t%s\n' "$pin18" "${1:-REL_19_0}" "$pin19" > "$work/repo/pins.tsv"
  printf 'src/backend/parser/gram.y\nsrc/backend/parser/scan.l\nsrc/common/kwlookup.c\n' \
    > "$work/repo/vendor/postgres/FILES"
  printf 'REL_18_7\nREL_19_0\n' > "$work/gh/tags"
  printf 'REL_17_STABLE\nREL_18_STABLE\nREL_19_STABLE\nmaster\n' > "$work/gh/branches"
  : > "$work/gh/open"
  : > "$work/gh/log"
}

# commit BRANCH FILE SHA DATE SUBJECT: a commit that the branch's listing
# for FILE returns.
commit() {
  local listing="$work/gh/commits/$1/${2//\//_}"
  local entry
  entry=$(jq -n --arg sha "$3" --arg date "$4T12:00:00Z" --arg msg "$5"$'\n\nIts body.' \
    '{sha: $sha, commit: {committer: {date: $date}, message: $msg}}')
  if [ -f "$listing" ]; then
    jq --argjson e "$entry" '. + [$e]' "$listing" > "$listing.new"
    mv "$listing.new" "$listing"
  else
    mkdir -p "$(dirname "$listing")"
    jq -n --argjson e "$entry" '[$e]' > "$listing"
  fi
}

status=0
run() {
  status=0
  env -u GITHUB_STEP_SUMMARY PATH="$work/bin:$PATH" FAKE_GH="$work/gh" \
    GITHUB_REPOSITORY=test/repo "$@" bash "$work/repo/scripts/upstream-check.sh" \
    > "$work/out" 2>&1 || status=$?
}

failures=0
case_name=""
fail() {
  echo "FAIL $case_name: $1"
  sed 's/^/       /' "$work/out"
  echo "       gh calls:"
  sed 's/^/       /' "$work/gh/log"
  failures=$((failures + 1))
}
expect_status() { [ "$status" = "$1" ] || fail "exit $status, wanted $1"; }
# The output holds TEXT, which can span lines.
expect_out() { [[ $(cat "$work/out") == *"$1"* ]] || fail "no \"$1\" in its output"; }
expect_no_out() { [[ $(cat "$work/out") != *"$1"* ]] || fail "\"$1\" in its output"; }
expect_call() { grep -qF -- "$1" "$work/gh/log" || fail "no gh call with \"$1\""; }
expect_no_call() { ! grep -qF -- "$1" "$work/gh/log" || fail "a gh call with \"$1\""; }
begin() {
  case_name=$1
  echo "--   $case_name"
}

begin "nothing new: no issue, and the counts in the report"
setup
run
expect_status 0
expect_out "case 1 pg18: no tag past REL_18_7"
expect_out "case 2 REL_18_STABLE since REL_18_7: 0 commit(s)"
expect_out "case 2 master since REL_19_STABLE (merge base MERGEBASE): 0 commit(s)"
expect_no_call "issue create"

begin "the release tags past the pin, and no other"
setup
printf 'REL_17_9\nREL_18_6\nREL_18_7\nREL_18_8\nREL_18_10\nREL_18_BETA1\nREL_18_RC1\nREL_19_0\nREL_18_STABLE\n' \
  > "$work/gh/tags"
run
expect_status 0
expect_out $'case 1 pg18: REL_18_8\nREL_18_10'
expect_call "issue create --repo test/repo --title upstream: PostgreSQL 18 has a release tag past its pin (REL_18_7)"
expect_no_call "PostgreSQL 19 has a release tag"

begin "a beta pin sees the later betas, the RCs and the .0"
setup REL_19_BETA2
printf 'REL_19_BETA1\nREL_19_BETA2\nREL_19_BETA3\nREL_19_RC1\nREL_19_0\nREL_19_1\n' > "$work/gh/tags"
run
expect_status 0
expect_out $'case 1 pg19: REL_19_BETA3\nREL_19_RC1\nREL_19_0\nREL_19_1'
expect_no_out "REL_19_BETA1"

begin "an RC pin sees the .0 and not the betas"
setup REL_19_RC1
printf 'REL_19_BETA3\nREL_19_RC1\nREL_19_0\n' > "$work/gh/tags"
run
expect_status 0
expect_out "case 1 pg19: REL_19_0"
expect_no_out "REL_19_BETA3"

begin "a pin that is not a release, beta or RC stops the run"
setup REL_19_STABLE
run
expect_status 1
expect_out "the pg19 pin REL_19_STABLE is not a release, beta or RC tag of PostgreSQL 19"
expect_no_call "issue"

begin "commits that touch a parsed file, newest first, the base left out"
setup
commit REL_18_STABLE src/backend/parser/scan.l "$pin18" 2026-11-01 "The pin itself"
commit REL_18_STABLE src/backend/parser/scan.l 1111111111110000 2026-12-02 "Fix a scanner rule"
commit REL_18_STABLE src/backend/parser/gram.y 2222222222220000 2026-12-09 "Fix a grammar action"
# Section 6's list, which FILES need not name.
commit REL_18_STABLE src/include/parser/kwlist.h 3333333333330000 2026-12-05 "Add a keyword"
run DRY_RUN=1
expect_status 0
expect_out "case 2 REL_18_STABLE since REL_18_7: 3 commit(s)"
expect_out $'- 222222222222 2026-12-09 Fix a grammar action (`src/backend/parser/gram.y`)\n- 333333333333 2026-12-05 Add a keyword (`src/include/parser/kwlist.h`)\n- 111111111111 2026-12-02 Fix a scanner rule (`src/backend/parser/scan.l`)'
expect_no_out "The pin itself"
expect_out "--- DRY RUN: upstream: REL_18_STABLE changed the port's files since REL_18_7"
expect_no_out "not shown"

begin "a list longer than the budget stops, and says what it leaves out"
setup
for day in 01 02 03 04 05 06 07 08 09 10 11 12 13 14 15 16 17 18 19 20; do
  commit master src/backend/parser/gram.y "40000000000000$day" "2026-12-$day" "Change number $day"
done
run DRY_RUN=1 BODY_BUDGET=400
expect_status 0
expect_out "case 2 master since REL_19_STABLE (merge base MERGEBASE): 20 commit(s)"
expect_out "Change number 20"
expect_no_out "Change number 01"
expect_out "older commit(s) are not shown: GitHub limits an issue to"
expect_out "All of the commits: https://github.com/postgres/postgres/compare/MERGEBASE...master"
shown=$(grep -c '^- 4000' "$work/out" || true)
body_bytes=$(grep '^- 4000' "$work/out" | wc -c)
[ "$body_bytes" -le 400 ] || fail "$body_bytes bytes of lines, over the budget of 400"
expect_out "$((20 - shown)) older commit(s) are not shown"

begin "a commit that touches two parsed files is one commit, with both"
setup
commit REL_19_STABLE src/backend/parser/gram.y 6666666666660000 2026-12-11 "Add a keyword and its rule"
commit REL_19_STABLE src/include/parser/kwlist.h 6666666666660000 2026-12-11 "Add a keyword and its rule"
commit REL_19_STABLE src/backend/parser/scan.l 7777777777770000 2026-12-10 "Fix a scanner rule"
run DRY_RUN=1
expect_status 0
expect_out "case 2 REL_19_STABLE since REL_19_0: 2 commit(s)"
expect_out $'- 666666666666 2026-12-11 Add a keyword and its rule (`src/backend/parser/gram.y`, `src/include/parser/kwlist.h`)\n- 777777777777 2026-12-10 Fix a scanner rule (`src/backend/parser/scan.l`)'

begin "the majors and branches come from pins.tsv"
setup
printf '# feature\ttag\tcommit\npg20\tREL_20_BETA1\t%s\npg19\tREL_19_0\t%s\n' "$pin18" "$pin19" > "$work/repo/pins.tsv"
printf 'REL_19_0\nREL_19_1\nREL_20_BETA1\nREL_20_BETA2\n' > "$work/gh/tags"
echo REL_20_STABLE >> "$work/gh/branches"
run DRY_RUN=1
expect_status 0
expect_out $'case 1 pg19: REL_19_1\ncase 1 pg20: REL_20_BETA2'
expect_out "case 2 REL_19_STABLE since REL_19_0: 0 commit(s)"
expect_out "case 2 REL_20_STABLE since REL_20_BETA1: 0 commit(s)"
expect_out "case 2 master since REL_20_STABLE (merge base MERGEBASE): 0 commit(s)"
expect_call "compare/REL_20_STABLE...master"
expect_no_call "REL_18"
[ "$(grep -c 'repos/postgres/postgres/tags' "$work/gh/log")" = 1 ] || fail "the tags are not listed once"

begin "a major pinned before its stable branch exists is watched on master since its pin"
setup REL_19_BETA1
commit master src/backend/parser/gram.y 8888888888880000 2026-12-12 "Add a rule"
grep -vx REL_19_STABLE "$work/gh/branches" > "$work/gh/branches.new"
mv "$work/gh/branches.new" "$work/gh/branches"
run DRY_RUN=1
expect_status 0
expect_out "case 2 REL_18_STABLE since REL_18_7: 0 commit(s)"
expect_out "case 2 master since REL_19_BETA1: 1 commit(s)"
expect_out "--- DRY RUN: upstream: master changed the port's files since REL_19_BETA1"
expect_no_call "sha=REL_19_STABLE"
expect_no_call "compare/"

begin "ci.yml's report of a failed run on main needs every other job of ci.yml"
ci=$here/../.github/workflows/ci.yml
# Jobs are the keys two spaces in under `jobs:`; the needs list is one line.
awk '/^jobs:/ { on = 1; next } on && /^  [A-Za-z0-9_-]+:$/ { sub(/^  /, ""); sub(/:$/, ""); print }' "$ci" \
  | grep -vx report-main-failure | sort > "$work/jobs"
awk '/^  report-main-failure:$/ { on = 1; next } on && /^  [^ ]/ { on = 0 }
     on && /^    needs:/ { sub(/^    needs: *\[/, ""); sub(/\].*$/, ""); gsub(/ /, ""); gsub(/,/, "\n"); print }' "$ci" \
  | sort > "$work/needs"
: > "$work/gh/log"
diff "$work/jobs" "$work/needs" > "$work/out" || fail "the needs list is not every other job (< a job it lacks, > one ci.yml lacks)"
[ -s "$work/jobs" ] || fail "no jobs found in $ci"

# Decision D125. In a workflow's jobs, a job's keys are four spaces in; a
# step starts at `      - ` and its keys are eight spaces in. Comments are
# left out, so that one that names apt-get marks no step.
#
# untimed_jobs FILE: each job of FILE without a timeout-minutes, but a job
# that calls a reusable workflow, whose own keys hold a `uses:` (a step's
# is `      - uses:`, or eight spaces in). GitHub allows only name, uses,
# with, secrets, strategy, needs, if, concurrency and permissions on such a
# job, and rejects a timeout-minutes ("Supported keywords for jobs that
# call a reusable workflow",
# https://docs.github.com/en/actions/reference/workflows-and-actions/reusing-workflow-configurations);
# the called workflow's jobs take their own.
untimed_jobs() {
  awk 'function end_job() { if (job != "" && !timed && !calls) print job; timed = 0; calls = 0 }
       /^ *#/ { next }
       /^jobs:/ { on = 1; next }
       !on { next }
       /^  [A-Za-z0-9_-]+:$/ { end_job(); job = $1; sub(/:$/, "", job); next }
       /^    timeout-minutes: *[^ #]/ { timed = 1 }
       /^    uses: *[^ #]/ { calls = 1 }
       END { end_job() }' "$1"
}
# untimed_apt_steps FILE: each step of FILE that names apt-get and has no
# timeout-minutes, as `job: its first line`.
untimed_apt_steps() {
  awk 'function end_step() { if (apt && !timed) print job ": " first; step = 0; apt = 0; timed = 0 }
       /^ *#/ { next }
       /^jobs:/ { on = 1; next }
       !on { next }
       /^  [A-Za-z0-9_-]+:$/ { end_step(); job = $1; sub(/:$/, "", job); next }
       /^    [A-Za-z]/ { end_step(); next }
       /^      - / { end_step(); step = 1; first = $0; sub(/^ *- /, "", first) }
       step && /apt-get/ { apt = 1 }
       step && /^(      - |        )timeout-minutes: *[^ #]/ { timed = 1 }
       END { end_step() }' "$1"
}

begin "every job of ci.yml, and each of its apt-get steps, has a timeout-minutes"
untimed_jobs "$ci" > "$work/out"
: > "$work/gh/log"
[ ! -s "$work/out" ] || fail "a job without timeout-minutes (listed)"
untimed_apt_steps "$ci" > "$work/out"
[ ! -s "$work/out" ] || fail "an apt-get step without timeout-minutes (listed)"
grep -q 'apt-get' "$ci" || fail "no apt-get step found in $ci"

begin "the timeout check leaves out a job that calls a reusable workflow, and only that"
# Copies of ci.yml with a job more, first among the jobs or last.
with_job() {
  local where=$1 job=$2
  if [ "$where" = first ]; then
    JOB=$job awk '{ print } /^jobs:$/ { printf "%s", ENVIRON["JOB"] }' "$ci"
  else
    cat "$ci"
    printf '\n%s' "$job"
  fi
}
reusable=$'  called:\n    needs: [fmt]\n    uses: ./.github/workflows/other.yml\n    with:\n      major: pg18\n    secrets: inherit\n'
for where in first last; do
  with_job "$where" "$reusable" > "$work/ci.yml"
  untimed_jobs "$work/ci.yml" > "$work/out"
  [ ! -s "$work/out" ] || fail "a reusable workflow's caller, $where, counts as a job without timeout-minutes"
done
# A step's `uses:`, at either of its places, is not the job's.
steps_only=$'  untimed:\n    runs-on: ubuntu-24.04\n    steps:\n      - uses: actions/checkout@v7\n      - name: a step\n        uses: actions/cache@v6\n'
for where in first last; do
  with_job "$where" "$steps_only" > "$work/ci.yml"
  untimed_jobs "$work/ci.yml" > "$work/out"
  [ "$(cat "$work/out")" = untimed ] || fail "a job without timeout-minutes, $where, is not listed alone"
done
apt=$'  apt:\n    runs-on: ubuntu-24.04\n    timeout-minutes: 15\n    steps:\n      - run: sudo apt-get update && sudo apt-get install -y bison\n      - run: bison --version\n'
with_job first "$apt" > "$work/ci.yml"
untimed_jobs "$work/ci.yml" > "$work/out"
[ ! -s "$work/out" ] || fail "a job with timeout-minutes is listed"
untimed_apt_steps "$work/ci.yml" > "$work/out"
[ "$(cat "$work/out")" = "apt: run: sudo apt-get update && sudo apt-get install -y bison" ] \
  || fail "an apt-get step without timeout-minutes is not listed alone"

begin "an open issue is updated, a new case opened"
setup
commit REL_18_STABLE src/backend/parser/scan.l 1111111111110000 2026-12-02 "Fix a scanner rule"
commit REL_19_STABLE src/backend/parser/scan.l 5555555555550000 2026-12-03 "Fix it on 19"
printf "7\tupstream: REL_18_STABLE changed the port's files since REL_18_7\n" > "$work/gh/open"
run
expect_status 0
expect_call "issue edit 7 --repo test/repo"
expect_call "issue create --repo test/repo --title upstream: REL_19_STABLE changed the port's files since REL_19_0"
expect_no_call "--title upstream: REL_18_STABLE"
expect_no_call "issue close"

begin "only the script's own issues that no longer hold are closed"
setup
{
  printf "11\tupstream: PostgreSQL 18 has a release tag past its pin (REL_18_6)\n"
  printf "12\tupstream: REL_18_STABLE changed the port's files since REL_18_6\n"
  printf "13\tupstream: master changed the port's files since REL_19_STABLE (merge base 0000)\n"
  printf "14\tupstream: the check should also watch psqlscan.l\n"
  printf "15\tA person's issue\n"
  printf "16\tCI failed on main in its weekly run\n"
} > "$work/gh/open"
run
expect_status 0
expect_call "issue close 11 "
expect_call "issue close 12 "
expect_call "issue close 13 "
expect_no_call "issue close 14 "
expect_no_call "issue close 15 "
expect_no_call "issue close 16 "

begin "a dry run writes no issue"
setup
printf 'REL_18_8\n' > "$work/gh/tags"
printf "11\tupstream: PostgreSQL 19 has a release tag past its pin (REL_19_0)\n" > "$work/gh/open"
run DRY_RUN=1
expect_status 0
expect_out "--- DRY RUN: upstream: PostgreSQL 18 has a release tag past its pin (REL_18_7)"
expect_out "--- DRY RUN: would close #11"
expect_no_call "issue create"
expect_no_call "issue edit"
expect_no_call "issue close"

begin "a failed tags call fails the run and closes nothing"
setup
printf "11\tupstream: PostgreSQL 18 has a release tag past its pin (REL_18_6)\n" > "$work/gh/open"
run FAKE_GH_FAIL=/tags
[ "$status" != 0 ] || fail "exit 0, wanted a failure"
expect_no_call "issue close"

begin "a failed branch listing fails the run and closes nothing"
setup
printf "12\tupstream: REL_18_STABLE changed the port's files since REL_18_6\n" > "$work/gh/open"
run FAKE_GH_FAIL=/branches
[ "$status" != 0 ] || fail "exit 0, wanted a failure"
expect_no_call "issue close"

begin "a failed commit listing fails the run and closes nothing"
setup
printf "12\tupstream: REL_18_STABLE changed the port's files since REL_18_6\n" > "$work/gh/open"
run FAKE_GH_FAIL="path=src/backend/parser/scan.l"
[ "$status" != 0 ] || fail "exit 0, wanted a failure"
expect_no_call "issue close"

begin "a failed issue listing fails the run and opens nothing"
setup
printf 'REL_18_8\n' > "$work/gh/tags"
run FAKE_GH_FAIL="issue list"
[ "$status" != 0 ] || fail "exit 0, wanted a failure"
expect_no_call "issue create"

if [ "$failures" -gt 0 ]; then
  echo "$failures check(s) failed" >&2
  exit 1
fi
echo "every case passed"
