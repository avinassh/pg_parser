//! Errors, warnings and notices come from PostgreSQL's own elog.c (decision
//! D27): the fields a client receives, in the order a server sends them.
//!
//! `cargo test -p pg-oracle --features oracle`

#![cfg(feature = "oracle")]

use pg_oracle::{
    Gucs, Message, MessageBytes, ParseVerdict, RawParseMode, parse, parse_error_bytes, recognize,
};

mod common;
use common::{gram_y, mbutils_c, scan_l};

fn parse_default(sql: &str) -> ParseVerdict {
    parse(sql, RawParseMode::Default, Gucs::default())
}

/// A 70-byte identifier: scansup.c L92-L105 (`truncate_identifier`) cuts it
/// to `NAMEDATALEN - 1` = 63 bytes with a NOTICE.
fn long_ident() -> String {
    "a".repeat(70)
}

fn truncated() -> Message {
    Message {
        severity: "NOTICE",
        sqlstate: "42622".into(),
        message: format!(
            "identifier \"{}\" will be truncated to \"{}\"",
            "a".repeat(70),
            "a".repeat(63)
        ),
        detail: None,
        hint: None,
        cursor: 0,
        // truncate_identifier's ereport.
        filename: "scansup.c".into(),
        lineno: 99,
    }
}

/// gram.y L3753-L3766 (OptTemp) and L13165-L13180 (OptTempTableName):
/// `lineno` is the `ereport` of the rule's GLOBAL TEMP branch.
fn global_deprecated(lineno: i32, cursor: i32) -> Message {
    Message {
        severity: "WARNING",
        sqlstate: "01000".into(),
        message: "GLOBAL is deprecated in temporary table creation".into(),
        detail: None,
        hint: None,
        cursor,
        filename: "gram.y".into(),
        lineno,
    }
}

#[test]
fn notices_are_kept_in_the_order_they_were_raised() {
    // OptTemp's action warns before TABLE is shifted, and the identifier
    // after TABLE is lexed later.
    let sql = format!("CREATE GLOBAL TEMP TABLE {} (a int)", long_ident());
    let ParseVerdict::Accept { notices, .. } = parse_default(&sql) else {
        panic!("rejected");
    };
    assert_eq!(notices, [global_deprecated(gram_y::L3762, 8), truncated()]);
}

#[test]
fn the_filter_lexes_ahead_before_the_parser_reduces() {
    // AGENT.md open question 2. OptTempTableName is reduced with the token
    // after `t` as lookahead. FROM needs no lookahead of its own, so the
    // identifier after it is lexed only once FROM has been shifted.
    let sql = format!("SELECT 1 INTO GLOBAL TEMP TABLE t FROM {}", long_ident());
    let ParseVerdict::Accept { notices, .. } = parse_default(&sql) else {
        panic!("rejected");
    };
    assert_eq!(
        notices,
        [global_deprecated(gram_y::L13175, 15), truncated()]
    );

    // WITH makes base_yylex read one more token before it returns
    // (parser.c L149-L151, L181-L184), so the NOTICE for that token comes
    // first. Then the default reductions on WITH run the action, and WITH
    // is a syntax error.
    let sql = format!("SELECT 1 INTO GLOBAL TEMP TABLE t WITH {}", long_ident());
    assert_eq!(
        parse_default(&sql),
        ParseVerdict::Reject {
            error: Message {
                severity: "ERROR",
                sqlstate: "42601".into(),
                message: "syntax error at or near \"WITH\"".into(),
                detail: None,
                hint: None,
                cursor: 35,
                // scanner_yyerror's "at or near" ereport.
                filename: "scan.l".into(),
                lineno: scan_l::L1236,
            },
            notices: vec![truncated(), global_deprecated(gram_y::L13175, 15)],
        }
    );
}

#[test]
fn recognize_skips_errors_raised_by_actions() {
    // insertSelectOptions raises this from an action (gram.y L19039-L19044);
    // the automaton alone accepts.
    let sql = "(SELECT 1 ORDER BY 1) ORDER BY 2";
    assert_eq!(recognize(sql, Gucs::default()), Ok(()));
    let ParseVerdict::Reject { error, .. } = parse_default(sql) else {
        panic!("accepted");
    };
    assert_eq!(error.message, "multiple ORDER BY clauses not allowed");
    assert_eq!(error.cursor, 32);
    // elog.c records the `ereport(` line of a call that spans lines.
    assert_eq!(
        (error.filename.as_str(), error.lineno),
        ("gram.y", gram_y::L19041)
    );

    // A syntax error is an error for both.
    let sql = "CREATE ROLE r SYSID 2147483648";
    let error = recognize(sql, Gucs::default()).expect_err("rejected");
    assert_eq!(error.message, "syntax error at or near \"2147483648\"");
    assert_eq!(
        parse_default(sql),
        ParseVerdict::Reject {
            error: *error,
            notices: vec![]
        }
    );
}

#[test]
fn an_error_position_inside_a_multibyte_character_raises_22021() {
    // AGENT.md open question 4. `str_udeescape` reports "invalid Unicode
    // escape" at byte 13, the second byte of é, through an error context
    // callback (parser.c L409-L410, scan.l L1160-L1167). Converting that
    // position to a character count (scan.l L1148) raises "invalid byte
    // sequence" while the first error is being finished
    // (mbutils.c L1106-L1113). elog.c treats it as an error during error
    // processing, drops the first error (elog.c L423-L443 at the pin) and
    // reports the second, which has no position.
    let sql = "SELECT U&'''é\\z'";
    assert_eq!(
        parse_default(sql),
        ParseVerdict::Reject {
            error: Message {
                severity: "ERROR",
                sqlstate: "22021".into(),
                message: "invalid byte sequence for encoding \"UTF8\": 0xc3".into(),
                detail: None,
                hint: None,
                cursor: 0,
                // report_invalid_encoding_int's ereport.
                filename: "mbutils.c".into(),
                lineno: mbutils_c::L1849,
            },
            notices: vec![],
        }
    );
}

#[test]
fn an_at_or_near_text_can_end_inside_a_character() {
    // After the first half of a surrogate pair, `<xeu>.` matches one byte
    // (scan.l L690-L696), and scanner_yyerror quotes the input from the
    // error's location to the end of that match (L1222-L1240). Before a
    // character of two, three or four bytes, that is its lead byte alone,
    // so the message is not UTF-8. `Message` decodes the byte as U+FFFD,
    // as `String::from_utf8_lossy` does, and so does `pg_lexer::PgError`.
    for (c, lead) in [("é", 0xc3), ("€", 0xe2), ("😀", 0xf0)] {
        let sql = format!(r"SELECT E'\ud83d{c}'");
        let mut message = b"invalid Unicode surrogate pair at or near \"".to_vec();
        message.extend([lead, b'"']);
        assert_eq!(
            parse_error_bytes(&sql, RawParseMode::Default, Gucs::default()),
            Some(MessageBytes {
                message,
                detail: None,
                hint: None
            }),
            "{sql}"
        );
        assert_eq!(
            parse_default(&sql),
            ParseVerdict::Reject {
                error: Message {
                    severity: "ERROR",
                    sqlstate: "42601".into(),
                    message: "invalid Unicode surrogate pair at or near \"\u{fffd}\"".into(),
                    detail: None,
                    hint: None,
                    cursor: 16,
                    filename: "scan.l".into(),
                    lineno: scan_l::L1236,
                },
                notices: vec![],
            },
            "{sql}"
        );
    }
    assert_eq!(
        parse_error_bytes("SELECT 1", RawParseMode::Default, Gucs::default()),
        None
    );
}
