#!/usr/bin/env bash
# Opens an issue for a failed run of ci.yml on main (decision D122): a
# push, the weekly schedule or a run by hand. ci.yml's report-main-failure
# job runs it once every other job has ended. The issue names the run and
# its attempt, the commit (its SHA, subject and author), and for each job
# that failed, timed out or was cancelled: a link to the job, the steps that
# failed, the tests that cargo reports as FAILED, the error lines, and the
# end of the failed step's log. A run's failure always gets an issue: when
# the API cannot list the jobs or give a log, the issue says so and links
# the run.
#
#   GH_REPO=owner/repo RUN_ID=123 SHA=<commit> EVENT=push scripts/report-ci-failure.sh
#
# EVENT is the run's event (push, schedule or workflow_dispatch); RUN_ATTEMPT
# defaults to 1. DRY_RUN=1 prints the title and body instead of opening the
# issue. MAX_LOG_LINES (default 60) is how much of each failed step's log it
# keeps. It needs gh, with a token that reads Actions and writes issues, and
# the usual tools. scripts/test-report-ci-failure.sh tests it offline.
set -euo pipefail

: "${GH_REPO:?GH_REPO names the repository, owner/name}"
: "${RUN_ID:?RUN_ID names the failed run}"
: "${SHA:?SHA names the commit of the run}"
EVENT=${EVENT:-push}
RUN_ATTEMPT=${RUN_ATTEMPT:-1}
MAX_LOG_LINES=${MAX_LOG_LINES:-60}
server=${GITHUB_SERVER_URL:-https://github.com}
run_url="$server/$GH_REPO/actions/runs/$RUN_ID"
commit_url="$server/$GH_REPO/commit/$SHA"
short=${SHA:0:7}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# A log line starts with its time, as 2026-12-31T14:35:24.1234567Z.
strip_times() { sed -E 's/^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9:.]+Z ?//' | tr -d '\r'; }
# Three backticks in a log would end the issue's code block.
fence_safe() { sed 's/```/`\xe2\x80\x8b``/g'; }

# Jobs that did not succeed, one per line: id, name, conclusion, URL, failed steps.
jobs_ok=1
if ! gh api --paginate "repos/$GH_REPO/actions/runs/$RUN_ID/attempts/$RUN_ATTEMPT/jobs?per_page=100" \
  --jq '.jobs[]
        | select(.conclusion == "failure" or .conclusion == "timed_out" or .conclusion == "cancelled")
        | [(.id | tostring), .name, .conclusion, .html_url,
           ([.steps[]? | select(.conclusion == "failure" or .conclusion == "timed_out" or .conclusion == "cancelled") | .name] | join("; "))]
        | @tsv' > "$work/jobs" 2> "$work/jobs.err"; then
  jobs_ok=0
  : > "$work/jobs"
fi
count=$(wc -l < "$work/jobs" | tr -d ' ')

subject="(the commit's subject could not be read)"
author="unknown"
if gh api "repos/$GH_REPO/commits/$SHA" \
  --jq '[(.commit.message | split("\n")[0]), .commit.author.name] | @tsv' > "$work/commit" 2>/dev/null \
  && [ -s "$work/commit" ]; then
  IFS=$'\t' read -r subject author < "$work/commit"
fi

case $EVENT in
  schedule) what="CI failed on main in its weekly run" ;;
  workflow_dispatch) what="CI failed on main in a run by hand" ;;
  *) what="CI failed on main" ;;
esac
if [ "$count" -eq 0 ]; then
  names="see the run"
else
  names=$(cut -f2 "$work/jobs" | head -n 3 | paste -sd, - | sed 's/,/, /g')
  if [ "$count" -gt 3 ]; then names="$names and $((count - 3)) more"; fi
fi
title="$what at $short: $names"

# The issue's body holds at most 65,536 characters; the logs share 48,000
# bytes of it.
budget=$((48000 / (count > 0 ? count : 1)))

{
  echo "$what."
  echo
  echo "- **Run:** $run_url (attempt $RUN_ATTEMPT, event \`$EVENT\`)"
  echo "- **Commit:** [\`$short\`]($commit_url) $subject ($author)"
  echo "- **Full SHA:** \`$SHA\`"
  if [ "$jobs_ok" -eq 0 ]; then
    echo "- **Failed jobs:** the API did not list the run's jobs; open the run."
  else
    echo "- **Failed jobs:** $count"
  fi

  while IFS=$'\t' read -r id name conclusion url steps; do
    echo
    echo "### \`$name\` ($conclusion)"
    echo
    echo "- **Job:** $url"
    echo "- **Failed step:** ${steps:-(none recorded)}"

    if gh api "repos/$GH_REPO/actions/jobs/$id/logs" < /dev/null > "$work/log.raw" 2>/dev/null; then
      strip_times < "$work/log.raw" > "$work/log"
    else
      : > "$work/log"
    fi
    if [ ! -s "$work/log" ]; then
      echo "- **Log:** not available from the API; open the job."
      continue
    fi

    # cargo test's `test path ... FAILED` lines, and libtest's summary of them.
    grep -E '^test .+ \.\.\. FAILED$' "$work/log" | sed -E 's/^test //; s/ \.\.\. FAILED$//' | sort -u > "$work/tests" || true
    if [ -s "$work/tests" ]; then
      echo "- **Failed tests:**"
      head -n 30 "$work/tests" | sed 's/^/  - `/; s/$/`/'
      n=$(wc -l < "$work/tests" | tr -d ' ')
      if [ "$n" -gt 30 ]; then echo "  - and $((n - 30)) more"; fi
    fi

    # cargo's and rustc's errors, panics, and the runner's own error lines.
    grep -E "^error(\[E[0-9]+\])?: |^thread '.*' panicked at |^##\[error\]" "$work/log" \
      | sed 's/^##\[error\]//' | awk '!seen[$0]++' | head -n 20 > "$work/errors" || true
    if [ -s "$work/errors" ]; then
      echo
      echo "Errors:"
      echo
      echo '```text'
      fence_safe < "$work/errors"
      echo '```'
    fi

    # The failed step's output: from its `##[group]Run` line to its first
    # `##[error]` line. Without an error line, the end of the log.
    awk '/^##\[group\]Run /{ n = 0 } { buf[++n] = $0 }
         /^##\[error\]/ { for (i = 1; i <= n; i++) print buf[i]; found = 1; exit }
         END { if (!found) exit 1 }' "$work/log" > "$work/step" \
      || tail -n "$MAX_LOG_LINES" "$work/log" > "$work/step"
    tail -n "$MAX_LOG_LINES" "$work/step" > "$work/tail"
    if [ "$(wc -c < "$work/tail")" -gt "$budget" ]; then
      # Cut to the budget, then drop the first line, which the cut may have
      # split, in the middle of a character too.
      tail -c "$budget" "$work/tail" | sed '1d' > "$work/tail.cut"
      mv "$work/tail.cut" "$work/tail"
    fi
    echo
    echo "<details><summary>The end of the failed step's log ($(wc -l < "$work/tail" | tr -d ' ') lines)</summary>"
    echo
    echo '```text'
    fence_safe < "$work/tail"
    echo '```'
    echo
    echo '</details>'
  done < "$work/jobs"

  echo
  echo "---"
  echo
  echo "To run the failed jobs again: \`gh run rerun $RUN_ID --failed\`. Close this issue once the fix is on main (AGENT.md, \"Watching upstream\")."
} > "$work/body"

if [ "${DRY_RUN:-0}" = 1 ]; then
  echo "--- DRY RUN: $title"
  cat "$work/body"
  exit 0
fi
gh issue create --title "$title" --body-file "$work/body"
