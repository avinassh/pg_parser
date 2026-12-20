//! Lexer behaviour the golden files cannot hold.
//!
//! The golden files come from a probe linked against libpg_query, which
//! patches the scanner and drops NOTICEs and WARNINGs. The cases below are
//! derived from the vanilla PG 18 source instead (file and line in each
//! test) and are marked **UNVERIFIED** until `pg-oracle` (vanilla PostgreSQL)
//! confirms them: TODO(M2) run each through `pg-oracle`'s lexer entry point,
//! then move it into a golden file and delete it here.
//!
//! All are ignored until the lexer exists (milestone M2).

use pg_lexer::dump::{DumpLevel, dump};
use pg_lexer::{BackslashQuote, LexConfig, Lexer, Severity, Sink, SqlState};

fn lex_all(src: &str, cfg: LexConfig) -> (String, Vec<pg_lexer::Notice>) {
    let mut buf = Vec::new();
    let mut notices = Vec::new();
    let mut lexer = Lexer::new(src, cfg);
    let mut sink = Sink {
        buf: &mut buf,
        notices: &mut notices,
    };
    loop {
        match lexer.next_token(&mut sink) {
            Ok(tok) if tok.code == 0 => break,
            Ok(_) => {}
            Err(e) => panic!("unexpected error {e}"),
        }
    }
    (dump(src, DumpLevel::Core, cfg), notices)
}

/// scan.l L1004-L1008 `{param_junk}`; libpg_query's patch 09 removes the
/// rule, so the probe accepts these. UNVERIFIED.
#[test]
#[ignore = "M2: lexer not implemented"]
fn param_junk_is_an_error_in_vanilla() {
    for (src, near) in [("$1abc", "$1abc"), ("$1_000", "$1_000"), ("$1_", "$1_")] {
        let got = dump(src, DumpLevel::Filtered, LexConfig::default());
        assert_eq!(
            got,
            format!(
                "ERROR 42601 \"trailing junk after parameter at or near \\\"{near}\\\"\" cursor=1"
            ),
            "{src}"
        );
    }
}

/// scansup.c `truncate_identifier` L93-L105: identifiers of NAMEDATALEN
/// (64) bytes or more are clipped to 63 bytes at a character boundary and a
/// NOTICE without position is raised. UNVERIFIED (the probe drops notices).
#[test]
#[ignore = "M2: lexer not implemented"]
fn long_identifier_is_truncated_with_notice() {
    let long = "a".repeat(70);
    let (stream, notices) = lex_all(&long, LexConfig::default());
    assert_eq!(
        stream,
        format!("IDENT@0..70 s=\"{}\" EOF@70..70", "a".repeat(63))
    );
    assert_eq!(notices.len(), 1);
    let n = &notices[0];
    assert_eq!(n.severity, Severity::Notice);
    assert_eq!(n.sqlstate, SqlState::NAME_TOO_LONG);
    assert_eq!(
        n.message,
        format!(
            "identifier \"{long}\" will be truncated to \"{}\"",
            "a".repeat(63)
        )
    );
    assert_eq!(n.position, None);

    // A 2-byte character straddling byte 63 is dropped whole (pg_mbcliplen).
    let straddle = format!("{}é", "a".repeat(62));
    let (stream, _) = lex_all(&straddle, LexConfig::default());
    assert_eq!(
        stream,
        format!("IDENT@0..64 s=\"{}\" EOF@64..64", "a".repeat(62))
    );
}

/// scan.l L1418-L1460: with `standard_conforming_strings = off`, a plain
/// `'...'` is lexed as an escape string and the first escape raises one
/// WARNING 22P06 positioned at the string start. UNVERIFIED.
#[test]
#[ignore = "M2: lexer not implemented"]
fn scs_off_escapes_warn_once() {
    let cfg = LexConfig {
        standard_conforming_strings: false,
        ..LexConfig::default()
    };
    let (stream, notices) = lex_all(r"x 'a\nb\tc'", cfg);
    assert_eq!(
        stream,
        "IDENT@0..1 s=\"x\" SCONST@2..11 s=\"a\\nb\\tc\" EOF@11..11"
    );
    assert_eq!(notices.len(), 1, "warn only once per string");
    let w = &notices[0];
    assert_eq!(w.severity, Severity::Warning);
    assert_eq!(w.sqlstate, SqlState::NONSTANDARD_USE_OF_ESCAPE_CHARACTER);
    assert_eq!(w.message, "nonstandard use of escape in a string literal");
    assert_eq!(
        w.hint.as_deref(),
        Some(r"Use the escape string syntax for escapes, e.g., E'\r\n'.")
    );
    assert_eq!(w.position, Some(2));

    // `\\` and `\'` have their own messages.
    let (_, notices) = lex_all(r"'\\'", cfg);
    assert_eq!(
        notices[0].message,
        r"nonstandard use of \\ in a string literal"
    );
    let (_, notices) = lex_all(r"'\''", cfg);
    assert_eq!(
        notices[0].message,
        r"nonstandard use of \' in a string literal"
    );

    // E'' strings never warn; neither does escape_string_warning = off.
    let (_, notices) = lex_all(r"E'a\nb'", cfg);
    assert!(notices.is_empty());
    let quiet = LexConfig {
        escape_string_warning: false,
        ..cfg
    };
    let (_, notices) = lex_all(r"'a\nb'", quiet);
    assert!(notices.is_empty());
}

/// scan.l L706-L720: `\'` in an escape string is an ERROR when
/// `backslash_quote = off`. With `safe_encoding` (the default) it is allowed
/// because UTF-8 is not a client-only encoding. UNVERIFIED.
#[test]
#[ignore = "M2: lexer not implemented"]
fn backslash_quote_off_rejects_backslash_quote() {
    let cfg = LexConfig {
        backslash_quote: BackslashQuote::Off,
        ..LexConfig::default()
    };
    assert_eq!(
        dump(r"E'a\'b'", DumpLevel::Core, cfg),
        "ERROR 22P06 \"unsafe use of \\\\' in a string literal\" cursor=1 hint=\"Use '' to write quotes in strings. \\\\' is insecure in client-only encodings.\""
    );
    assert_eq!(
        dump(r"E'a\'b'", DumpLevel::Core, LexConfig::default()),
        "SCONST@0..7 s=\"a'b\" EOF@7..7"
    );
}

/// scan.l L545-L572 `{xusstart}`: U&'' needs standard_conforming_strings.
/// UNVERIFIED.
#[test]
#[ignore = "M2: lexer not implemented"]
fn unicode_string_requires_scs() {
    let cfg = LexConfig {
        standard_conforming_strings: false,
        ..LexConfig::default()
    };
    assert_eq!(
        dump("U&'x'", DumpLevel::Core, cfg),
        "ERROR 0A000 \"unsafe use of string constant with Unicode escapes\" cursor=1 detail=\"String constants with Unicode escapes cannot be used when \\\"standard_conforming_strings\\\" is off.\""
    );
}

/// Decision D6: input stops at the first NUL, as `scanner_init` uses strlen.
#[test]
#[ignore = "M2: lexer not implemented"]
fn input_stops_at_nul() {
    assert_eq!(
        dump("a\0b", DumpLevel::Filtered, LexConfig::default()),
        "IDENT@0..1 s=\"a\" EOF@1..1"
    );
}
