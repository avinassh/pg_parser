//! Parser robustness: any input must parse or fail with one `PgError`,
//! never panic or overflow the stack (nothing recurses over the input or
//! the tree, decision D21).
//!
//! The first byte picks the scanner settings, as in the `lex` target (bits
//! 0-3), and the `RawParseMode` (bits 4-6, the default mode most often);
//! the rest is decoded with `String::from_utf8_lossy`. NUL bytes stay: the
//! parser stops at the first one, as `raw_parser` does (decision D6).
//!
//! What must hold for every input, beyond not panicking:
//!
//! * an accepted parse has statement spans inside the text and in order
//!   (or at -1, for an empty PL/pgSQL expression), a depth, and a node
//!   text (`pg-node-text`, which walks every node); parsing the same text
//!   again with the recycled buffers gives the same node text;
//! * an error's position, and every notice's, is inside the text, and its
//!   cursor can be computed.
//!
//! Equality with PostgreSQL is the `diff` target's job and
//! `pg-difftest check`'s.
//!
//! ```text
//! cargo +nightly fuzz run parse -- -dict=fuzz/dict/sql.dict
//! ```
#![no_main]

use pg_parser::{BackslashQuote, LexConfig, ParseOptions, Parser, RawParseMode};

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let Some((&flags, sql)) = data.split_first() else {
        return;
    };
    let lex = LexConfig {
        standard_conforming_strings: flags & 1 == 0,
        backslash_quote: match (flags >> 1) & 3 {
            0 => BackslashQuote::SafeEncoding,
            1 => BackslashQuote::Off,
            _ => BackslashQuote::On,
        },
        escape_string_warning: flags & 8 == 0,
    };
    let mode = match (flags >> 4) & 7 {
        3 => RawParseMode::TypeName,
        4 => RawParseMode::PlpgsqlExpr,
        5 => RawParseMode::PlpgsqlAssign1,
        6 => RawParseMode::PlpgsqlAssign2,
        7 => RawParseMode::PlpgsqlAssign3,
        _ => RawParseMode::Default,
    };
    let text = String::from_utf8_lossy(sql);
    // What the parser reads: the text up to the first NUL.
    let len = text.find('\0').unwrap_or(text.len());
    let opts = ParseOptions { mode, lex };
    let mut parser = Parser::new();
    match parser.parse(&text, &opts) {
        Ok(out) => {
            let mut previous = 0;
            for (location, stmt_len) in out.stmt_spans() {
                // An empty PL/pgSQL expression has no location: makeRawStmt
                // gets @2 of an empty rule, -1 (gram.y L924-L928).
                if location == -1 && stmt_len == 0 {
                    continue;
                }
                let (start, n) = (location as usize, stmt_len as usize);
                assert!(
                    location >= 0 && stmt_len >= 0 && previous <= start && start + n <= len,
                    "span {location}:{stmt_len} after {previous} in {len} bytes"
                );
                previous = start;
            }
            for notice in &out.notices {
                assert!(
                    notice.position.is_none_or(|p| p as usize <= len),
                    "{notice:?}"
                );
                let _ = notice.cursor(&text);
            }
            let _ = out.max_depth();
            let printed = pg_node_text::list_to_string(&out.ast, out.stmts);
            parser.recycle(out);
            let again = parser
                .parse(&text, &opts)
                .expect("the same text, accepted a second time");
            assert_eq!(
                pg_node_text::list_to_string(&again.ast, again.stmts),
                printed,
                "a recycled arena changed the tree"
            );
        }
        Err(failure) => {
            let error = &failure.error;
            assert!(
                error.position.is_none_or(|p| p as usize <= len),
                "{error:?}"
            );
            let _ = error.cursor(&text);
            for notice in &failure.notices {
                assert!(
                    notice.position.is_none_or(|p| p as usize <= len),
                    "{notice:?}"
                );
            }
        }
    }
});
