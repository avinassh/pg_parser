//! SELECT and set operations: `select_no_parens` (gram.y L12843),
//! `select_clause`, `simple_select`, `select_limit`, `opt_select_limit`,
//! `group_clause`, `for_locking_clause`, `with_clause`, `values_clause`.
//!
//! Helpers live in `runtime::epilogue`: `insert_select_options`,
//! `make_set_op`, `make_recursive_view_select`. Verified errors
//! (`tests/golden/pg18/parse.txt`):
//!
//! * `(SELECT 1 ORDER BY 1) ORDER BY 2`: 42601 "multiple ORDER BY clauses
//!   not allowed", cursor 32 (the `2`: `exprLocation` of the second sort
//!   list);
//! * `SELECT 1 FROM t FETCH FIRST 1 ROW WITH TIES`: 42601 "WITH TIES cannot
//!   be specified without ORDER BY clause", cursor 35 (the `WITH`).
//!
//! Every action here is translated. The `SelectLimit` and `GroupClause`
//! structs are grammar-private (`runtime::gram_private`).
//!
//! `tests/parse_oracle.rs` and, on the corpus and the automaton's
//! sentences, `pg-difftest check` compare these statements with the
//! oracle at L0-L3 and in the notices, and find no difference (M3's
//! gate).
