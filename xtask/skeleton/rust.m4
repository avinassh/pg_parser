# rust.m4: the Bison skeleton behind `cargo xtask gen-grammar`.  -*- Autoconf -*-
#
# It writes no Rust. It dumps what Bison computed for gram.y (constants,
# tables, symbols and each rule's action text) to a plain-text file, and
# xtask/src/gen_grammar.rs turns that into the files under
# crates/pg-grammar-tables/generated/<pg>/ (decision D23). Formatting, types,
# hashing and every cross-check against Bison's own C output live in Rust,
# where they can be read and tested.
#
# Usage, from the repository root (relative paths, --no-lines; decision D17):
#   bison -Wno-deprecated --no-lines -S xtask/skeleton/rust.m4 \
#     -o <dir>/grammar.dump vendor/postgres/pg18/src/backend/parser/gram.y
#
# Dump format, one directive per line starting with "=== ":
#   === bison <version>
#   === const <NAME> <integer>            Bison's YY* numbers
#   === table <name>                      followed by Bison's comma-separated
#                                         values, indexed like yacc.c's arrays
#   === symbol <kind> <is_token> <code or -> <id or -> <tag>
#   === action <rule>                     followed by the action text exactly
#   === end                               as Bison passes it, then this line
#
# Started from spike/bisonrust2/skel/rust.m4, which emitted Rust directly.

m4_include(b4_skeletonsdir/[c-like.m4])

# gram.y still uses the deprecated %pure-parser and %name-prefix, which set
# these variables. Bison rejects a grammar whose %define variables the
# skeleton never reads, so read them.
b4_percent_define_ifdef([[api.pure]], [])b4_percent_define_ifdef([[api.prefix]], [])
m4_define([b4_dump_pure], b4_percent_define_get([[api.pure]]))
m4_define([b4_dump_prefix], b4_percent_define_get([[api.prefix]]))

# $$, $n, @$ and @n inside action text become typed placeholders:
# «$$:node», «$2:list» (the %type of the symbol, or the explicit $<tag>n),
# «@$», «@1». "@@" is Bison's quadrigraph for "@".
m4_define([b4_lhs_value], [«$$:m4_ifval([$2], [$2], [b4_symbol([$1], [type])])»])
m4_define([b4_rhs_value], [«$[]$2:m4_ifval([$4], [$4], [b4_symbol([$3], [type])])»])
m4_define([b4_lhs_location], [«@@$»])
m4_define([b4_rhs_location], [«@@$2»])

# One rule's action. Bison calls b4_case(RULE, ACTION, COMMENT); with
# --no-lines, ACTION starts with the column padding of gram.y's "{".
m4_define([b4_case],
[[=== action ]$1[
]$2[
=== end
]])

m4_define([b4_dump_symbol],
[[=== symbol ]$1[ ]b4_symbol([$1], [is_token])[ ]dnl
b4_symbol_if([$1], [is_token], [b4_symbol([$1], [code])], [-])[ ]dnl
b4_token_visible_if([$1], [b4_symbol([$1], [id])], [-])[ ]dnl
b4_symbol([$1], [tag])[
]])

m4_define([b4_dump_table],
[[=== table ]$1[
]b4_$1[
]])

b4_output_begin([b4_parser_file_name])
[=== bison ]b4_version_string[
=== const YYFINAL ]b4_final_state_number[
=== const YYLAST ]b4_last[
=== const YYNTOKENS ]b4_tokens_number[
=== const YYNNTS ]b4_nterms_number[
=== const YYNRULES ]b4_rules_number[
=== const YYNSTATES ]b4_states_number[
=== const YYMAXUTOK ]b4_code_max[
=== const YYPACT_NINF ]b4_pact_ninf[
=== const YYTABLE_NINF ]b4_table_ninf[
]b4_dump_table([translate])dnl
b4_dump_table([pact])dnl
b4_dump_table([defact])dnl
b4_dump_table([pgoto])dnl
b4_dump_table([defgoto])dnl
b4_dump_table([table])dnl
b4_dump_table([check])dnl
b4_dump_table([r1])dnl
b4_dump_table([r2])dnl
b4_dump_table([rline])dnl
b4_dump_table([rhs])dnl
b4_dump_table([prhs])dnl
b4_symbol_foreach([b4_dump_symbol])dnl
b4_user_actions[
]b4_output_end
