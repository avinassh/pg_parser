/*
 * Oracle entry points over vanilla PostgreSQL. See oracle.h for the contract.
 *
 * TODO(M1): implement, starting from pgtk-oracle's csrc/oracle.c (about 140
 * lines) and spike/probe/lexdump.c:
 *  - pgo_parse: scanner GUCs from *gucs; MemoryContext + PG_TRY around
 *    raw_parser(sql, mode); on success nodeToStringWithLocations(list) and
 *    the RawStmt spans; on error CopyErrorData. Wrap nodeToString in its own
 *    PG_TRY: deep trees can fail check_stack_depth() there, which is "L2 not
 *    comparable", not a parse error.
 *  - pgo_lex: scanner_init + core_yylex or base_yylex in a loop; after each
 *    call record end = lloc + strlen(scanbuf + lloc).
 *  - pgo_recognize: same tokens into the yacc-noact parser.
 *  - notices: install an emit_log_hook-like capture in the elog stub.
 *  - pgo_init, called once on the Rust side's oracle thread (decision D22):
 *    set_stack_base(), then max_stack_depth = 2048 kB through
 *    SetConfigOption or check/assign_max_stack_depth, as a server's GUC
 *    setup does (stack_depth.c). Every other entry point asserts it ran
 *    on that thread.
 */
#include "oracle.h"
