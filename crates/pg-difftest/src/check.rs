//! `baseline`, `recognizer-check` and `check`.
//!
//! ## Levels (docs/design.md, "Compare trees byte-for-byte")
//!
//! | Level | On | Compared |
//! |---|---|---|
//! | L0 | every input | accept / reject |
//! | L1 | reject | SQLSTATE, message, cursor, then detail and hint |
//! | L2 | accept | `nodeToStringWithLocations` text, byte-equal (`pg-node-text`) |
//! | L3 | accept | `stmt_location` / `stmt_len` per RawStmt |
//!
//! plus NOTICE/WARNING sequences. The strict rule (from pgtk): if the oracle
//! rejects, we must reject with the same tuple.
//!
//! ## Baselines
//!
//! `baselines/pg18/<corpus>.*` stores the oracle's outcome per statement
//! (the L0-L3 tuple and a hash of the node text), so most CI runs need no C
//! build; a nightly job rebuilds the oracle and revalidates.
//!
//! ## Known differences
//!
//! `known-differences.tsv` lists accepted divergences with a reason and an
//! owner. It should stay empty; an entry is a bug with a ticket, not a
//! feature. Entries that no longer reproduce fail the run (so the file
//! cannot rot).

/// `baseline --corpus <file> --out <file>`: oracle outcomes for a corpus.
pub fn baseline(args: &[String]) -> super::CmdResult {
    unimplemented!("M1: baseline")
}

/// `recognizer-check`: milestone M1's gate. First feed the oracle's own
/// tokens (`pg_oracle::lex`, replayed through a `TokenSource`) to
/// `Parser::recognize` and compare with `pg_oracle::recognize`, which
/// isolates the driver and tables; then repeat with our lexer (M2).
pub fn recognizer(args: &[String]) -> super::CmdResult {
    unimplemented!("M1: recognizer-check")
}

/// `check --level L0|L1|L2|L3`: full comparison against a baseline.
pub fn run(args: &[String]) -> super::CmdResult {
    unimplemented!("M3: check")
}
