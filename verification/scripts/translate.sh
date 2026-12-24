#!/usr/bin/env bash
# Translate pg-lexer's scanner to Lean: Charon reads the crate as rustc
# compiles it, and Aeneas turns what it read into Lean definitions.
#
#   scripts/translate.sh          rewrite PgLexer/Code/{Types,Funs}.lean
#   scripts/translate.sh --check  fail if they are not what the crate gives
#
# It needs `charon` and `aeneas` on the PATH, at the release that
# TOOLCHAIN names (scripts/setup.sh installs it).
#
# Aeneas also writes *External_Template.lean, the list of functions that
# it has no body for. PgLexer/Code/*External.lean are the hand-written
# models of those; this script fails when the list changes.
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
crate=$here/../crates/pg-lexer
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

args=(--preset=aeneas --dest-file="$work/pg_lexer.llbc")
# The entry points; everything they reach comes along.
for f in lexer::_::new lexer::_::next_token \
    filter::_::new filter::_::with_mode_token filter::_::next_token \
    encoding::char_count; do
    args+=(--start-from "crate::$f")
done
# Functions that format text. The models name each text by what the
# function was given, instead of building it.
for f in scanner_yyerror errposition error_at input_too_long literal_too_long \
    truncation_notice; do
    args+=(--opaque "crate::diag::$f")
done
args+=(--opaque crate::encoding::invalid_byte_sequence)
# The keyword table: 494 entries take Aeneas too long.
args+=(--opaque crate::keywords::lookup_entry)
# Functions of the standard library whose own bodies are translated.
for f in core::num::_::is_ascii_{alphabetic,digit,hexdigit,uppercase} \
    core::num::_::{make_ascii_lowercase,to_ascii_lowercase} \
    core::num::ASCII_CASE_MASK core::slice::ascii::_::make_ascii_lowercase \
    core::option::_::{copied,unwrap_or_default,branch,from_residual} \
    core::str::_::len; do
    args+=(--include "$f")
done
args+=(--include 'pg_grammar_tables::pg18::tok::_')

echo "charon: crates/pg-lexer"
(cd "$crate" && charon cargo "${args[@]}") >"$work/charon.log" 2>&1 ||
    { cat "$work/charon.log" >&2; exit 1; }
echo "aeneas: PgLexer/Code"
mkdir -p "$work/out"
aeneas -backend lean "$work/pg_lexer.llbc" -dest "$work/out" -subdir /PgLexer/Code \
    -split-files -loops-to-rec -no-progress-bar >"$work/aeneas.log" 2>&1 ||
    { cat "$work/aeneas.log" >&2; exit 1; }

new=$work/out/PgLexer/Code
old=$here/PgLexer/Code
# Aeneas does not escape a double quote inside a string literal. One literal
# has them; another would be a syntax error in Funs.lean, not a wrong text.
sed -i 's/when "standard_conforming_strings" is off/when \\"standard_conforming_strings\\" is off/' \
    "$new/Funs.lean"
if [ "${1:-}" = --check ]; then
    for f in Types.lean Funs.lean FunsExternal_Template.lean; do
        diff -u "$old/$f" "$new/$f" || { echo "$f is stale: run scripts/translate.sh" >&2; exit 1; }
    done
    echo "PgLexer/Code is what crates/pg-lexer translates to"
else
    mkdir -p "$old"
    cp "$new"/*.lean "$old/"
    wc -l "$old"/*.lean
fi
