//! Pinned soft-error cases: inputs where PostgreSQL's scanner or grammar
//! uses `errsave`/soft errors and must *not* fail. pgtk's first oracle stub
//! got these wrong and rejected 131 regression statements.
//!
//! Only meaningful with the C oracle: `cargo test -p pg-oracle --features oracle`.

#![cfg(feature = "oracle")]

use pg_oracle::{Gucs, ParseVerdict, RawParseMode, parse};

fn accepted(sql: &str) -> bool {
    matches!(
        parse(sql, RawParseMode::Default, Gucs::default()),
        ParseVerdict::Accept { .. }
    )
}

#[test]
fn out_of_range_integers_become_fconst() {
    // process_integer_literal: pg_strtoint32_safe fails softly, FCONST.
    for sql in [
        "SELECT 2147483648",
        "SELECT -2147483649",
        "SELECT 0x100000000",
        "SELECT 1_000_000_000_000",
    ] {
        assert!(accepted(sql), "{sql}");
    }
}

#[test]
fn iconst_only_positions_reject_fconst() {
    // SYSID takes an Iconst: the FCONST from a soft error is a syntax error.
    assert!(!accepted("CREATE ROLE r SYSID 2147483648"));
}
