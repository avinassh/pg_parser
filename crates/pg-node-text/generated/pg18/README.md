# generated/pg18: output of `cargo xtask gen-node-text --pg 18`

`writers.rs`: one writer per generated node type, emitting
`{LABEL :field value ...}` with the field order and `WRITE_*_FIELD` macro
that `gen_node_support.pl` would choose for the same header (outfuncs.c is
itself generated from the headers since PG 16). The generator reads the
same field metadata as `xtask gen-ast` (`pg-ast/generated/pg18/meta.rs`),
including `pg_node_attr` annotations such as `custom_read_write`,
`read_write_ignore` and `no_query_jumble`.

Node types with custom output functions are hand-written in
`src/special.rs` instead: `A_Expr`, `BoolExpr`, `A_Const`, the value nodes
and lists (the raw-tree subset of outfuncs.c's `_out*` functions).

Do not edit generated files; CI regenerates and diffs them.
