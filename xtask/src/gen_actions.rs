//! `gen-actions --pg 18` (milestone **M3**).
//!
//! TODO(M3): read `crates/pg-grammar-tables/generated/<pg>/actions.manifest`
//! and translate each action with a small token-level template matcher
//! (about 15 templates: `$$ = $k`, constants and enums, `list_makeN`,
//! `lappend`, `lcons`, `makeNode` + field assignments, `castNode`,
//! `(Node *)` casts, `ereport` with `parser_errposition`, runtime helper
//! calls). Write the files listed in
//! `crates/pg-parser/src/actions/generated/mod.rs`. Any action without a
//! template must have a hand-written port with the same signature and hash,
//! or the generator fails and lists it.
//!
//! First task of M3: measure coverage (how many of the 2,279 actions the
//! templates handle). Prior art: `spike/bisonrust2/tools/genact.py`, which
//! auto-ported 707 SELECT-related actions.

use std::path::Path;

pub fn run(root: &Path, feature: &str) -> super::CmdResult {
    unimplemented!("M3: gen-actions")
}
