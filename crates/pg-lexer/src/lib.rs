//! # pg-lexer
//!
//! An exact port of PostgreSQL's scanner to safe Rust:
//!
//! * [`Lexer`] is `core_yylex` from `src/backend/parser/scan.l` plus the
//!   helpers it calls from `scansup.c`, `kwlookup.c` and `mbutils.c`;
//! * [`Filter`] is `base_yylex` from `src/backend/parser/parser.c`: the
//!   one-token lookahead that turns `NOT` into `NOT_LA` and so on, and that
//!   merges `U&'...' UESCAPE '!'`;
//! * [`scan()`] runs [`Lexer`] to the end of an input and lists its
//!   tokens, as libpg_query's `pg_query_scan` does for turso's code that
//!   reads tokens (decision D61).
//!
//! The grammar consumes the [`Filter`]'s output. Both stages are public
//! because each has its own oracle entry point (`core_yylex` and `base_yylex`
//! in `pg-oracle`), which localises a divergence to one stage.
//!
//! Milestone: **M2** (`docs/design.md`, "The lexer and filter"). Read
//! `docs/research/lexer_and_filter.md` before changing anything here; it lists
//! every scan.l rule and quirk with line references, and the golden files in
//! `tests/golden/` hold verified outputs.
//!
//! ## Status
//!
//! | Part | Milestone | State |
//! |---|---|---|
//! | [`Lexer`] (`core_yylex`): every INITIAL rule and start condition of scan.l | M2 | done; golden files, `pg-difftest lexcheck` |
//! | [`Filter`] (`base_yylex`): `_LA` rewrites, `UESCAPE`, mode tokens | M2 | done; golden files, `pg-difftest lexcheck` |
//! | [`keywords`]: `ScanKeywordLookup` over the table `gen-keywords` generates (PostgreSQL's perfect hash) | M2 | done; tested against kwlist.h and kwlist_d.h |
//! | Helpers: character classes, identifier folding and truncation, `pg_strtoint32_safe`, `str_udeescape` | M2 | done, unit-tested |
//! | Golden-file format, with NOTICEs and settings: `dump::{dump, write_token, write_error, write_notice, write_message, token_name, write_quoted, read_quoted, read_golden, read_input, read_input_in_major, write_input}` | M2 | done, tested against the golden files |
//! | [`LexConfig`] defaults | M2 | done |
//! | [`scan()`], [`Scan`], [`ScanFailure`], [`Token::keyword`], [`Token::keyword_category`]: a whole input's tokens with their text and keyword category, for turso's `scan` sites (libpg_query's `pg_query_scan`) | M6 | done, unit-tested; pg-parser's `tests/turso_scan.rs` ports turso's ten sites and, with the `oracle` feature, compares each scan with `core_yylex` |
//! | Diagnostics ([`diag`]): [`PgError::cursor`], `errposition`, `scanner_yyerror`, `error_at`, `input_too_long` (decision D25; the longest input and one byte more in a test run by hand), `memory_context_size_failure` (mcxt.c's error for a request over `MaxAllocSize`, which lists reach too; decision D79) | M2, M4 | done, unit-tested |
//! | The literal limit: a value of 2^29 bytes fails as `literalbuf`'s growth does ([`MAX_LITERAL_LEN`], `diag::literal_too_long`) | M4 | done, unit-tested; the oracle's thresholds checked by hand (too big for the suite), and a dollar-quoted body at the limit and one byte past it in a test run by hand |
//! | A message too long for elog.c to build: the error of psprintf.c or stringinfo.c in its place, from an input within about 100 bytes of [`MAX_INPUT_LEN`] ([`MAX_MESSAGE_LEN`], `diag::evaluate_message`; decision D80) | M4 | done, unit-tested; the oracle's thresholds checked by hand for scan.l's "at or near" text, scansup.c's NOTICE and gram.y's "improper qualified name" (too big for the suite) |
//! | Encoding ([`encoding`]): `utf8_mblen`, `char_count`, `invalid_byte_sequence`, `verify_literal`, `mbcliplen`, `is_valid_codepoint`, `push_utf8` | M2 | done, unit-tested |
//! | [`diag::errcodes`]: every SQLSTATE of errcodes.txt, as `ERRCODE_*` constants that `cargo xtask gen-errors` generates | M4 | done; equal to the `errcodes.h` of the oracle's build |
//! | [`site`]: the error sites of gram.y, scan.l, parser.c and the helpers whose errors the port raises, as constants `cargo xtask gen-errors` generates; every [`PgError`] and [`Notice`] carries its [`Site`] | M4 | done; `pg-difftest coverage` compares each site hit with the oracle's |
//! | Speed against flex: [`Lexer`] vs `core_yylex`, [`Filter`] vs `base_yylex`, the [`Token`] layout | M5 | measured by `pg-difftest bench` in one process: over the regression corpus the lexer takes 0.62-0.68 of `core_yylex`'s time and the filter 0.66-0.71 of `base_yylex`'s; the filter's fast path is inlined ([`Filter::next_token`]) |
//! | Golden files in `tests/golden/` | M1 | done: every line is the oracle's (`pg-difftest golden`) |
//!
//! ## Exactness contract
//!
//! For every input and [`LexConfig`], the token stream must equal PostgreSQL's
//! (vanilla, at the pin in `/pins.tsv`) in:
//!
//! 1. token code (`gram.h` numbering, see [`pg_grammar_tables::TokenCode`]);
//! 2. value: `ival`, string bytes, or canonical keyword spelling;
//! 3. `start` (`yylloc`, a byte offset) and `end` (see "Spans");
//! 4. the first error: SQLSTATE, message text byte for byte, detail, hint and
//!    cursor; raised when PostgreSQL raises it (see "Error timing");
//! 5. NOTICE and WARNING messages, in lex order.
//!
//! ## Spans
//!
//! `Token::end` is where flex holds its temporary NUL when the token is handed
//! to the grammar: `lloc + strlen(scanbuf + lloc)` right after the call. It is
//! the end of the final match after any `yyless`, which is what "at or near"
//! error text shows. Special cases (all verified in `tests/golden/`):
//! a continued string literal ends at its last closing quote
//! (`'a' -- c⏎ 'b'` is `SCONST@0..13`); a `U&` literal merged with
//! `UESCAPE 'c'` ends at the end of the escape string; end of input is
//! `EOF@n..n` where `n` is the input length.
//!
//! ## Error timing
//!
//! The lexer may run ahead of the parser (PostgreSQL's scanner never depends on
//! parser state), but an error must surface exactly when PostgreSQL would
//! raise it: when the parser *fetches* the offending token, or, for the filter,
//! when it peeks after `NOT`, `WITH`, `NULLS_P`, `FORMAT`, `WITHOUT`, `UIDENT`
//! or `USCONST` (`not 'abc` reports cursor 5, at the peeked token). The
//! simplest correct design is to lex on demand, which is what the API below
//! does.
//!
//! ## Encoding
//!
//! Server and client encoding are both UTF-8 (turso is UTF-8). Input is a
//! `&str`; PostgreSQL stops at the first NUL byte, and so do we (decision D6
//! in `docs/decisions.md`). Error cursors are 1-based *character* counts.
//!
//! ## Module map (scan.l section to module)
//!
//! | Module | scan.l / C source |
//! |---|---|
//! | [`config`] | GUCs copied into `yyextra` by `scanner_init` |
//! | `classes` | character-class definitions (`space`, `ident_start`, `self`, `op_chars`, ...) |
//! | `lexer` | INITIAL-state dispatch, `<<EOF>>`, `{other}`, `{self}` |
//! | `comments` | `xc` (nested `/* */`), `--` comments |
//! | `strings` | `xq`, `xe`, `xus`, `xb`, `xh`, `xqs`, `xeu`; escapes |
//! | `dollar` | `xdolq` and `{dolqfailed}` |
//! | `idents` | `{identifier}`, `xd`, `xui`, `{xufailed}`; scansup.c |
//! | `numbers` | number rules, `*fail` and `*_junk` rules, `process_integer_literal` |
//! | `operators` | fixed two-char operators and `{operator}` post-processing |
//! | `params` | `{param}`, `{param_junk}` |
//! | [`keywords`] | `ScanKeywordLookup` and the generated keyword table (kwlist.h) |
//! | [`encoding`] | `pg_utf8_verifystr`, `report_invalid_encoding`, `pg_mbcliplen`, Unicode helpers |
//! | [`filter`] + `uescape` | parser.c `base_yylex`, `str_udeescape`, `check_uescapechar` |
//! | [`diag`] | SQLSTATEs, `scanner_yyerror`, `scanner_errposition`, notices |
//! | [`site`] | the `ereport`, `elog` and yyerror-style calls of the C, by file and line |
//! | [`dump`] | canonical token dump format shared with the oracle and golden files |
//! | `scan` | libpg_query's `scan_tokens` (`src/pg_query_scan.c`), not PostgreSQL's: `core_yylex` to the end of the input |
//!
//! The port follows scan.l and parser.c rule by rule; each module cites the
//! lines it ports and says how flex's longest match resolves among the rules
//! it covers. `pg-difftest lexcheck` compares both stages with the oracle,
//! token by token.

// Rule 6: no panic on any input. Outside tests the constructs that can
// panic are refused, and each one that stays says why it cannot (decision
// D88); `cargo xtask panics` checks the compiled code as well.
#![cfg_attr(
    not(test),
    deny(
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::todo,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::unwrap_used
    )
)]

pub mod config;
pub mod diag;
pub mod dump;
pub mod encoding;
pub mod filter;
pub mod keywords;
pub mod site;
pub mod token;

mod classes;
mod comments;
mod dollar;
mod idents;
mod lexer;
mod numbers;
mod operators;
mod params;
mod scan;
mod strings;
mod uescape;

pub use config::{BackslashQuote, LexConfig};
pub use diag::{Notice, PgError, PgResult, Severity, SqlState};
pub use filter::Filter;
pub use keywords::{Keyword, KeywordCategory, KeywordId};
pub use lexer::Lexer;
pub use scan::{Scan, ScanFailure, scan};
pub use site::Site;
pub use token::{Sink, StrSpan, Token, TokenValue};

/// PostgreSQL's `NAMEDATALEN` (`pg_config_manual.h`): identifiers are
/// truncated to `NAMEDATALEN - 1` bytes, at a character boundary.
pub const NAMEDATALEN: usize = 64;

/// PostgreSQL's `MaxAllocSize` (`utils/memutils.h` L40): the
/// largest `palloc` request, 1 GiB - 1.
pub const MAX_ALLOC_SIZE: usize = 0x3fff_ffff;

/// The longest input PostgreSQL's scanner accepts, in bytes after NUL
/// truncation: `scanner_init` copies the input with `palloc(slen + 2)`
/// (scan.l L1254-L1272), so anything longer fails there with
/// [`diag::input_too_long`] (decision D25). The limit also keeps every
/// offset within an `i32` location.
pub const MAX_INPUT_LEN: usize = MAX_ALLOC_SIZE - 2;

/// The longest literal value PostgreSQL's scanner can build, in bytes:
/// 2^29 - 1. `addlit` and `addlitchar` (scan.l L1310-L1338) keep
/// `literalbuf` at a power of two larger than the value, so a value of
/// 2^29 bytes asks `repalloc` for 2^30, more than `MaxAllocSize`, and
/// fails with [`diag::literal_too_long`]. Quoted, `E''`, `U&''`, bit,
/// hex and dollar-quoted strings and delimited identifiers all build
/// their value there; an unquoted identifier or a number does not
/// (decision D25).
pub const MAX_LITERAL_LEN: usize = (1 << 29) - 1;

/// The longest text `errmsg`, `errdetail` or `errhint` can build, in
/// bytes: `MaxAllocSize - 2`. elog.c formats it into a `StringInfo`,
/// which `enlargeStringInfo` grows only while the text and its NUL stay
/// below `MaxAllocSize`; a longer text makes PostgreSQL raise another
/// error in place of the report ([`diag::evaluate_message`], decision D80).
pub const MAX_MESSAGE_LEN: usize = MAX_ALLOC_SIZE - 2;

/// Anything the LR driver can pull tokens from.
///
/// Implemented by [`Filter`] (the real pipeline), by [`Lexer`] (useful in
/// tests), and in `pg-difftest` by a replayer of C-lexer tokens from the
/// oracle (milestone M1 runs the Rust driver on C tokens before the Rust lexer
/// exists).
pub trait TokenSource {
    /// Return the next token; end of input is a token with code 0.
    fn next_token(&mut self, sink: &mut Sink<'_>) -> PgResult<Token>;
    /// The (NUL-truncated) source text that token spans refer to.
    fn source(&self) -> &str;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The limits as PostgreSQL derives them from `MaxAllocSize`, 1 GiB - 1
    /// (`utils/memutils.h` L40), the most that `palloc` and `repalloc`
    /// take. `scanner_init` copies the input with `palloc(slen + 2)`
    /// (scan.l L1254-L1272). `addlit` and `addlitchar` keep `literalbuf` at
    /// the smallest power of two larger than the value (scan.l
    /// L1310-L1338). A message and its NUL stay below `MaxAllocSize`.
    #[test]
    fn the_limits_follow_from_max_alloc_size() {
        assert_eq!(MAX_ALLOC_SIZE, (1 << 30) - 1);
        // The longest input whose copy fits: one byte more does not.
        assert_eq!(MAX_INPUT_LEN + 2, MAX_ALLOC_SIZE);
        let literalbuf = |len: usize| (len + 1).next_power_of_two();
        assert!(literalbuf(MAX_LITERAL_LEN) <= MAX_ALLOC_SIZE);
        assert!(literalbuf(MAX_LITERAL_LEN + 1) > MAX_ALLOC_SIZE);
        // The longest message whose NUL stays below the limit.
        assert_eq!(MAX_MESSAGE_LEN + 2, MAX_ALLOC_SIZE);
    }
}
