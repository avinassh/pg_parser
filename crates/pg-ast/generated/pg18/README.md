# generated/pg18: output of `cargo xtask gen-ast --pg 18`

Every file here is written by the generator from the vendored PostgreSQL
headers (`vendor/postgres/pg18/src/include/nodes/{parsenodes,primnodes,value}.h`
and friends). Do not edit by hand; CI regenerates and diffs them
(`cargo xtask check-fresh`).

Expected contents once milestone M3 starts:

| File | Contents |
|---|---|
| `nodes.rs` | one `pub struct` per node type gram.y can build (about 215), fields mapped per the table in `src/lib.rs`; `#[derive(Clone, Debug, Default, PartialEq)]` where possible |
| `enums.rs` | every C enum used by those structs, `#[repr(i32)]` with the C discriminants, plus `const` bit flags (`CAS_*`, `FRAMEOPTION_*`, ...) used by actions |
| `node_enum.rs` | `pub enum Node { ... }`, `pub enum NodeTag { ... }`, `Node::tag`, and `NodeKind` impls (the same pattern as the hand-written placeholder in `src/pg18.rs`) |
| `children.rs` | `for_each_child`: every `Node*`/`T*` field and every list, in C field order |
| `equal.rs` | structural equality in the spirit of `equalfuncs.c` (iterative, via `walk`) |
| `view.rs` | `NodeRef<'a>` and its accessors (milestone M6) |
| `meta.rs` | per-struct field metadata (C name, Rust name, kind, outfuncs macro) for `pg-node-text` |

The generator also prints the list of node types it skipped because gram.y
never constructs them; review that list on every PostgreSQL upgrade.
