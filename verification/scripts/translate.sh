#!/usr/bin/env bash
# Translate pg-lexer's scanner to Lean: Charon reads the crate as rustc
# compiles it, and Aeneas turns what it read into Lean definitions.
#
#   scripts/translate.sh [--check] [PgLexer] [PgKeywords]
#
# It rewrites {Types,Funs}.lean in the Code folder of each unit named, or of
# PgLexer, the scanner, which takes about 15 seconds. PgKeywords is
# keywords::lookup_entry with the table of all the keywords, which takes
# Aeneas 5 to 10 minutes and 11 GB of memory, so it is a unit of its own.
# With --check nothing is written, and the script fails if a file is not
# what the crate gives.
#
# It runs the release of `charon` and `aeneas` that TOOLCHAIN names, from the
# cache where scripts/setup.sh puts it, or else from the PATH. Another release
# may well write other Lean, so the script refuses one.
#
# Aeneas also writes FunsExternal_Template.lean, the list of functions that
# it has no body for. FunsExternal.lean is the hand-written models of those.
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
crate=$here/../crates/pg-lexer
release=$(awk -F'\t' '$1 == "release" { print $2 }' "$here/TOOLCHAIN")
PATH=${TURSO_PG_PARSER_CACHE:-$HOME/.cache/turso-pg-parser}/aeneas/$release:$PATH
found=$(aeneas -version 2>/dev/null) || found="no aeneas"
[ "$found" = "aeneas $release" ] ||
    { echo "translate.sh: needs aeneas $release (scripts/setup.sh), found: $found" >&2; exit 1; }
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

check=
units=()
for arg in "$@"; do
    case $arg in
    --check) check=1 ;;
    PgLexer | PgKeywords) units+=("$arg") ;;
    *) echo "usage: translate.sh [--check] [PgLexer] [PgKeywords]" >&2; exit 2 ;;
    esac
done
[ ${#units[@]} -gt 0 ] || units=(PgLexer)

# translate UNIT NAMESPACE CHARON_ARGS...
# $recdepth is Lean's maxRecDepth for the unit's files.
translate() {
    local unit=$1 namespace=$2 old new f
    shift 2
    echo "charon: crates/pg-lexer, for $unit"
    (cd "$crate" && charon cargo --preset=aeneas --dest-file="$work/$unit.llbc" "$@") \
        >"$work/charon.log" 2>&1 || { cat "$work/charon.log" >&2; exit 1; }
    echo "aeneas: $unit/Code"
    mkdir -p "$work/out"
    aeneas -backend lean "$work/$unit.llbc" -dest "$work/out" -subdir "/$unit/Code" \
        -namespace "$namespace" -split-files -loops-to-rec -no-progress-bar \
        -max-recdepth "$recdepth" \
        >"$work/aeneas.log" 2>&1 || { cat "$work/aeneas.log" >&2; exit 1; }
    new=$work/out/$unit/Code
    old=$here/$unit/Code
    # Aeneas does not escape a double quote inside a string literal. One literal
    # has them; another would be a syntax error in Funs.lean, not a wrong text.
    sed -i 's/when "standard_conforming_strings" is off/when \\"standard_conforming_strings\\" is off/' \
        "$new/Funs.lean"
    if [ -n "$check" ]; then
        for f in Types.lean Funs.lean FunsExternal_Template.lean; do
            diff -u "$old/$f" "$new/$f" ||
                { echo "$unit/Code/$f is stale: run scripts/translate.sh $unit" >&2; exit 1; }
        done
        echo "$unit/Code is what crates/pg-lexer translates to"
    else
        mkdir -p "$old"
        cp "$new"/*.lean "$old/"
        wc -l "$old"/*.lean
    fi
}

for unit in "${units[@]}"; do
    args=()
    recdepth=2048
    case $unit in
    PgLexer)
        # The entry points; everything they reach comes along.
        for f in lexer::_::new lexer::_::next_token \
            filter::_::new filter::_::with_mode_token filter::_::next_token \
            scan::scan encoding::char_count; do
            args+=(--start-from "crate::$f")
        done
        # Functions that format text. The models name each text by what the
        # function was given, instead of building it.
        for f in scanner_yyerror errposition error_at input_too_long literal_too_long \
            truncation_notice; do
            args+=(--opaque "crate::diag::$f")
        done
        args+=(--opaque crate::encoding::invalid_byte_sequence)
        # PgKeywords has its body.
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
        translate PgLexer pg_lexer "${args[@]}"
        ;;
    PgKeywords)
        args+=(--start-from crate::keywords::lookup_entry)
        for f in core::option::_::{branch,from_residual,map_or}; do
            args+=(--include "$f")
        done
        args+=(--include 'pg_grammar_tables::pg18::tok::_')
        # Lean builds the tables, of up to 989 entries, one entry at a time.
        recdepth=16384
        # A namespace of its own, since both units have the type Keyword.
        translate PgKeywords pg_keywords "${args[@]}"
        ;;
    esac
done
