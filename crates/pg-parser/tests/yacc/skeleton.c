# Bison 3.8.2's stock yacc.c with gram.y's actions and C prologues removed,
# plus one hook: every reduction calls harness_reduce(rule, location) before
# the stacks are popped, with the location YYLLOC_DEFAULT computed (@$).
# The case range is a GNU C extension (gcc and clang).
m4_define([b4_user_actions], [[      case 1 ... YYNRULES: harness_reduce (yyn, yyloc); break;
]])
m4_define([b4_pre_prologue], [])
m4_define([b4_post_prologue], [])
m4_define([b4_epilogue], [])
m4_include(b4_skeletonsdir/[yacc.c])
