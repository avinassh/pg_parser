#!/usr/bin/env bash
# Build the pieces of vanilla PostgreSQL the oracle links, into a cache that
# all checkouts share.
#
#   scripts/build-pg.sh <tag> <commit>
#
# Output: $CACHE/<tag>-<commit>/ with a configured, generated source tree
# (gram.c, gram.h, scan.c, nodetags.h, outfuncs.funcs.c, ... produced by
# PostgreSQL's own Makefiles) that build.rs compiles a subset of.
#
# TODO(M1): implement. Steps, modelled on pgtk-oracle's build-pg.sh:
#   1. Refuse to run unless `bison --version` is exactly 3.8.2 (decision D15)
#      and flex is >= 2.6.4.
#   2. If $CACHE/<tag>-<commit>/.done exists, exit 0.
#   3. Fetch the commit (shallow `git fetch` of github.com/postgres/postgres
#      at <commit>, or a tarball of that commit) into a temp dir; verify the
#      commit id; never use a branch name.
#   4. ./configure --without-icu --without-readline --without-zlib
#      (nothing the parser needs), then `make -C src/backend generated-headers`
#      and `make -C src/backend/parser gram.c scan.c`.
#   5. Move the tree to $CACHE/<tag>-<commit>/ atomically and touch .done.
set -euo pipefail

tag="${1:?usage: build-pg.sh <tag> <commit>}"
commit="${2:?usage: build-pg.sh <tag> <commit>}"
CACHE="${TURSO_PG_PARSER_CACHE:-$HOME/.cache/turso-pg-parser}/postgres"

echo "build-pg.sh: not implemented yet (TODO(M1)); would build $tag ($commit) into $CACHE/$tag-$commit" >&2
exit 1
