/*
 * Minimal elog/ereport, memory-context and encoding support so the parser
 * subset of the backend links without the rest of PostgreSQL.
 *
 * TODO(M1): start from pgtk-oracle's csrc/pgo_elog_stub.c (710 lines) and fix
 * its blind spots (docs/design.md, "Build the judge the way pgtk does"):
 *  - errsave/ereturn must be FAITHFUL soft errors: pg_strtoint32_safe's
 *    failure turns an out-of-range integer into FCONST. pgtk's first stub
 *    hard-errored and rejected 131 regression statements (SELECT 2147483648).
 *    tests/soft_errors.rs pins the cases.
 *  - capture errdetail, errhint and every NOTICE/WARNING, in order.
 *  - keep the real check_stack_depth() (stack_depth.c) with max_stack_depth
 *    set to the server default of 2048 kB by pgo_init; never a no-op that
 *    differs from the server (decision D22).
 *  - the stub replaces elog.c, which level L1 compares, so its messages are
 *    checked against a real server once per pin (pg-difftest server-check).
 *  - GetDatabaseEncoding() = PG_UTF8 (turso is UTF-8); no fast paths that
 *    behave differently from mbutils.c.
 */
