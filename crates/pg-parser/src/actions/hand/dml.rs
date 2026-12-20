//! INSERT (gram.y L12239, `insert_rest` L12269), UPDATE (L12497), DELETE
//! (L12427), MERGE (L12573), COPY (L3385), RETURNING, ON CONFLICT.
//!
//! TODO(M3): every action here is translated (the generator's
//! `UNPORTED.txt` is empty); what is left is equality with the oracle at
//! L2 and L3 for this class (`pg-difftest check`).
//! Watch for `MERGE ... INSERT` inside `BEGIN ATOMIC` (the grammar bug
//! pgtk's psql-faithful splitter uncovered; docs/design.md, "Corpora").
