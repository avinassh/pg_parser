#!/usr/bin/env bash
# Fetch the sources of SQL from outside PostgreSQL that
# crates/pg-difftest/corpus/external.tsv lists, each at its pinned commit,
# into a cache that all checkouts of this repository share (TODO.md item 4,
# decision D119).
#
#   scripts/fetch-external.sh [NAME...]
#
# With no NAME, every source of the list. For each, the last line it prints
# on stdout is the source's tree, $CACHE/<name>-<commit>, where CACHE is
# ${TURSO_PG_PARSER_CACHE:-$HOME/.cache/turso-pg-parser}/external.
# `pg-difftest corpus --set ext-NAME` runs it when the tree is missing.
# Progress goes to stderr.
#
# A source is fetched as crates/pg-oracle/scripts/build-pg.sh fetches
# PostgreSQL:
#   1. By its commit id, never by a branch name: a shallow fetch into a bare
#      repository in the cache, $CACHE/<name>.git, and git verifies the id.
#      Where the list names a tag, the tag must point at the same commit
#      upstream.
#   2. The commit's files are written to $CACHE/<name>-<commit> with `git
#      archive`, and `.done` last. A tree without it was interrupted and is
#      written again.

set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
list="$here/../corpus/external.tsv"
root="${TURSO_PG_PARSER_CACHE:-$HOME/.cache/turso-pg-parser}/external"

log() { echo "fetch-external.sh: $*" >&2; }
die() { log "error: $*"; exit 1; }

for tool in git tar; do
	command -v "$tool" > /dev/null || die "'$tool' is not installed (see AGENT.md, Environment)"
done

# A network call, up to five times, with a pause after each failure.
retry() {
	local attempt
	for attempt in 1 2 3 4 5; do
		if "$@"; then
			return 0
		fi
		[[ $attempt -lt 5 ]] || return 1
		sleep $((2 ** attempt))
	done
}

# The sources: name, repository, tag and commit, in the list's order.
names=() repositories=() tags=() commits=()
while IFS=$'\t' read -r kind name repository tag commit _; do
	[[ "$kind" == source ]] || continue
	[[ "$name" =~ ^[a-z0-9_-]+$ ]] || die "$list: bad source name '$name'"
	[[ "$commit" =~ ^[0-9a-f]{40}$ ]] ||
		die "$list: $name: the commit must be a full 40-character id, got '$commit'"
	names+=("$name") repositories+=("$repository") tags+=("$tag") commits+=("$commit")
done < "$list"
[[ ${#names[@]} -gt 0 ]] || die "$list lists no source"

chosen=("$@")
if [[ ${#chosen[@]} -eq 0 ]]; then
	chosen=("${names[@]}")
fi

mkdir -p "$root"

fetch() {
	local name="$1" repository="$2" tag="$3" commit="$4"
	local dest="$root/$name-$commit" git_dir="$root/$name.git" upstream lock
	if [[ -e "$dest/.done" ]]; then
		echo "$dest"
		return
	fi
	# One fetch per source at a time; another of the same cache waits here.
	# flock(1) is util-linux; elsewhere a lock directory that names its
	# owner, so a lock left by a killed fetch can be taken over.
	lock="$root/.lock-$name"
	if command -v flock > /dev/null; then
		exec 9> "$lock"
		flock 9
	else
		until mkdir "$lock.d" 2> /dev/null; do
			owner="$(cat "$lock.d/pid" 2> /dev/null || true)"
			if [[ -n "$owner" ]] && ! kill -0 "$owner" 2> /dev/null; then
				rm -rf "$lock.d"
				continue
			fi
			sleep 2
		done
		echo $$ > "$lock.d/pid"
	fi
	if [[ ! -e "$dest/.done" ]]; then
		[[ -d "$git_dir" ]] || git init -q --bare "$git_dir"
		if ! git --git-dir="$git_dir" cat-file -e "$commit^{commit}" 2> /dev/null; then
			if [[ "$tag" != - ]]; then
				log "fetching $name $tag ($commit) from $repository"
			else
				log "fetching $name $commit from $repository"
			fi
			retry git --git-dir="$git_dir" fetch -q --depth 1 "$repository" "$commit" ||
				die "$name: could not fetch $commit from $repository"
		fi
		# Checked whenever the tree is written, so that a run after a
		# failed check does not pass on the commit the failed run fetched.
		if [[ "$tag" != - ]]; then
			# Peel an annotated tag.
			upstream="$(retry git ls-remote "$repository" "refs/tags/$tag" "refs/tags/$tag^{}" |
				awk '$2 ~ /\^\{\}$/ { peeled = $1 } $2 !~ /\^\{\}$/ { plain = $1 }
					END { print (peeled != "" ? peeled : plain) }')"
			[[ "$upstream" == "$commit" ]] ||
				die "$name: tag $tag is ${upstream:-missing} upstream, but $list says $commit"
		fi
		[[ "$(git --git-dir="$git_dir" rev-parse "$commit^{commit}")" == "$commit" ]] ||
			die "$name: the fetched object is not $commit"
		rm -rf "$dest"
		mkdir -p "$dest"
		git --git-dir="$git_dir" archive --format=tar "$commit" | tar -x -C "$dest"
		touch "$dest/.done"
		log "$name: $dest"
	fi
	if command -v flock > /dev/null; then
		exec 9>&-
	else
		rm -rf "$lock.d"
	fi
	echo "$dest"
}

for name in "${chosen[@]}"; do
	found=
	for i in "${!names[@]}"; do
		if [[ "${names[$i]}" == "$name" ]]; then
			fetch "$name" "${repositories[$i]}" "${tags[$i]}" "${commits[$i]}"
			found=1
		fi
	done
	[[ -n "$found" ]] || die "$list lists no source named '$name'"
done
