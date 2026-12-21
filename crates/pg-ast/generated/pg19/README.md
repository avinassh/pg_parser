# generated/pg19: output of `cargo xtask gen-ast --pg 19`

The same files as `../pg18/`, made the same way from the headers, gram.y
and makefuncs.c under `vendor/postgres/pg19/` (PostgreSQL 19 at
`REL_19_0`); `../pg18/README.md` describes the inputs, which node types
are kept, and each file. Do not edit them by hand; CI regenerates them and
fails on any difference (`cargo xtask check-fresh`). `src/pg19.rs`
declares them; they are compiled only with the `pg19` feature.

For PostgreSQL 19: 223 node types (216 generated, 7 hand-written in
`src/values.rs`; 18 in `BigNodes`), 62 enums and 55 constants. The same
4 types are kept only because of a field, and the same 49 skipped, as for
PostgreSQL 18. Against PostgreSQL 18's 221 types:

- gone: `ClusterStmt` (`CLUSTER` gives a `RepackStmt`);
- new: `RepackStmt`, `WaitStmt`, `PublicationAllObjSpec`;
- new enums: `AlterDomainType` (`AlterDomainStmt.subtype`, a `char`
  before), `FetchDirectionKeywords`, `PublicationAllObjType`,
  `RepackCommand`;
- new fields: `FuncCall.ignore_nulls`, `IndexElem.location`,
  `JsonIsPredicate.expr_base_type`, `FetchStmt.direction_keyword` and
  `location`, `CheckPointStmt.options`, `OnConflictClause.lock_strength`,
  `OnConflictExpr.lock_strength`, `PublicationTable.except`,
  `CreatePublicationStmt.for_all_sequences`,
  `AlterPublicationStmt.for_all_sequences`,
  `CreateSubscriptionStmt.servername`, `AlterSubscriptionStmt.servername`.
