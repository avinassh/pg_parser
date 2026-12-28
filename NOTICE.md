turso-pg-parser
===============

The code in this repository is under the MIT License (LICENSE). Much of it
comes from PostgreSQL, and those parts are also under the PostgreSQL License
(decision D86 in docs/decisions.md).

PostgreSQL
==========

vendor/postgres/ holds files of PostgreSQL's source tree, unchanged, at the
releases that pins.tsv names. The rest of the code that comes from PostgreSQL
is generated from those files or translated from PostgreSQL's C, and each
translation cites the file and lines it comes from:

* crates/pg-grammar-tables: the tables Bison computes for gram.y, its token
  codes and symbol names, and the C of gram.y's actions.
* crates/pg-lexer: the lexer and the lookahead filter, from scan.l and
  parser.c, with scansup.c, wchar.c, mbutils.c, kwlookup.c and parts of
  elog.c, stringinfo.c and psprintf.c; the keyword table, from kwlist.h; the
  SQLSTATEs, from errcodes.txt; and the error sites, from the C that raises
  them.
* crates/pg-ast: the node types and their comments, from PostgreSQL's node
  headers; list.c's limits; and the comparison and copy of trees, from
  equalfuncs.c and copyfuncs.c.
* crates/pg-parser: gram.y's actions and its epilogue, makefuncs.c,
  nodeFuncs.c, value.c, list.c, and parts of namespace.c, define.c and
  snprintf.c.
* crates/pg-node-text: outfuncs.c, readfuncs.c and read.c.
* crates/pg-deparse: gram.y's precedence declarations and the keyword
  categories of its names' positions, the test of ruleutils.c's
  quote_identifier and the quoting of quote.c's quote_literal.
* crates/pg-psql-split: psql's psqlscan.l, psqlscanslash.l, mainloop.c,
  common.c, command.c, copy.c, variables.c and stringutils.c.
* crates/pg-oracle: C that builds, links and calls PostgreSQL itself, and the
  functions its build copies from PostgreSQL's source.
* xtask: generators that read PostgreSQL's files as PostgreSQL's own scripts
  do (gen_node_support.pl, gen_keywordlist.pl).
* The tests: inputs from PostgreSQL's regression scripts, and expected results
  that PostgreSQL printed.
* spike/: the prototype, which did the same on a smaller scale.

Portions Copyright (c) 1996-2026, PostgreSQL Global Development Group

Portions Copyright (c) 1994, The Regents of the University of California

* License: vendor/postgres/pg18/COPYRIGHT (PostgreSQL License)
* Homepage: https://www.postgresql.org
