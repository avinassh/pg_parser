#!/usr/bin/env bash
# Tests of scripts/report-ci-failure.sh, offline, with a stand-in for gh
# that answers from fixture files and logs each call, in about a second
# (decision D122). They pin what the issue for a failed run on main must
# hold: the run, the commit's SHA, subject and author, each failed job with
# its link, failed steps, failed tests, errors and the end of the failed
# step's log, and no other step's; that a cancelled job, as a job that
# reaches its timeout-minutes ends (decision D125), is one of them; that the
# weekly run says so in the title; that a run whose jobs or logs the API cannot give still gets an issue;
# that the body stays under GitHub's limit; that a log's backticks cannot
# end the code block; and that a dry run opens nothing. ci.yml's check-fresh
# job runs it.
#
#   scripts/test-report-ci-failure.sh
#
# It needs bash, jq and the usual tools.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/bin"

# The stand-in: `gh api [--paginate] PATH [--jq EXPR]`, flags in any order, answers from
# $work/gh/<name>, through jq when --jq is given, as gh does; a missing
# fixture fails as the API would. `gh issue create` keeps its title and body.
cat > "$work/bin/gh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
echo "gh $*" >> "$GH_FIXTURES/log"
if [ "$1" = issue ] && [ "$2" = create ]; then
  shift 2
  while [ $# -gt 0 ]; do
    case $1 in
      --title) printf '%s\n' "$2" > "$GH_FIXTURES/title"; shift 2 ;;
      --body-file) cp "$2" "$GH_FIXTURES/body"; shift 2 ;;
      *) shift ;;
    esac
  done
  echo "https://github.com/o/r/issues/99"
  exit 0
fi
[ "$1" = api ] || { echo "stand-in gh: unexpected $*" >&2; exit 2; }
shift
path=""
jq_expr=""
while [ $# -gt 0 ]; do
  case $1 in
    --jq) jq_expr=$2; shift 2 ;;
    -*) shift ;;
    *) path=$1; shift ;;
  esac
done
case $path in
  repos/o/r/actions/runs/*/attempts/*/jobs*) file=jobs.json ;;
  repos/o/r/commits/*) file=commit.json ;;
  repos/o/r/actions/jobs/*/logs) file="log-${path#repos/o/r/actions/jobs/}"; file=${file%/logs} ;;
  *) echo "stand-in gh: no fixture for $path" >&2; exit 1 ;;
esac
[ -f "$GH_FIXTURES/$file" ] || { echo "HTTP 404: Not Found" >&2; exit 1; }
if [ -n "$jq_expr" ]; then jq -r "$jq_expr" "$GH_FIXTURES/$file"; else cat "$GH_FIXTURES/$file"; fi
EOF
chmod +x "$work/bin/gh"

failures=0
current=""
begin() { current=$1; }
fail() { echo "FAIL: $current: $1" >&2; failures=$((failures + 1)); }

setup() {
  rm -rf "$work/gh"
  mkdir -p "$work/gh"
  cat > "$work/gh/jobs.json" <<'EOF'
{"total_count": 4, "jobs": [
  {"id": 11, "name": "fmt", "conclusion": "success", "html_url": "https://github.com/o/r/actions/runs/7/job/11",
   "steps": [{"name": "Run cargo fmt --all --check", "conclusion": "success"}]},
  {"id": 12, "name": "test (pg19)", "conclusion": "failure", "html_url": "https://github.com/o/r/actions/runs/7/job/12",
   "steps": [{"name": "Set up job", "conclusion": "success"},
             {"name": "Run cargo test --workspace --no-default-features --features pg19", "conclusion": "failure"},
             {"name": "Post Run actions/checkout@v7", "conclusion": "success"}]},
  {"id": 13, "name": "platform (s390x)", "conclusion": "timed_out", "html_url": "https://github.com/o/r/actions/runs/7/job/13",
   "steps": [{"name": "Run cross test", "conclusion": "cancelled"}]},
  {"id": 14, "name": "report-main-failure", "conclusion": null, "html_url": "https://github.com/o/r/actions/runs/7/job/14", "steps": []}
]}
EOF
  cat > "$work/gh/commit.json" <<'EOF'
{"commit": {"message": "lexer: fix a rule\n\nThe body of the message.", "author": {"name": "A Person"}}}
EOF
  cat > "$work/gh/log-12" <<'EOF'
2026-12-31T14:35:24.0000000Z ##[group]Run actions/checkout@v7
2026-12-31T14:35:25.0000000Z an earlier step's line
2026-12-31T14:35:26.0000000Z ##[endgroup]
2026-12-31T14:35:27.0000000Z ##[group]Run cargo test --workspace --no-default-features --features pg19
2026-12-31T14:35:27.0000000Z cargo test --workspace --no-default-features --features pg19
2026-12-31T14:35:28.0000000Z ##[endgroup]
2026-12-31T14:36:00.0000000Z running 3 tests
2026-12-31T14:36:01.0000000Z test keywords::hash ... ok
2026-12-31T14:36:01.0000000Z test lexer::dollar_quote ... FAILED
2026-12-31T14:36:01.0000000Z test lexer::uescape ... FAILED
2026-12-31T14:36:02.0000000Z thread 'lexer::dollar_quote' panicked at crates/pg-lexer/src/lexer.rs:10:5:
2026-12-31T14:36:02.0000000Z a log line with ``` in it
2026-12-31T14:36:02.0000000Z failures:
2026-12-31T14:36:02.0000000Z     lexer::dollar_quote
2026-12-31T14:36:02.0000000Z     lexer::uescape
2026-12-31T14:36:02.0000000Z test result: FAILED. 1 passed; 2 failed
2026-12-31T14:36:03.0000000Z error: test failed, to rerun pass `-p pg-lexer --lib`
2026-12-31T14:36:03.0000000Z ##[error]Process completed with exit code 101.
2026-12-31T14:36:04.0000000Z Post job cleanup.
EOF
  : > "$work/gh/log"
  rm -f "$work/gh/title" "$work/gh/body"
}

run() {
  set +e
  env PATH="$work/bin:$PATH" GH_FIXTURES="$work/gh" GH_REPO=o/r RUN_ID=7 RUN_ATTEMPT=1 \
    SHA=0123456789abcdef0123456789abcdef01234567 EVENT=push GITHUB_SERVER_URL=https://github.com \
    "$@" bash "$here/report-ci-failure.sh" > "$work/out" 2> "$work/err"
  status=$?
  set -e
}
expect_status() { [ "$status" -eq "$1" ] || fail "exit status $status, not $1 ($(cat "$work/err"))"; }
expect_title() { grep -qxF -- "$1" "$work/gh/title" 2>/dev/null || fail "title is '$(cat "$work/gh/title" 2>/dev/null)', not '$1'"; }
expect_body() { grep -qF -- "$1" "$work/gh/body" 2>/dev/null || fail "the body lacks: $1"; }
expect_no_body() { if grep -qF -- "$1" "$work/gh/body" 2>/dev/null; then fail "the body holds: $1"; fi; }

begin "a failed push to main opens an issue with the run, the commit and each failed job"
setup
run
expect_status 0
expect_title "CI failed on main at 0123456: test (pg19), platform (s390x)"
expect_body "https://github.com/o/r/actions/runs/7 (attempt 1, event \`push\`)"
expect_body "[\`0123456\`](https://github.com/o/r/commit/0123456789abcdef0123456789abcdef01234567) lexer: fix a rule (A Person)"
expect_body "**Full SHA:** \`0123456789abcdef0123456789abcdef01234567\`"
expect_body "**Failed jobs:** 2"
expect_body "### \`test (pg19)\` (failure)"
expect_body "https://github.com/o/r/actions/runs/7/job/12"
expect_body "**Failed step:** Run cargo test --workspace --no-default-features --features pg19"
expect_body "  - \`lexer::dollar_quote\`"
expect_body "  - \`lexer::uescape\`"
expect_body "error: test failed, to rerun pass \`-p pg-lexer --lib\`"
expect_body "thread 'lexer::dollar_quote' panicked at crates/pg-lexer/src/lexer.rs:10:5:"
expect_body "Process completed with exit code 101."
expect_body "test result: FAILED. 1 passed; 2 failed"
expect_body "### \`platform (s390x)\` (timed_out)"
expect_body "**Failed step:** Run cross test"
expect_body "gh run rerun 7 --failed"
expect_no_body "### \`fmt\`"
expect_no_body "report-main-failure"
expect_no_body "body of the message"

begin "the excerpt is the failed step's output, without the earlier steps or the cleanup"
expect_no_body "an earlier step's line"
expect_no_body "Post job cleanup."
expect_no_body "2026-12-31T14:36:01"
expect_body "running 3 tests"

begin "a log's backticks cannot end the code block"
expect_no_body 'a log line with ``` in it'
expect_body "a log line with"

begin "a job whose log the API does not give still gets its section"
expect_body "**Log:** not available from the API; open the job."

begin "a cancelled job is named with its conclusion and its step"
# As run 53039699661's instructions (pg18), held in apt-get until GitHub
# cancelled it at six hours (decision D125): the job and the step that ran
# end cancelled, the later steps are skipped but those that always run, and
# the runner's error line ends the step's log.
setup
cat > "$work/gh/jobs.json" <<'EOF'
{"total_count": 3, "jobs": [
  {"id": 11, "name": "fmt", "conclusion": "success", "html_url": "https://github.com/o/r/actions/runs/7/job/11",
   "steps": [{"name": "Run cargo fmt --all --check", "conclusion": "success"}]},
  {"id": 15, "name": "instructions (pg18)", "conclusion": "cancelled", "html_url": "https://github.com/o/r/actions/runs/7/job/15",
   "steps": [{"name": "Set up job", "conclusion": "success"},
             {"name": "Run sudo apt-get update && sudo apt-get install -y bison flex valgrind=1:3.22.0-0ubuntu3", "conclusion": "cancelled"},
             {"name": "Run cargo build --release -p pg-difftest $BUILD", "conclusion": "skipped"},
             {"name": "Run sccache --show-stats", "conclusion": "success"},
             {"name": "Complete job", "conclusion": "success"}]},
  {"id": 14, "name": "report-main-failure", "conclusion": null, "html_url": "https://github.com/o/r/actions/runs/7/job/14", "steps": []}
]}
EOF
cat > "$work/gh/log-15" <<'EOF'
2026-12-31T21:17:15.3983109Z ##[group]Run sudo apt-get update && sudo apt-get install -y bison flex valgrind=1:3.22.0-0ubuntu3
2026-12-31T21:17:15.3983771Z sudo apt-get update && sudo apt-get install -y bison flex valgrind=1:3.22.0-0ubuntu3
2026-12-31T21:17:15.4062755Z ##[endgroup]
2026-12-31T21:17:32.2374408Z Get:5 https://archive.ubuntu.com/ubuntu noble-security InRelease [126 kB]
2027-01-01T03:17:12.0125656Z ##[error]The operation was canceled.
2027-01-01T03:17:12.0384268Z ##[group]Run sccache --show-stats
2027-01-01T03:17:12.0400000Z Compile requests                      0
2027-01-01T03:17:12.4471636Z Cleaning up orphan processes
EOF
run
expect_status 0
expect_title "CI failed on main at 0123456: instructions (pg18)"
expect_body "**Failed jobs:** 1"
expect_body "### \`instructions (pg18)\` (cancelled)"
expect_body "https://github.com/o/r/actions/runs/7/job/15"
expect_body "**Failed step:** Run sudo apt-get update && sudo apt-get install -y bison flex valgrind=1:3.22.0-0ubuntu3"
expect_body "The operation was canceled."
expect_body "Get:5 https://archive.ubuntu.com/ubuntu noble-security InRelease [126 kB]"
expect_no_body "Run cargo build"
expect_no_body "Compile requests"
expect_no_body "### \`fmt\`"

begin "the weekly run says so in its title"
setup
run EVENT=schedule
expect_status 0
expect_title "CI failed on main in its weekly run at 0123456: test (pg19), platform (s390x)"

begin "more than three failed jobs are counted in the title"
setup
jq '.jobs += [range(20; 24) | {id: ., name: "job \(.)", conclusion: "failure", html_url: "u", steps: []}]' \
  "$work/gh/jobs.json" > "$work/gh/jobs.new" && mv "$work/gh/jobs.new" "$work/gh/jobs.json"
run
expect_status 0
expect_title "CI failed on main at 0123456: test (pg19), platform (s390x), job 20 and 3 more"
expect_body "**Failed jobs:** 6"

begin "a run whose jobs the API cannot list still gets an issue that links it"
setup
rm "$work/gh/jobs.json" "$work/gh/commit.json"
run
expect_status 0
expect_title "CI failed on main at 0123456: see the run"
expect_body "https://github.com/o/r/actions/runs/7"
expect_body "the API did not list the run's jobs"
expect_body "(the commit's subject could not be read) (unknown)"

begin "a long log keeps the body under GitHub's limit"
setup
for i in $(seq 1 3000); do
  printf '2026-12-31T14:36:00.0000000Z %s line %d\n' "$(printf 'x%.0s' $(seq 1 200))" "$i"
done > "$work/gh/long"
{ sed -n '1,6p' "$work/gh/log-12"; cat "$work/gh/long"; tail -n 2 "$work/gh/log-12"; } > "$work/gh/log-12.new"
mv "$work/gh/log-12.new" "$work/gh/log-12"
cp "$work/gh/log-12" "$work/gh/log-13"
run MAX_LOG_LINES=100000
expect_status 0
size=$(wc -c < "$work/gh/body")
[ "$size" -lt 60000 ] || fail "the body is $size bytes"
expect_body "line 3000"

begin "a dry run opens no issue"
setup
run DRY_RUN=1
expect_status 0
grep -qF -- "--- DRY RUN: CI failed on main at 0123456: test (pg19), platform (s390x)" "$work/out" \
  || fail "the dry run printed no title"
if grep -q "issue create" "$work/gh/log"; then fail "the dry run opened an issue"; fi

begin "it asks for the jobs of the run's attempt"
setup
run RUN_ATTEMPT=2
grep -q "repos/o/r/actions/runs/7/attempts/2/jobs" "$work/gh/log" || fail "it did not read attempt 2's jobs"
expect_body "(attempt 2, event \`push\`)"

if [ "$failures" -gt 0 ]; then
  echo "$failures check(s) failed" >&2
  exit 1
fi
echo "report-ci-failure.sh: all checks passed"
