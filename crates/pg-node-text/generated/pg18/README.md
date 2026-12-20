# generated/pg18: output of `cargo xtask gen-node-text --pg 18`

`fields.rs` gives field access by position for the node types that
outfuncs.c writes field by field. It comes from gen-ast's model, that is,
from the node headers vendored in `vendor/postgres/pg18/src/include/nodes`,
read as `gen_node_support.pl` reads them:

- `get(ast, id, i)`: field `i` of a node, where position `i` is
  `pg_ast::NODES[tag].fields[i]`; `None` past the last field, and for the
  types written by hand;
- `make(ast, tag, fields)`: a node built from all its fields in that order,
  as a struct literal, so that a field the model forgets fails to compile.
  Each value is checked against its field: an integer must be in range, an
  enum must be one of the C values, a `T *` field must hold a `T`.

## Table-driven, not one writer per type

outfuncs.c is itself generated: per node type, `WRITE_NODE_TYPE` and then
one `WRITE_*_FIELD` macro per field (gen_node_support.pl L917-L1200).
`pg_ast::NODES` holds the same labels, field names, order and macros, and
gen-ast's test `model_matches_the_oracles_generated_c` checks them against
the `outfuncs.funcs.c` of the oracle's build. So the writer
(`src/write.rs`) and the reader (`src/read.rs`) are written once, as loops
over `NODES[tag].fields`, and the only generated code is what Rust cannot do
from a table: reach a struct field by its position.

The alternative, one generated writer and one reader per type, would repeat
the format 428 times. Here a change to the format is one edit, and a new
node type or field is a regeneration. The cost is a `match` on the tag for
each field written, which does not matter for a test-only writer.

`fields.rs` is about 4,500 lines for 214 types and 1,051 fields. pg-node-text
builds from clean in 1.1 to 1.8 s (dev) and 1.9 to 2.7 s (release) on a
shared 4-CPU machine, once pg-ast is built.

## Written by hand

`List` and the value nodes (`Integer`, `Float`, `Boolean`, `String`,
`BitString`), which `outNode` writes itself, and `A_Const`, whose
`_outA_Const` is custom, are not in `fields.rs`; `src/special.rs` and
`src/write.rs` write them. `A_Expr` and `BoolExpr` have custom output
functions too, but those write the header's fields in header order and
differ only in how they write the enum (`A_Expr`'s kind as a keyword before
`:name`, `BoolExpr`'s boolop as `and`, `or` or `not`). So they are in
`fields.rs`, `src/special.rs` writes that one field, and the generator
checks that their fields are still the ones, in the order, that the port
expects.

The generator also refuses any field the writer could not write: a
`WRITE_*_FIELD` macro it does not know, a `double` (`outDouble`) or a
`uint64`. Raw parse trees have none.

Do not edit `fields.rs`: change `xtask/src/gen_node_text.rs` or its inputs
and run the generator again. `cargo xtask check-fresh` regenerates it into a
temporary directory and compares the bytes.
