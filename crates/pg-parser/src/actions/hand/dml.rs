//! INSERT (gram.y L12239, `insert_rest` L12269), UPDATE (L12497), DELETE
//! (L12427), MERGE (L12573), COPY (L3385), RETURNING, ON CONFLICT.
//!
//! Every action here is translated (the generator's `UNPORTED.txt` is
//! empty). `pg-difftest check` compares these statements with the oracle
//! at L0-L3 and in the notices, class by class, and finds no difference
//! (M3's gate).
//! Watch for `MERGE ... INSERT` inside `BEGIN ATOMIC` (the grammar bug
//! pgtk's psql-faithful splitter uncovered; docs/design.md, "Corpora").
