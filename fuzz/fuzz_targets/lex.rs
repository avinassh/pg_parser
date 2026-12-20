//! Lexer robustness: any input (mapped to UTF-8, NUL removed) must produce a
//! token stream or one error, never a panic, and spans must be in bounds and
//! non-decreasing.
//!
//! The first byte picks the settings (`standard_conforming_strings`,
//! `backslash_quote`, `escape_string_warning`); the rest, decoded with
//! `String::from_utf8_lossy` and without NUL bytes (the lexer would stop at
//! the first one), is lexed to the end by the core [`Lexer`] and by the
//! [`Filter`] over it. Equality with PostgreSQL is `pg-difftest lexcheck`'s
//! job; this target only checks what must hold for every input.
//!
//! Dictionary: `fuzz/dict/sql.dict`, the 494 keywords plus the pieces of
//! scan.l's rules that random bytes rarely assemble:
//!
//! ```text
//! cargo +nightly fuzz run lex -- -dict=fuzz/dict/sql.dict
//! ```
#![no_main]

use pg_lexer::{BackslashQuote, Filter, LexConfig, Lexer, Sink, StrSpan, TokenSource, TokenValue};

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let Some((&flags, sql)) = data.split_first() else {
        return;
    };
    let cfg = LexConfig {
        standard_conforming_strings: flags & 1 == 0,
        backslash_quote: match (flags >> 1) & 3 {
            0 => BackslashQuote::SafeEncoding,
            1 => BackslashQuote::Off,
            _ => BackslashQuote::On,
        },
        escape_string_warning: flags & 8 == 0,
    };
    let text = String::from_utf8_lossy(sql).replace('\0', "");
    check(&text, Lexer::new(&text, cfg));
    check(&text, Filter::new(Lexer::new(&text, cfg)));
});

/// Lex `text` to its end or its first error and check every token.
fn check(text: &str, mut tokens: impl TokenSource) {
    let len = u32::try_from(text.len()).expect("fuzz inputs are small");
    let mut buf = Vec::new();
    let mut notices = Vec::new();
    let mut previous_end = 0;
    let mut count = 0;
    loop {
        let mut sink = Sink {
            buf: &mut buf,
            notices: &mut notices,
        };
        let token = match tokens.next_token(&mut sink) {
            Ok(token) => token,
            Err(err) => {
                // Computing the cursor walks the text; it must not panic.
                let _ = err.cursor(text);
                break;
            }
        };
        assert!(
            previous_end <= token.start && token.start <= token.end && token.end <= len,
            "span {}..{} after {previous_end} in {len} bytes",
            token.start,
            token.end
        );
        previous_end = token.end;
        if let TokenValue::Str(span) = token.value {
            let (start, value_len, limit) = match span {
                StrSpan::Source { start, len } => (start, len, text.len()),
                StrSpan::Buffer { start, len } => (start, len, buf.len()),
            };
            assert!(
                start as usize + value_len as usize <= limit,
                "value {span:?} out of bounds"
            );
            let value = span.bytes(text, &buf);
            assert!(
                std::str::from_utf8(value).is_ok(),
                "value {value:x?} is not UTF-8"
            );
        }
        if token.code == 0 {
            assert_eq!(
                (token.start, token.end),
                (len, len),
                "EOF must be at the end"
            );
            break;
        }
        // Every token but EOF consumes input, so the stream is finite.
        count += 1;
        assert!(count <= text.len(), "more tokens than bytes");
    }
    for notice in &notices {
        assert!(notice.position.is_none_or(|p| p <= len), "{notice:?}");
    }
}
