# Wrapper: stock yacc.c with user actions and prologues removed (recognizer).
m4_define([b4_user_actions], [])
m4_define([b4_pre_prologue], [])
m4_define([b4_post_prologue], [])
m4_define([b4_epilogue], [])
m4_include(b4_skeletonsdir/[yacc.c])
