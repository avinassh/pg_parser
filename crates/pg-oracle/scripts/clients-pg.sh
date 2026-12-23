#!/usr/bin/env bash
# Collect the statements that client drivers and ORMs send, by running
# their own test suites against a server whose raw_parser writes down
# each input (TODO.md item 2, decision D100).
#
#   scripts/clients-pg.sh <tag> <commit>
#
# On success the last line on stdout is the collection,
# $CACHE/<tag>-<commit>-clients/collected, where CACHE is
# ${TURSO_PG_PARSER_CACHE:-$HOME/.cache/turso-pg-parser}/postgres. It has
# collect-pg.sh's format, so `pg-difftest check --collected DIR` and
# `server-check --collected DIR` read it (decision D95). Progress goes to
# stderr.
#
#   1. build-pg.sh fetches the pin and builds the oracle's tree, or returns
#      at once if it is built.
#   2. A second tree, <tag>-<commit>-clients, of the same commit, with
#      collect.patch, as collect-pg.sh makes one, but configured for what
#      the suites use: ICU's collations, pgcrypto and uuid-ossp (OpenSSL
#      and libuuid) and XML, with contrib installed for the extensions
#      that they create (hstore, citext, ltree, pg_trgm, btree_gist and
#      others). Nothing else changes, so the inputs' expected results still
#      come from the vanilla oracle (AGENT.md, rules 1 and 3).
#   3. For each suite of clients.tsv, or each that TURSO_PG_PARSER_CLIENTS
#      names (a comma-separated list), in the file's order:
#      - the suite's repository at the commit that clients.tsv pins, which
#        its tag must still name;
#      - a new cluster, and a server of it on 127.0.0.1 whose raw_parser
#        writes each input to collected/raw, with clients/<name> as the
#        default application_name and in PGAPPNAME, so that an input's
#        label says which suite sent it;
#      - the suite's recipe, clients/<name>.sh, in the checkout, for at
#        most an hour: it installs the suite's dependencies at pinned
#        versions, makes the databases that the suite expects and runs it.
#      A test that fails changes only which inputs arrive. A suite whose
#      server parsed nothing is an error: the recipe never reached it.
#   4. `collected/info` says what ran and how each suite ended, and `.done`
#      is written last, with the checksums of this script, the patch, the
#      list and the recipes, and the suites chosen. A run that finds the
#      same `.done` prints the collection at once, before it looks for a
#      tool; one that finds none, or another, deletes it and the
#      collection, and collects again.
#
# A recipe runs with bash, `set -euo pipefail`, in the suite's checkout,
# with the server in PGHOST, PGPORT, PGUSER, PGPASSWORD and PGDATABASE,
# the installation's bin first in PATH and its lib in LD_LIBRARY_PATH (so
# that libpq is the pin's), a directory of the suite's own in
# CLIENTS_WORK, and the number of jobs to run in CLIENTS_JOBS. A line of
# it names the tools it needs (`# needs: python3`), which this script
# checks before it builds anything. Each suite's checkout, dependencies
# and caches of pip, Go, npm and yarn are in a directory of its own,
# suites/<name>, deleted when the suite ends; its output stays, in
# logs/<name>.out, with its server's log. A tree built with the same
# patch and flags is kept when the suites run again.
#
# The suites are other projects' code. They run as the user who runs this
# script, from pinned commits, with their dependencies at pinned versions:
# Python's from wheels, which run no code when installed, Go's checked
# against go.sum and the checksum database, npm's from a lockfile without
# their install scripts, and Ruby's built from source. The server listens
# on 127.0.0.1 with a password made for the run, so that no other user of
# the machine can use it, and on a Unix socket in a directory only this
# user can open.
#
# They need, besides what build-pg.sh needs: Python 3.12 or later with
# venv (psycopg, SQLAlchemy, Django), Go 1.21 or later, which fetches the
# toolchain a module asks for (pgx, GORM), Node.js with npx (node-postgres)
# and Ruby with gem and its headers (Sequel); the headers of ICU, OpenSSL,
# libuuid and libxml2 (on Ubuntu, `sudo apt-get install -y libicu-dev
# libssl-dev uuid-dev libxml2-dev pkg-config ruby-dev`); and the network:
# GitHub, PyPI, the Go module proxy, npm's registry and RubyGems. initdb
# and postgres refuse to run as root, so this script does too. Once
# build-pg.sh has built the oracle's tree, about 25 minutes on 4 CPUs
# (NUM_JOBS jobs, one per CPU by default), 2 of them to build the copy
# and 11 to run psycopg's tests, and at most about 4 GB of disk, most of
# it node-postgres's packages.
set -euo pipefail

tag="${1:?usage: clients-pg.sh <tag> <commit>}"
commit="${2:?usage: clients-pg.sh <tag> <commit>}"
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="${TURSO_PG_PARSER_CACHE:-$HOME/.cache/turso-pg-parser}/postgres"
dest="$root/$tag-$commit-clients"
out="$dest/collected"
flags="--with-icu --with-ssl=openssl --with-uuid=e2fs --with-libxml --without-readline --without-zlib"
limit=3600

log() { echo "clients-pg.sh: $*" >&2; }
die() { log "error: $*"; exit 1; }

[[ "$(id -u)" != 0 ]] ||
	die "initdb and postgres refuse to run as root; run this as another user, with a TURSO_PG_PARSER_CACHE of that user's"

# The suites: name, repository, tag and commit, in clients.tsv's order.
chosen="${TURSO_PG_PARSER_CLIENTS:-}"
names=() repositories=() tags=() commits=()
while IFS=$'\t' read -r name repository suite_tag suite_commit; do
	[[ -n "$name" && "$name" != \#* ]] || continue
	if [[ -n "$chosen" && ",$chosen," != *",$name,"* ]]; then
		continue
	fi
	[[ -f "$here/clients/$name.sh" ]] || die "clients.tsv names $name, but clients/$name.sh does not exist"
	names+=("$name") repositories+=("$repository") tags+=("$suite_tag") commits+=("$suite_commit")
done < "$here/clients.tsv"
[[ ${#names[@]} -gt 0 ]] || die "no suite of clients.tsv is named in TURSO_PG_PARSER_CLIENTS=$chosen"
for name in ${chosen//,/ }; do
	[[ " ${names[*]} " == *" $name "* ]] || die "TURSO_PG_PARSER_CLIENTS names $name, which clients.tsv does not list"
done

recipes="$(for name in "${names[@]}"; do cat "$here/clients/$name.sh"; done | cksum)"
stamp="clients-pg.sh $(cksum < "$here/clients-pg.sh") collect.patch $(cksum < "$here/collect.patch") clients.tsv $(cksum < "$here/clients.tsv") recipes $recipes suites: ${names[*]}"
collected() { [[ "$(cat "$dest/.done" 2> /dev/null)" == "$stamp" ]]; }
if collected; then
	echo "$out"
	exit 0
fi

missing=()
for name in "${names[@]}"; do
	for tool in git $(sed -n 's/^# needs: //p' "$here/clients/$name.sh"); do
		command -v "$tool" > /dev/null || missing+=("$tool ($name)")
	done
done
[[ ${#missing[@]} -eq 0 ]] || die "not installed: ${missing[*]}"
command -v patch > /dev/null || die "'patch' is not installed"

tree="$(bash "$here/build-pg.sh" "$tag" "$commit" | tail -n 1)"
[[ "$tree" == "$root/$tag-$commit" && -e "$tree/.done" ]] ||
	die "build-pg.sh did not leave a built tree at $root/$tag-$commit"

# As in build-pg.sh: these would change PostgreSQL's flags or hand make a
# jobserver. PG* variables would point the suites at another server.
unset PROFILE COPT CUSTOM_COPT CFLAGS CPPFLAGS LDFLAGS LIBS MAKEFLAGS MFLAGS MAKELEVEL
for name in $(compgen -e); do
	[[ "$name" != PG* ]] || unset "$name"
done

# On exit, stop a suite's server if one runs, and drop the lock.
data=""
socket=""
lockdir=""
on_exit() {
	if [[ -n "$data" ]]; then
		"$dest/install/bin/pg_ctl" -D "$data" -m immediate stop > /dev/null 2>&1 || true
	fi
	[[ -z "$socket" ]] || rm -rf "$socket"
	[[ -z "$lockdir" ]] || rm -rf "$lockdir"
}
trap on_exit EXIT

# One collection per pin at a time, as build-pg.sh locks a build.
lock="$root/.lock-$tag-$commit-clients"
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
	lockdir="$lock.d"
fi
if collected; then
	echo "$out"
	exit 0
fi

jobs="${NUM_JOBS:-$(getconf _NPROCESSORS_ONLN 2> /dev/null || echo 2)}"
built="collect.patch $(cksum < "$here/collect.patch") configure: $flags"
# Go's module cache is read-only unless -modcacherw made it.
[[ ! -d "$dest" ]] || chmod -R u+w "$dest"
if [[ "$(cat "$dest/.built" 2> /dev/null)" != "$built" ]]; then
	log "building a collecting copy of PostgreSQL $tag, with contrib, in $dest"
	rm -rf "$dest"
	mkdir -p "$dest"
	git --git-dir="$root/postgres.git" archive --format=tar "$commit" | tar -x -C "$dest"
	cd "$dest"
	patch -p1 --fuzz=0 --batch --quiet < "$here/collect.patch" ||
		die "collect.patch does not apply to $tag's src/backend/parser/parser.c"
	# shellcheck disable=SC2086 # the flags are words
	./configure -q --prefix="$dest/install" $flags \
		BISON="$(command -v bison)" FLEX="$(command -v flex)" > configure.out 2>&1 ||
		{ tail -n 30 configure.out >&2; die "configure failed; see $dest/configure.out"; }
	make -s -j"$jobs" world-bin > make.out 2>&1 ||
		{ tail -n 30 make.out >&2; die "make failed; see $dest/make.out"; }
	make -s install-world-bin > make-install.out 2>&1 ||
		{ tail -n 30 make-install.out >&2; die "make install failed; see $dest/make-install.out"; }
	printf '%s\n' "$built" > "$dest/.built"
fi
rm -rf "$out" "$dest/logs" "$dest/suites" "$dest/.done"

export LANG=C.UTF-8
unset LC_ALL LC_COLLATE LC_CTYPE LC_MESSAGES LC_MONETARY LC_NUMERIC LC_TIME
bin="$dest/install/bin"
mkdir -p "$out/raw" "$dest/logs"
export PATH="$bin:$PATH" LD_LIBRARY_PATH="$dest/install/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export PGHOST=127.0.0.1 PGUSER=postgres PGDATABASE=postgres
PGPASSWORD="$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')"
export PGPASSWORD CLIENTS_JOBS="$jobs"
export PIP_DISABLE_PIP_VERSION_CHECK=1 PIP_NO_INPUT=1 GOFLAGS=-modcacherw
# The socket's path must fit in 107 bytes, which the cache's need not.
socket="$(mktemp -d /tmp/clients-pg.XXXXXX)"
started="$(date -u +%Y-%m-%dT%H:%M:%SZ)"

retry() {
	local attempt
	for attempt in 1 2 3 4 5; do
		"$@" && return 0
		[[ $attempt -lt 5 ]] || return 1
		sleep $((2 ** attempt))
	done
}

# The suite's repository at its commit, which its tag must still name.
fetch() {
	local repository="$1" suite_tag="$2" suite_commit="$3" src="$4" upstream
	upstream="$(retry git ls-remote "$repository" "refs/tags/$suite_tag" "refs/tags/$suite_tag^{}" |
		awk '$2 ~ /\^\{\}$/ { peeled = $1 } $2 !~ /\^\{\}$/ { plain = $1 }
			END { print (peeled != "" ? peeled : plain) }')" || upstream=""
	[[ "$upstream" == "$suite_commit" ]] ||
		die "$repository: tag $suite_tag is ${upstream:-missing}, but clients.tsv says $suite_commit"
	git init -q "$src"
	retry git -C "$src" fetch -q --depth 1 "$repository" "$suite_commit" ||
		die "could not fetch $suite_commit from $repository"
	git -C "$src" -c advice.detachedHead=false checkout -q FETCH_HEAD
	[[ "$(git -C "$src" rev-parse HEAD)" == "$suite_commit" ]] ||
		die "$repository: fetched $(git -C "$src" rev-parse HEAD), not $suite_commit"
}

# A new cluster, and a server of it that collects, on the first free port
# from 54329.
start() {
	local name="$1" run="$2" port
	mkdir -p "$run"
	(umask 077 && printf '%s\n' "$PGPASSWORD" > "$run/password")
	"$bin/initdb" -D "$run/data" -U postgres --pwfile="$run/password" --auth-local=trust \
		--auth-host=scram-sha-256 --encoding=UTF8 --no-sync > "$run/initdb.out" 2>&1 ||
		{ tail -n 30 "$run/initdb.out" >&2; die "initdb failed; see $run/initdb.out"; }
	rm -f "$run/password"
	data="$run/data"
	for port in $(seq 54329 54348); do
		rm -f "$run/server.log"
		if TURSO_PG_PARSER_COLLECT="$out/raw" "$bin/pg_ctl" -D "$data" -l "$run/server.log" -w \
			-o "-c listen_addresses=127.0.0.1 -p $port -k $socket -c fsync=off -c max_connections=300 -c max_prepared_transactions=50 -c application_name=clients/$name" \
			start > "$run/pg_ctl.out" 2>&1; then
			export PGPORT="$port"
			return
		fi
		grep -q "could not bind\|could not create lock file" "$run/server.log" ||
			{ tail -n 30 "$run/server.log" >&2; die "the server did not start; see $run/server.log"; }
	done
	die "no port from 54329 to 54348 is free"
}

stop() {
	"$bin/pg_ctl" -D "$data" -m immediate -w stop > /dev/null 2>&1 || true
	data=""
}

# How the tests ended, from what they print: pytest's last line, unittest's
# count and verdict, go test's packages and failed tests, minitest's and
# mocha's counts, and the recipes' own lines for test files.
summary() {
	awk '
		/^(=+ )?[0-9]+ (passed|failed|errors?|skipped|deselected)[ ,].* in [0-9.]+s/ {
			line = $0; gsub(/^=+ | =+$/, "", line); s[++n] = line
		}
		/^Ran [0-9]+ tests? in / { ran = $0 }
		ran != "" && /^(OK|FAILED)/ { s[++n] = ran ", " $0; ran = "" }
		/^ok[ \t]/ { ok++ }
		/^FAIL\t/ { fail++ }
		/^--- FAIL: / { failed++ }
		/^[0-9]+ runs, [0-9]+ assertions, / { s[++n] = $0 }
		/^ *[0-9]+ passing/ { passing += $1 }
		/^ *[0-9]+ failing/ { failing += $1 }
		/^[0-9]+ test files, [0-9]+ failed$/ { s[++n] = $0 }
		END {
			if (ok + fail) s[++n] = sprintf("go: %d packages ok, %d failed, %d failed tests", ok, fail, failed)
			if (passing + failing) s[++n] = sprintf("mocha: %d passing, %d failing", passing, failing)
			for (i = 1; i <= n; i++) printf "%s%s", (i > 1 ? "; " : ""), s[i]
		}
	' "$1"
}

outcomes=()
for i in "${!names[@]}"; do
	name="${names[$i]}"
	work="$dest/suites/$name"
	log "$name ${tags[$i]} (${commits[$i]})"
	rm -rf "$work"
	mkdir -p "$work"
	export PIP_CACHE_DIR="$work/cache/pip" GOPATH="$work/cache/go" GOCACHE="$work/cache/go-build"
	export npm_config_cache="$work/cache/npm" YARN_CACHE_FOLDER="$work/cache/yarn"
	fetch "${repositories[$i]}" "${tags[$i]}" "${commits[$i]}" "$work/src"
	start "$name" "$work/run"
	before="$(find "$out/raw" -name '*.raw' | wc -l)"
	status=0
	(cd "$work/src" && PGAPPNAME="clients/$name" CLIENTS_WORK="$work" \
		timeout --kill-after=60 "$limit" bash -euo pipefail "$here/clients/$name.sh") \
		> "$dest/logs/$name.out" 2>&1 || status=$?
	stop
	cp "$work/run/server.log" "$dest/logs/$name.server.log"
	processes=$(($(find "$out/raw" -name '*.raw' | wc -l) - before))
	[[ $processes -gt 0 ]] ||
		die "$name: its server parsed nothing; see $dest/logs/$name.out"
	tests="$(summary "$dest/logs/$name.out")"
	outcomes+=("$name: ${tags[$i]} ${commits[$i]:0:12}, exit $status;${tests:+ $tests;} $processes processes")
	log "${outcomes[-1]}"
	chmod -R u+w "$work"
	rm -rf "$work"
done
rm -rf "$socket"
socket=""

tools=()
! command -v python3 > /dev/null || tools+=("python $(python3 -c 'import platform; print(platform.python_version())')")
! command -v go > /dev/null || tools+=("$(GOTOOLCHAIN=local go env GOVERSION)")
! command -v node > /dev/null || tools+=("node $(node --version)")
! command -v ruby > /dev/null || tools+=("ruby $(ruby -e 'print RUBY_VERSION')")
files="$(find "$out/raw" -name '*.raw' | wc -l)"
bytes="$(du -sb "$out/raw" | cut -f 1)"
{
	echo "tag: $tag"
	echo "commit: $commit"
	echo "configure: $flags"
	echo "locale: $LANG"
	echo "tools: ${tools[*]}"
	for outcome in "${outcomes[@]}"; do
		echo "$outcome"
	done
	echo "files: $files"
	echo "bytes: $bytes"
	echo "started: $started"
	echo "finished: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
} > "$out/info"
printf '%s\n' "$stamp" > "$dest/.done"
log "done: $files files, $bytes bytes"
echo "$out"
