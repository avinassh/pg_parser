//! Shared by the driver tests: a token source that replays a fixed list of
//! tokens, ways to build one, and reducers that record what the driver did.

// Each test binary uses a different part of this module.
#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::OnceLock;

use pg_grammar_tables::active::Pg18;
use pg_grammar_tables::{Grammar, TokenCode};
use pg_lexer::dump::token_name;
use pg_lexer::{
    Filter, LexConfig, Lexer, Notice, PgError, PgResult, Sink, Token, TokenSource, TokenValue,
};
use pg_parser::driver::Reducer;
use pg_parser::slot::Slot;

/// Replays a fixed list of tokens, then end of input (at the end of the
/// source) for every further call, the way the C lexer's tokens are replayed
/// in `pg-difftest recognizer-check`. The driver's tests use it to feed
/// exact streams, error injection included, without a lexer in the way.
pub struct Replay {
    pub source: String,
    pub tokens: Vec<Token>,
    /// How many times the driver has called `next_token`.
    pub fetched: usize,
    /// Return this error instead of token `n`, as a lexer error would.
    pub fail_at: Option<(usize, PgError)>,
    /// Where end of input is; the end of the source if `None`.
    eof_at: Option<u32>,
}

impl Replay {
    pub fn new(source: impl Into<String>, tokens: Vec<Token>) -> Self {
        Replay {
            source: source.into(),
            tokens,
            fetched: 0,
            fail_at: None,
            eof_at: None,
        }
    }

    /// Codes only, located at their index (as the C harness locates them),
    /// with an empty source text.
    pub fn codes(codes: &[TokenCode]) -> Self {
        let tokens = codes
            .iter()
            .zip(0u32..)
            .map(|(&code, i)| token(code, i, i + 1))
            .collect();
        let mut replay = Replay::new("", tokens);
        replay.eof_at = Some(codes.len() as u32);
        replay
    }
}

impl TokenSource for Replay {
    fn next_token(&mut self, _sink: &mut Sink<'_>) -> PgResult<Token> {
        let n = self.fetched;
        self.fetched += 1;
        if let Some((at, err)) = &self.fail_at {
            if *at == n {
                return Err(Box::new(err.clone()));
            }
        }
        let end = self.eof_at.unwrap_or(self.source.len() as u32);
        Ok(self.tokens.get(n).copied().unwrap_or(token(0, end, end)))
    }

    fn source(&self) -> &str {
        &self.source
    }
}

pub fn token(code: TokenCode, start: u32, end: u32) -> Token {
    Token {
        code,
        start,
        end,
        value: TokenValue::None,
    }
}

/// The token code that `pg_lexer::dump::token_name` spells `name`:
/// `SELECT`, `'('`, `EOF`.
pub fn code(name: &str) -> TokenCode {
    static CODES: OnceLock<HashMap<String, TokenCode>> = OnceLock::new();
    let codes = CODES.get_or_init(|| {
        (0..=Pg18::YYMAXUTOK)
            .map(|c| (token_name(c).into_owned(), c))
            .collect()
    });
    match codes.get(name) {
        Some(&c) if name != "?" => c,
        _ => panic!("no token is named {name}"),
    }
}

/// Hand-tokenized `sql`. Each item is `NAME` (its text is the name, in any
/// case), `NAME=text`, or `'c'` (the one-character token c), and must start
/// at the next byte of `sql` that is not blank or inside a comment. End of
/// input follows the last item.
///
/// The streams are written by hand so that a driver test reads as the
/// tokens it feeds, but each is checked against the lexer: `tokenize` panics
/// unless [`pg_lexer::Filter`] turns `sql` into the same codes and spans.
pub fn tokenize(sql: &str, items: &[&str]) -> Replay {
    let mut tokens = Vec::with_capacity(items.len());
    let mut at = skip_blanks(sql, 0);
    for item in items {
        let (name, text) = if item.len() == 3 && item.starts_with('\'') {
            (*item, &item[1..2])
        } else if let Some((name, text)) = item.split_once('=') {
            (name, text)
        } else {
            (*item, *item)
        };
        let found = sql
            .get(at..at + text.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(text));
        assert!(found, "{sql:?}: expected {text:?} at byte {at}");
        let end = at + text.len();
        tokens.push(token(code(name), at as u32, end as u32));
        at = skip_blanks(sql, end);
    }
    assert_eq!(at, sql.len(), "{sql:?}: text left after the last token");
    assert_lexes_as(sql, &tokens);
    Replay::new(sql, tokens)
}

/// Panics unless `base_yylex` ([`pg_lexer::Filter`], default settings)
/// turns `sql` into `tokens` and then end of input. Codes and spans are
/// compared; values are not, since the replayed tokens carry none.
fn assert_lexes_as(sql: &str, tokens: &[Token]) {
    let mut filter = Filter::new(Lexer::new(sql, LexConfig::default()));
    let mut buf = Vec::new();
    let mut notices = Vec::new();
    let mut lexed = Vec::new();
    loop {
        let mut sink = Sink {
            buf: &mut buf,
            notices: &mut notices,
        };
        let t = match filter.next_token(&mut sink) {
            Ok(t) => t,
            Err(e) => panic!("{sql:?} does not lex: {e:?}"),
        };
        if t.code == 0 {
            break;
        }
        lexed.push((token_name(t.code), t.start, t.end));
    }
    let hand: Vec<_> = tokens
        .iter()
        .map(|t| (token_name(t.code), t.start, t.end))
        .collect();
    assert_eq!(hand, lexed, "{sql:?}: the lexer's tokens differ");
}

fn skip_blanks(sql: &str, mut at: usize) -> usize {
    loop {
        let rest = &sql[at..];
        let trimmed = rest.trim_start();
        at += rest.len() - trimmed.len();
        if let Some(comment) = trimmed.strip_prefix("/*") {
            at += 2 + comment.find("*/").expect("unterminated comment") + 2;
        } else if trimmed.starts_with("--") {
            at += trimmed.find('\n').unwrap_or(trimmed.len());
        } else {
            return at;
        }
    }
}

/// What the driver asked of its reducer, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Sink,
    Fetched(TokenCode),
    Shift(TokenCode),
    /// Rule and `@$`.
    Reduce(u16, i32),
}

/// A reducer that records every call and builds nothing.
#[derive(Default)]
pub struct Recorder {
    pub events: Vec<Event>,
    buf: Vec<u8>,
    notices: Vec<Notice>,
}

impl Reducer for Recorder {
    fn sink(&mut self) -> Sink<'_> {
        self.events.push(Event::Sink);
        Sink {
            buf: &mut self.buf,
            notices: &mut self.notices,
        }
    }

    fn fetched(&mut self, token: &Token) {
        self.events.push(Event::Fetched(token.code));
    }

    fn shift(&mut self, token: &Token) -> Slot {
        self.events.push(Event::Shift(token.code));
        Slot::UNSET
    }

    fn reduce(&mut self, rule: u16, _values: &[Slot], _locs: &[i32], loc: i32) -> PgResult<Slot> {
        self.events.push(Event::Reduce(rule, loc));
        Ok(Slot::UNSET)
    }
}

/// Counts reductions and hashes each `(rule, @$)` with 64-bit FNV-1a, as
/// `tests/yacc/harness.c` does.
pub struct Tracer {
    pub reductions: u64,
    pub hash: u64,
    buf: Vec<u8>,
    notices: Vec<Notice>,
}

impl Default for Tracer {
    fn default() -> Self {
        Tracer {
            reductions: 0,
            hash: 0xcbf2_9ce4_8422_2325,
            buf: Vec::new(),
            notices: Vec::new(),
        }
    }
}

impl Tracer {
    fn mix(&mut self, x: u32) {
        self.hash = (self.hash ^ u64::from(x)).wrapping_mul(0x0100_0000_01b3);
    }
}

impl Reducer for Tracer {
    fn sink(&mut self) -> Sink<'_> {
        Sink {
            buf: &mut self.buf,
            notices: &mut self.notices,
        }
    }

    fn fetched(&mut self, _token: &Token) {}

    fn shift(&mut self, _token: &Token) -> Slot {
        Slot::UNSET
    }

    fn reduce(&mut self, rule: u16, _values: &[Slot], _locs: &[i32], loc: i32) -> PgResult<Slot> {
        self.mix(u32::from(rule));
        self.mix(loc as u32);
        self.reductions += 1;
        Ok(Slot::UNSET)
    }
}

/// A small deterministic generator (SplitMix64), so failures reproduce.
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform in `0..n`; `n` must not be 0.
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}
