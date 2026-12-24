#!/usr/bin/env bash
# Watches PostgreSQL's upstream for what this repository must re-port or re-pin
# (TODO.md item 21; docs/research/verification_and_project.md, section 6). It
# prints a report, and opens or updates one issue per case in this repository.
#
#   scripts/upstream-check.sh            opens and updates issues
#   DRY_RUN=1 scripts/upstream-check.sh  prints the issues instead
#
# The cases:
#   1. A REL_18_* or REL_19_* tag past the pin in pins.tsv.
#   2. A file the port parses (section 6's list, and vendor/postgres/FILES)
#      changed on a branch since the base the port is pinned to:
#      REL_18_STABLE since 18's pin, REL_19_STABLE since 19's pin, and master
#      since its merge base with REL_19_STABLE.
#
# Issues are matched by title, so each case and branch has one open issue,
# which is updated rather than duplicated. When a case no longer holds, its
# open issue gets a closing comment. The GitHub API comes through `gh`, on
# UPSTREAM_REPO (postgres/postgres, the official mirror); issues go to
# GITHUB_REPOSITORY (this repository). It needs issues: write and contents:
# read, and nothing more.
set -euo pipefail

UPSTREAM_REPO=${UPSTREAM_REPO:-postgres/postgres}
ISSUE_REPO=${GITHUB_REPOSITORY:-avinassh/pg_parser}
DRY_RUN=${DRY_RUN:-0}
# The most bytes of commit lines in one issue's body (case 2), well under
# GitHub's limit of 65,536 characters for the whole body.
BODY_BUDGET=${BODY_BUDGET:-60000}
TAG_PREFIX_RE='^REL_1[89]_[0-9]+$'

cd "$(dirname "$0")/.."

# The pins: feature, tag and commit, one per major (pins.tsv).
pin_of() {
  awk -F'\t' -v f="$1" '$1 == f { print $2 "\t" $3 }' pins.tsv
}

# The files the port parses, sorted and without duplicates: section 6's list
# and vendor/postgres/FILES, read from this checkout at run time.
parsed_files() {
  {
    cat <<'EOF'
src/backend/parser/gram.y
src/backend/parser/scan.l
src/backend/parser/parser.c
src/backend/parser/scansup.c
src/include/parser/kwlist.h
src/include/nodes/parsenodes.h
src/include/nodes/primnodes.h
src/include/nodes/value.h
src/backend/nodes/makefuncs.c
src/backend/nodes/outfuncs.c
EOF
    grep '^src/' vendor/postgres/FILES
  } | sort -u
}

report=$(mktemp)
trap 'rm -f "$report"' EXIT

# An issue is a title and a body file. The cases append to `issues`.
issues=$(mktemp)
trap 'rm -f "$report" "$issues"' EXIT

add_issue() {
  # add_issue TITLE BODYFILE: a case that holds.
  {
    printf '%s\t%s\n' "$1" "$2"
  } >> "$issues"
}

# Case 1: release tags past the pin.
for feature in pg18 pg19; do
  read -r tag commit < <(pin_of "$feature")
  major=${feature#pg}
  title="upstream: PostgreSQL $major has a release tag past its pin ($tag)"
  # gh's own failure must fail the run: an empty list here would read as "no
  # tag past the pin" and close the open issue. grep's no-match is not a failure
  # here, so it is allowed to empty the list.
  all_tags=$(gh api --paginate "repos/$UPSTREAM_REPO/tags" --jq '.[].name')
  # A major's tags come in the order REL_N_BETAk, REL_N_RCk, then REL_N_0,
  # REL_N_1 and on, and a pin can be any of them: a new major starts from a
  # beta (AGENT.md, "A new major"). A pin of another shape stops the run.
  pin_suffix=${tag#REL_"${major}"_}
  if ! [[ $pin_suffix =~ ^([0-9]+|BETA[0-9]+|RC[0-9]+)$ ]]; then
    echo "upstream-check: the $feature pin $tag is not a release, beta or RC tag of PostgreSQL $major" >&2
    exit 1
  fi
  tags=$(grep -E "^REL_${major}_([0-9]+|BETA[0-9]+|RC[0-9]+)\$" <<<"$all_tags" \
    | awk -F_ -v p="$pin_suffix" '
        function rank(s) {
          if (s ~ /^BETA/) return 1000000 + substr(s, 5)
          if (s ~ /^RC/) return 2000000 + substr(s, 3)
          return 3000000 + s
        }
        rank($3) > rank(p) { print }' || true)
  if [ -n "$tags" ]; then
    body=$(mktemp)
    {
      echo "The pin in \`pins.tsv\` is \`$tag\` (\`$commit\`). These tags of"
      echo "PostgreSQL $major are past it:"
      echo
      sed 's/^/- `/; s/$/`/' <<<"$tags"
      echo
      echo "Re-pin with \`cargo xtask bump-pin --pg $major <tag>\` and work through"
      echo "its list (AGENT.md, \"A new release of a major\")."
    } > "$body"
    add_issue "$title" "$body"
  fi
  printf 'case 1 %s: %s\n' "$feature" "${tags:-no tag past $tag}" >> "$report"
done

# Case 2: changed files, per branch, since the base.
parsed=$(parsed_files)
branch_case() {
  # branch_case BRANCH BASE_SHA TITLE_BASE: lists the commits on BRANCH since BASE
  # that touch a parsed file. Titles name the base, so a new pin is a new issue.
  local branch=$1 base=$2 base_name=$3
  local since
  since=$(gh api "repos/$UPSTREAM_REPO/commits/$base" --jq '.commit.committer.date')
  local body=$(mktemp) found hits=0
  found=$(mktemp)
  {
    echo "Commits on \`$branch\` since \`$base_name\` (\`${base:0:12}\`, $since) that touch"
    echo "a file the port parses, from section 6 of the research note and"
    echo "\`vendor/postgres/FILES\`, newest first:"
    echo
  } > "$body"
  while read -r file; do
    [ -n "$file" ] || continue
    # A failed call fails the run: a missing answer must not read as "no commits".
    listing=$(gh api --method GET "repos/$UPSTREAM_REPO/commits" \
      -f sha="$branch" -f path="$file" -f since="$since" -f per_page=100)
    line=$(jq -r ".[] | select(.sha != \"$base\") | \"\(.sha[0:12]) \(.commit.committer.date[0:10]) \(.commit.message | split(\"\n\")[0]) (\`$file\`)\"" <<<"$listing")
    if [ -n "$line" ]; then
      hits=$((hits + $(wc -l <<<"$line")))
      sed 's/^/- /' <<<"$line" >> "$found"
    fi
  done <<<"$parsed"
  # GitHub refuses an issue body of more than 65,536 characters, and
  # master's list can pass that within one release cycle, which would fail
  # every run from then on. The lines go newest first, up to a budget in
  # bytes, which bounds the characters too; the issue says how many older
  # lines it leaves out, and where all of them are.
  LC_ALL=C sort -s -t' ' -k3,3r "$found" | LC_ALL=C awk \
    -v budget="$BODY_BUDGET" \
    -v url="https://github.com/$UPSTREAM_REPO/compare/$base...$branch" '
      full || used + length($0) + 1 > budget { full = 1; left++; next }
      { print; used += length($0) + 1 }
      END {
        if (left) {
          printf "\n%d older line(s) are not shown: GitHub limits an issue to\n", left
          printf "65,536 characters. All of the commits: %s\n", url
        }
      }' >> "$body"
  rm -f "$found"
  printf 'case 2 %s since %s: %s commit(s)\n' "$branch" "$base_name" "$hits" >> "$report"
  if [ "$hits" -gt 0 ]; then
    add_issue "upstream: $branch changed the port's files since $base_name" "$body"
  fi
}

read -r tag18 commit18 < <(pin_of pg18)
read -r tag19 commit19 < <(pin_of pg19)
branch_case REL_18_STABLE "$commit18" "$tag18"
branch_case REL_19_STABLE "$commit19" "$tag19"
merge_base=$(gh api "repos/$UPSTREAM_REPO/compare/REL_19_STABLE...master" \
  --jq '.merge_base_commit.sha')
branch_case master "$merge_base" "REL_19_STABLE (merge base $merge_base)"

cat "$report"

# Writes the issues: opens or updates each open case, and closes the open issue
# of any case that no longer holds.
# A failed listing fails the run: without it, an open issue would be opened again.
open_issues=$(gh issue list --repo "$ISSUE_REPO" --state open --limit 500 \
  --json number,title --jq '.[] | "\(.number)\t\(.title)"')
issue_number_of() {
  awk -F'\t' -v t="$1" '$2 == t { print $1; exit }' <<<"$open_issues"
}

while IFS=$'\t' read -r title body; do
  number=$(issue_number_of "$title")
  if [ "$DRY_RUN" = 1 ]; then
    echo "--- DRY RUN: $title"
    cat "$body"
    continue
  fi
  if [ -n "$number" ]; then
    gh issue edit "$number" --repo "$ISSUE_REPO" --body-file "$body" >/dev/null
    echo "updated #$number: $title"
  else
    url=$(gh issue create --repo "$ISSUE_REPO" --title "$title" --body-file "$body")
    echo "opened $url"
  fi
done <"$issues"

# Whether a title is one this script gives its issues. Any other open issue,
# whatever its title, is a person's, and the script never closes it.
is_ours() {
  case "$1" in
    "upstream: PostgreSQL "[0-9]*" has a release tag past its pin (REL_"*")") return 0 ;;
    "upstream: REL_"[0-9]*"_STABLE changed the port's files since "*) return 0 ;;
    "upstream: master changed the port's files since "*) return 0 ;;
  esac
  return 1
}

# Closing an issue whose case no longer holds: a case holds when its title is
# in $issues. The titles of this run's cases are read back from $issues.
while IFS=$'\t' read -r number title; do
  [ -n "$number" ] || continue
  is_ours "$title" || continue
  if ! cut -f1 "$issues" | grep -qxF "$title"; then
    if [ "$DRY_RUN" = 1 ]; then
      echo "--- DRY RUN: would close #$number: $title"
    else
      gh issue close "$number" --repo "$ISSUE_REPO" \
        --comment "No longer holds: this run of the upstream check finds nothing for it."
      echo "closed #$number: $title"
    fi
  fi
done <<<"$open_issues"

if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
  {
    echo '```text'
    cat "$report"
    echo '```'
  } >> "$GITHUB_STEP_SUMMARY"
fi
