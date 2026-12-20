#!/usr/bin/env bash
# Install the PostgreSQL that build-pg.sh built, so that pg-difftest
# server-check can run its initdb and postgres (decision D22).
#
#   scripts/install-pg.sh <tag> <commit>
#
# On success the last line on stdout is the installation,
# $CACHE/<tag>-<commit>/install, where CACHE is
# ${TURSO_PG_PARSER_CACHE:-$HOME/.cache/turso-pg-parser}/postgres: the
# prefix build-pg.sh gave configure, so the installation stays inside the
# cache. Progress goes to stderr.
#
#   1. build-pg.sh builds the tree if it is not built yet, and returns at once
#      if it is.
#   2. Under build-pg.sh's lock, `make install` copies the tree's programs,
#      libraries and data files into the prefix. The tree is complete, so make
#      compiles and links nothing, and the objects pg-oracle links stay as they
#      are. The script checks that: it fails if any file of the tree outside
#      the prefix changed. The tree's .done is not touched, so pg-oracle's
#      build script does not run again.
#   3. `install/.done` is written last, with this script's checksum in it. An
#      installation without it is a failed or interrupted one, and one with
#      another checksum was made by another version of this script (CI's cache
#      can keep one); either is redone from scratch.
#
# The machine may be shared: make runs under nice, with NUM_JOBS jobs (2 by
# default).
set -euo pipefail

tag="${1:?usage: install-pg.sh <tag> <commit>}"
commit="${2:?usage: install-pg.sh <tag> <commit>}"
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="${TURSO_PG_PARSER_CACHE:-$HOME/.cache/turso-pg-parser}/postgres"
dest="$root/$tag-$commit"
prefix="$dest/install"

log() { echo "install-pg.sh: $*" >&2; }
die() { log "error: $*"; exit 1; }

stamp="install-pg.sh $(cksum < "$here/install-pg.sh")"
installed() { [[ "$(cat "$prefix/.done" 2> /dev/null)" == "$stamp" ]]; }

if installed; then
	echo "$prefix"
	exit 0
fi

tree="$(bash "$here/build-pg.sh" "$tag" "$commit" | tail -n 1)"
[[ "$tree" == "$dest" && -e "$dest/.done" ]] || die "build-pg.sh did not leave a built tree at $dest"

# As in build-pg.sh: these would change PostgreSQL's flags or hand make a
# jobserver.
unset PROFILE COPT CUSTOM_COPT CFLAGS CPPFLAGS LDFLAGS LIBS MAKEFLAGS MFLAGS MAKELEVEL

# build-pg.sh's lock, taken the same way, so that an installation never
# overlaps a build of the same pin.
lock="$root/.lock-$tag-$commit"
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
	trap 'rm -rf "$lock.d"' EXIT
fi
if installed; then
	echo "$prefix"
	exit 0
fi

configured="$(sed -n 's/^prefix := //p' "$dest/src/Makefile.global")"
[[ "$configured" == "$prefix" ]] ||
	die "the tree was configured with --prefix=$configured, not $prefix"

log "installing PostgreSQL $tag into $prefix (seconds, once per pin)"
rm -rf "$prefix"
cd "$dest"
started="$dest/.install-started"
touch "$started"
jobs="${NUM_JOBS:-2}"
nice -n 10 make -s -j"$jobs" install > make-install.out 2>&1 ||
	{ tail -n 30 make-install.out >&2; die "make install failed; see $dest/make-install.out"; }

# Nothing outside the prefix may have changed but make's log.
changed="$(find . -path ./install -prune -o -type f -newer "$started" \
	! -path ./make-install.out -print)"
rm -f "$started"
[[ -z "$changed" ]] ||
	die "make install changed the built tree, which pg-oracle links:"$'\n'"$changed"

for file in bin/postgres bin/initdb share/postgres.bki share/postgresql.conf.sample; do
	[[ -e "$prefix/$file" ]] || die "make install left no $prefix/$file"
done
printf '%s\n' "$stamp" > "$prefix/.done"
log "done"
echo "$prefix"
