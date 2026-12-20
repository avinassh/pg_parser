//! `corpus`: build a frozen corpus from psql scripts.
//!
//! TODO(M1): walk the given directories (the regression `sql/` folder of the
//! pinned PostgreSQL, contrib tests, ...), split each file with
//! `pg_psql_split::split`, and write one record per `Submission::Sql`:
//! source file, git blob id of the file, line, statement text. Corpora are
//! frozen by blob id so a changed outcome has exactly one cause (a code
//! change, or a deliberate corpus bump).
//!
//! Tiers, in priority order: regression SQL; contrib (201 files, 1.0 MB);
//! PL/pgSQL; src/test/modules; isolation spec SQL bodies; anonymised turso
//! query logs; the minimised fuzz corpus.

pub fn run(args: &[String]) -> super::CmdResult {
    unimplemented!("M1: corpus")
}
