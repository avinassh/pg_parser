#!/usr/bin/env bash
# Collect every input that PostgreSQL's own tests give raw_parser
# (TODO.md item 2), with a copy of the oracle's tree that writes each one
# down.
#
#   scripts/collect-pg.sh <tag> <commit>
#
# On success the last line on stdout is the collection,
# $CACHE/<tag>-<commit>-collect/collected, where CACHE is
# ${TURSO_PG_PARSER_CACHE:-$HOME/.cache/turso-pg-parser}/postgres. Give it
# to `pg-difftest check --collected DIR` and `server-check --collected DIR`
# (decision D95). Progress goes to stderr.
#
#   1. build-pg.sh fetches the pin and builds the oracle's tree, or returns
#      at once if it is built.
#   2. A second tree, <tag>-<commit>-collect, of the same commit, with
#      collect.patch applied to src/backend/parser/parser.c: raw_parser
#      first appends its input to a file of the process's own, in the
#      directory that TURSO_PG_PARSER_COLLECT names, with its parse mode,
#      the scanner's settings, the database's encoding, the kind of
#      process and its application_name. Nothing else changes, so every
#      test runs as it runs on vanilla PostgreSQL, and the inputs' expected
#      results still come from the vanilla oracle (AGENT.md, rules 1 and
#      3). The tree is configured as build-pg.sh configures the oracle's,
#      plus TURSO_PG_PARSER_COLLECT_CONFIGURE, for what the machine has:
#      CI sets --with-perl --with-python --enable-tap-tests, which need
#      Perl's and Python's libraries and Perl's IPC::Run.
#   3. `make check-world`, each suite on temporary servers: the
#      regression tests, the isolation tests, and the tests of PL/pgSQL
#      (and of the languages configured), contrib, src/test/modules and
#      ecpg, and with --enable-tap-tests the TAP tests of src/bin,
#      replication, recovery, pg_upgrade and the rest. A test that fails
#      changes only which inputs arrive; collected/info counts the suites
#      and the failures.
#   4. A server of the tree's installation: the regression tests again
#      (`make installcheck`), which leave the database `regression`
#      behind; pg_dump's output for it, restored into a new database; and
#      pg_dumpall's roles and tablespaces, restored over themselves.
#   5. `collected/info` says what ran and how each step ended, and `.done`
#      is written last, with the checksums of this script and the patch
#      and the extra configure flags: a collection without it, or with
#      another, is redone from scratch.
#
# The tests run in the C.UTF-8 locale, so that their databases are UTF8,
# the one encoding the oracle reads. initdb and postgres refuse to run as
# root, so this script does too: as root, run it as another user, with a
# cache of that user's (TURSO_PG_PARSER_CACHE). Once build-pg.sh has built
# the oracle's tree, about 6 minutes on 4 CPUs with CI's flags, 3 without
# the TAP tests (NUM_JOBS jobs, one per CPU by default), and 1.1 GB of
# disk; the collection's records are 85 MB.
set -euo pipefail

tag="${1:?usage: collect-pg.sh <tag> <commit>}"
commit="${2:?usage: collect-pg.sh <tag> <commit>}"
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="${TURSO_PG_PARSER_CACHE:-$HOME/.cache/turso-pg-parser}/postgres"
dest="$root/$tag-$commit-collect"
out="$dest/collected"
extra="${TURSO_PG_PARSER_COLLECT_CONFIGURE:-}"

log() { echo "collect-pg.sh: $*" >&2; }
die() { log "error: $*"; exit 1; }

[[ "$(id -u)" != 0 ]] ||
	die "initdb and postgres refuse to run as root; run this as another user, with a TURSO_PG_PARSER_CACHE of that user's"

stamp="collect-pg.sh $(cksum < "$here/collect-pg.sh") collect.patch $(cksum < "$here/collect.patch") configure: $extra"
collected() { [[ "$(cat "$dest/.done" 2> /dev/null)" == "$stamp" ]]; }
if collected; then
	echo "$out"
	exit 0
fi

tree="$(bash "$here/build-pg.sh" "$tag" "$commit" | tail -n 1)"
[[ "$tree" == "$root/$tag-$commit" && -e "$tree/.done" ]] ||
	die "build-pg.sh did not leave a built tree at $root/$tag-$commit"

# As in build-pg.sh: these would change PostgreSQL's flags or hand make a
# jobserver. PG* variables would point the tests at another server.
unset PROFILE COPT CUSTOM_COPT CFLAGS CPPFLAGS LDFLAGS LIBS MAKEFLAGS MFLAGS MAKELEVEL
for name in $(compgen -e); do
	[[ "$name" != PG* ]] || unset "$name"
done

# On exit, stop the server of step 4 if it runs, and drop the lock.
socket=""
lockdir=""
on_exit() {
	if [[ -n "$socket" ]]; then
		"$dest/install/bin/pg_ctl" -D "$dest/run/data" -m immediate stop > /dev/null 2>&1 || true
		rm -rf "$socket"
	fi
	[[ -z "$lockdir" ]] || rm -rf "$lockdir"
}
trap on_exit EXIT

# One collection per pin at a time, as build-pg.sh locks a build.
lock="$root/.lock-$tag-$commit-collect"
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

command -v patch > /dev/null || die "'patch' is not installed"
log "building a collecting copy of PostgreSQL $tag in $dest"
rm -rf "$dest"
mkdir -p "$dest"
git --git-dir="$root/postgres.git" archive --format=tar "$commit" | tar -x -C "$dest"
cd "$dest"
patch -p1 --fuzz=0 --batch --quiet < "$here/collect.patch" ||
	die "collect.patch does not apply to $tag's src/backend/parser/parser.c"
# shellcheck disable=SC2086 # the extra flags are words
./configure -q --prefix="$dest/install" --without-icu --without-readline --without-zlib \
	BISON="$(command -v bison)" FLEX="$(command -v flex)" $extra > configure.out 2>&1 ||
	{ tail -n 30 configure.out >&2; die "configure failed; see $dest/configure.out"; }
jobs="${NUM_JOBS:-$(getconf _NPROCESSORS_ONLN 2> /dev/null || echo 2)}"
make -s -j"$jobs" world-bin > make.out 2>&1 ||
	{ tail -n 30 make.out >&2; die "make failed; see $dest/make.out"; }
make -s install > make-install.out 2>&1 ||
	{ tail -n 30 make-install.out >&2; die "make install failed; see $dest/make-install.out"; }

export LANG=C.UTF-8
unset LC_ALL LC_COLLATE LC_CTYPE LC_MESSAGES LC_MONETARY LC_NUMERIC LC_TIME
mkdir -p "$out/raw"
export TURSO_PG_PARSER_COLLECT="$out/raw"
started="$(date -u +%Y-%m-%dT%H:%M:%SZ)"

# The steps' outcomes, for collected/info: the exit status, the suites
# that pg_regress summed up ("# All 222 tests passed.", "# 1 of 222 tests
# failed.") and those that prove did ("Files=4, Tests=66, ...", "Result:
# FAIL"). A step that fails is reported, not fatal: it only changes which
# inputs arrive.
outcomes=()
step() {
	local name="$1" status=0
	shift
	log "$name"
	"$@" > "$dest/$name.out" 2>&1 || status=$?
	outcomes+=("$name: exit $status$(awk '
		/^# All [0-9]+ tests passed/ { suites++; tests += $3 }
		/^# [0-9]+ of [0-9]+ tests failed/ { suites++; failed += $2; tests += $4 }
		/^Files=[0-9]+, Tests=[0-9]+,/ { split($0, f, /[=,]/); tap++; scripts += f[2]; taptests += f[4] }
		/^Result: FAIL/ { tapfailed++ }
		END {
			if (suites) printf ", %d suites of %d tests, %d failed", suites, tests, failed
			if (tap) printf "; TAP: %d suites of %d scripts and %d tests, %d failed", tap, scripts, taptests, tapfailed
		}
	' "$dest/$name.out")")
}

# ENCODING=UTF8 also makes UTF8 the databases of the suites that ask for
# no locale (src/test/modules/test_extensions), whose clusters initdb
# would make SQL_ASCII.
step check-world make -k -j"$jobs" check-world ENCODING=UTF8

run="$dest/run"
bin="$dest/install/bin"
rm -rf "$run"
mkdir -p "$run"
"$bin/initdb" -D "$run/data" --auth=trust --encoding=UTF8 --no-sync > "$run/initdb.out" 2>&1 ||
	{ tail -n 30 "$run/initdb.out" >&2; die "initdb failed; see $run/initdb.out"; }
# The socket's path must fit in 107 bytes, which the cache's need not.
socket="$(mktemp -d /tmp/collect-pg.XXXXXX)"
"$bin/pg_ctl" -D "$run/data" -l "$run/server.log" -w \
	-o "-c listen_addresses= -k $socket -p 5432 -c fsync=off" start > "$run/pg_ctl.out" 2>&1 ||
	{ tail -n 30 "$run/server.log" >&2; die "the server did not start; see $run/server.log"; }
export PGHOST="$socket" PGPORT=5432

step installcheck make -C src/test/regress installcheck
step pg_dump "$bin/pg_dump" -f "$run/regression.sql" regression
step restore bash -c '"$1/createdb" restored && "$1/psql" -X -q -f "$2/regression.sql" restored' - "$bin" "$run"
step pg_dumpall "$bin/pg_dumpall" --globals-only -f "$run/globals.sql"
step restore-globals "$bin/psql" -X -q -f "$run/globals.sql" postgres

"$bin/pg_ctl" -D "$run/data" -m fast -w stop > /dev/null
rm -rf "$socket"
socket=""

files="$(find "$out/raw" -name '*.raw' | wc -l)"
bytes="$(du -sb "$out/raw" | cut -f 1)"
[[ "$files" -gt 0 ]] ||
	die "no process wrote an input to $out/raw: is TURSO_PG_PARSER_COLLECT reaching the servers?"
{
	echo "tag: $tag"
	echo "commit: $commit"
	echo "configure: --without-icu --without-readline --without-zlib $extra"
	echo "locale: $LANG"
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
