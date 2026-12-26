# generated/pg18: output of `cargo xtask gen-ast --pg 18`

Every file in this folder except this README is written by the generator
(`xtask/src/gen_ast.rs`, which reads the headers with `xtask/src/c_header.rs`
the way PostgreSQL's `gen_node_support.pl` reads them). Do not edit those
files by hand; CI regenerates them and fails on any difference
(`cargo xtask check-fresh`).

The files are complete modules: `src/pg18.rs` declares them with
`#[rustfmt::skip] #[path = "../generated/pg18/<file>.rs"]` and holds the two
macros through which `node_enum.rs` implements `NodeKind`.

## Inputs

All under `vendor/postgres/pg18/`:

| Input | What it gives |
|---|---|
| `src/include/nodes/{nodes,primnodes,parsenodes,lockoptions,value}.h` | the node structs with their `pg_node_attr`s, the enums, the `#define` constants |
| `src/backend/parser/gram.y` | the `makeNode(X)` and `make*()` calls that decide which types exist here; the enums and constants the actions use |
| `src/backend/nodes/{makefuncs,value}.c` | the constructors gram.y calls, followed transitively |
| `src/include/utils/{datetime,timestamp}.h`, `src/include/datatype/timestamp.h` | constants gram.y uses (`MONTH`, `INTERVAL_FULL_RANGE`, ...) |

## Which node types

Every type gram.y can construct: each `makeNode(X)` in gram.y and in the
makefuncs.c and value.c functions it calls (transitively), the value nodes
and `List`, and then every type that a kept type's field points to, until
nothing changes. For PostgreSQL 18.7 that is 221 types, 7 of them
hand-written in `src/values.rs`. The generator prints the 4 types kept only
because of a field and the 49 it skipped. Review both lists on every
PostgreSQL upgrade: a node type that gram.y builds through a function in a
file the generator does not scan would be missing.

## Files

| File | Contents | Used by |
|---|---|---|
| `nodes.rs` | one `pub struct` per generated node type (214), fields in C order and mapped as the table in `src/lib.rs` says, documented with the C declaration and comment; `Default` is `makeNode`; a size assertion for every type stored inline | everyone, as `pg_ast::*` |
| `enums.rs` | the 58 C enums that kept fields or gram.y use, `#[repr(i32)]` with C's values and `from_c`; the 52 `#define` constants gram.y uses (`CAS_*`, `FRAMEOPTION_*`, `FKCONSTR_ACTION_*`, `FETCH_ALL`, ...), as `u8` for character literals and `i32` or `i64` otherwise | the actions |
| `node_enum.rs` | `Node` (each type inline, or a `u32` index for the 15 types in `BigNodes`), `NodeTag` (numbered from 0 in `gen_node_support.pl`'s order, with `ALL`), `Node::tag`, and the `inline_nodes!` and `big_nodes!` lists that define `BigNodes` and implement `NodeKind` | `Ast`, the actions |
| `children.rs` | `children_of`, a node's `Node *`, `T *` and `List *` fields in C order; `copy_node`, the node with its children replaced (one step of `copyObject`) | `src/walk.rs` |
| `equal.rs` | `equal_node`, one `_equalX` step per type: scalars and strings compared, children pushed for the iterative driver; locations, `CoercionForm` and `equal_ignore` fields count only for `walk::equal_exact` | `walk::equal`, `walk::equal_exact` |
| `meta.rs` | `NODES`, indexed by `NodeTag`: each type's C name, outfuncs label and kind of writer, and each field in outfuncs order with its C and Rust names, C type, `WRITE_*_FIELD` macro and `equal()` rule; `ENUMS`: each enum's enumerators with their C names and the discriminants the compiled enums have | `pg-node-text` (M3), `tests/enum_values.rs`, tools, tests |
| `view.rs` | `NodeRef<'a>`, one variant per node type holding a `View<'a, T>`, with `NodeRef::new` (an id that names no node gives `None`), `id`, `ast`, `tag` and `From<View>`; and one accessor per field of every generated type, named as pg_query.rs names the field and returning what `src/view.rs` lists for its kind (`Option<NodeRef>`, `Option<View<T>>`, `ListRef`, `Option<&str>`, `i32` for a location, the value or enum otherwise); and `NodeRef::read_fields`, which calls every accessor of one node, the supertype's fields and the hand-written accessors included, and counts what they return in a `FieldsRead` (TODO.md item 8, decision D111) | turso, through `pg_ast::view` (M6); `read_fields`: the `parse` fuzz target and pg-difftest's tests |
