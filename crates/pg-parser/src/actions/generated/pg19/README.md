# generated/pg19: output of `cargo xtask gen-actions --pg 19`

The same files as `../pg18/`, made the same way from PostgreSQL 19's
`actions.manifest` (`crates/pg-grammar-tables/generated/pg19/`), gram.y
and node model; `../pg18/README.md` describes the inputs and the files. Do
not edit them by hand; CI regenerates them and fails on any difference
(`cargo xtask check-fresh`). `../../mod.rs` declares them only with the
`pg19` feature.

For PostgreSQL 19 at `REL_19_0`: 2,312 actions, 2,306 translated and 6
dispatched to the hand ports in `../../hand/`, the same six as for
PostgreSQL 18 (their C is unchanged, so the ports serve both majors);
none unported. The runtime helpers serve both majors too: where
PostgreSQL 19's C differs (`makeJsonIsPredicate`'s `exprBaseType`,
`makeFuncCall`'s `ignore_nulls`, `exprLocation`'s `IndexElem`, and
`preprocess_pub_all_objtype_list`, which only PostgreSQL 19 has), the
difference sits behind the `pg18` feature in `crates/pg-parser/src/runtime/`
(decision D68), and the translator reads each helper's signature as the
`pg19` build has it.
