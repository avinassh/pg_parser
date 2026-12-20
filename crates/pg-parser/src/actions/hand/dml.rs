//! INSERT (gram.y L12239, `insert_rest` L12269), UPDATE (L12497), DELETE
//! (L12427), MERGE (L12573), COPY (L3385), RETURNING, ON CONFLICT.
//!
//! TODO(M3): port the untranslated actions for these nonterminals.
//! Watch for `MERGE ... INSERT` inside `BEGIN ATOMIC` (the grammar bug
//! pgtk's psql-faithful splitter uncovered; docs/design.md, "Corpora").
