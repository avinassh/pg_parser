# Bison 3.8.2's stock yacc.c with gram.y's actions and epilogue removed: the
# automaton alone, for pgo_recognize. build.rs runs
#   bison -d -o gram.c --skeleton=<this file> gram.y
# and compiles the result with -Dbase_yyparse=pgo_noact_yyparse, after which
# it appends base_yyerror, copied from gram.y's epilogue.
#
# The prologue stays: its includes, YYLLOC_DEFAULT and YYMALLOC/YYFREE
# (palloc) shape the parser exactly as in PostgreSQL's gram.c. The helper
# functions it declares are left undefined, hence -Wno-unused-function.
# Removing the actions does not change the automaton; mid-rule actions
# still get their own symbols.
m4_define([b4_user_actions], [])
m4_define([b4_epilogue], [])
m4_include(b4_skeletonsdir/[yacc.c])
